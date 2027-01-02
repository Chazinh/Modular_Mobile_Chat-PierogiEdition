use super::{Database, PATH_CTE};
use crate::{Error, Result, n, parsed, rules, s};
use serde_json::{Value, json};
/// Retention of the automatic pruning of operational records.
const LOG_RETENTION_DAYS: i64 = 14;
/// Free space below which `reclaim_free_space` does not bother rebuilding the database.
const RECLAIM_MIN_BYTES: i64 = 4 * 1024 * 1024;
/// Free space at or above this threshold always triggers `VACUUM`, regardless of total DB size.
const RECLAIM_ALWAYS_BYTES: i64 = 16 * 1024 * 1024;
/// What the UI reads from a response's `usage` (token counters and their method, finish reason, size/style verdict,
/// provider check). The full diagnostic (style before/candidate, the repair call's usage and error, the provider
/// request shape) lives only in `generations.usage_json`. Idempotent: a summary summarizes to itself.
pub(super) fn usage_summary(usage: &Value) -> Value {
    fn pick(from: &Value, keys: &[&str]) -> serde_json::Map<String, Value> {
        keys.iter()
            .filter_map(|k| from.get(*k).map(|v| ((*k).to_owned(), v.clone())))
            .collect()
    }
    if !usage.is_object() {
        return usage.clone();
    }
    let mut out = pick(
        usage,
        &[
            "input",
            "output",
            "reasoning",
            "method",
            "visibleEstimate",
            "finish",
            "reasoningHidden",
            "length",
        ],
    );
    if let Some(style) = usage.get("style").filter(|v| v.is_object()) {
        let mut slim = pick(style, &["attempted", "accepted"]);
        if let Some(after) = style.get("after").filter(|v| v.is_object()) {
            slim.insert(
                "after".into(),
                Value::Object(pick(
                    after,
                    &[
                        "characters",
                        "ok",
                        "sizeOk",
                        "ratioOk",
                        "languageOk",
                        "monologueOk",
                        "maxMonologueCharacters",
                        "longestMonologueCharacters",
                    ],
                )),
            );
        }
        out.insert("style".into(), Value::Object(slim));
    }
    if let Some(provider) = usage.get("provider").filter(|v| v.is_object()) {
        out.insert(
            "provider".into(),
            Value::Object(pick(
                provider,
                &[
                    "checkedAt",
                    "provider",
                    "model",
                    "effortExpected",
                    "effortSent",
                    "effortOk",
                    "thinkingEnabled",
                    "thinkingOk",
                    "notFound",
                    "verification",
                    "usage",
                ],
            )),
        );
    }
    Value::Object(out)
}
impl Database {
    pub(super) fn seed_personas(&self) -> Result<Value> {
        let rows = self.rows(
            "SELECT * FROM conversations WHERE deleted_at IS NULL ORDER BY created_at",
            &[],
        )?;
        let mut created = 0;
        for row in rows {
            let name = s(&row, "persona");
            let settings = parsed(&row, "settings_json", json!({}));
            if settings["personaId"].is_string() {
                continue;
            }
            let existing = self
                .personas()?
                .as_array()
                .unwrap()
                .iter()
                .find(|p| rules::key(&s(p, "name")) == rules::key(&name))
                .cloned();
            let p = if let Some(p) = existing {
                p
            } else {
                let c = s(&row, "id");
                let cast=self.one("SELECT description,avatar FROM characters WHERE conv_id=? AND kind='user' ORDER BY active DESC LIMIT 1",&[json!(c)])?;
                created += 1;
                self.save_persona(&json!({"name":name,"description":cast["description"].as_str().or(settings["personaNotes"].as_str()).unwrap_or_default(),"avatar":cast["avatar"]}))?
            };
            self.patch(
                &s(&row, "id"),
                &json!({"settings":{"personaId":p["id"]}}),
                None,
            )?;
        }
        Ok(json!(created))
    }
    pub(super) fn replace_cast(
        &self,
        c: &str,
        list: &[Value],
        persona: Option<&Value>,
    ) -> Result<Value> {
        self.conv(c, false)?;
        let keys = list
            .iter()
            .map(|p| rules::key(&s(p, "name")))
            .collect::<std::collections::HashSet<_>>();
        let mut removed = 0;
        for row in self.rows("SELECT id,name_key FROM characters WHERE conv_id=? AND source='card' AND confirmed=0 AND kind!='user'",&[json!(c)])?{
            if !keys.contains(&s(&row,"name_key")){removed+=self.exec("DELETE FROM characters WHERE id=?",&[row["id"].clone()])?;}
        }
        for value in list {
            let mut value = value.clone();
            value["source"] = json!("card");
            self.save_cast(c, &value)?;
        }
        if let Some(persona) = persona {
            self.sync_user_cast(c, &s(persona, "name"), &s(persona, "description"))?;
        }
        Ok(json!({"removed":removed}))
    }
    pub(super) fn scene_history(
        &self,
        c: &str,
        entity: Option<&str>,
        limit: usize,
    ) -> Result<Value> {
        self.conv(c, false)?;
        let rows = if let Some(name) = entity {
            self.rows(&format!("{PATH_CTE} SELECT s.* FROM character_states s JOIN p ON p.id=s.interaction_id WHERE s.conv_id=?1 AND s.entity_key=?2 ORDER BY seq DESC,created_at DESC LIMIT ?3"),&[json!(c),json!(rules::key(name)),json!(limit)])?
        } else {
            self.rows(&format!("{PATH_CTE} SELECT s.* FROM scene_states s JOIN p ON p.id=s.interaction_id ORDER BY seq DESC,created_at DESC LIMIT ?2"),&[json!(c),json!(limit)])?
        };
        Ok(json!(rows))
    }
    /// Automatic pruning (on open and every 24 h of process uptime). 14-day retention, only for operational
    /// records that are rebuilt or have no reader after that: finished jobs, idempotent operations,
    /// `request_json`/`context_json` of finished generations and resolved flags.
    /// Never touches messages, versions, memories, notes, episodes or sources. Idempotent.
    pub(super) fn auto_prune(&self) -> Result<Value> {
        let mut out = self.prune_logs(&json!({"days":LOG_RETENTION_DAYS}))?;
        // The trash promises 30 days, but nothing in the server ever called purge_expired: deleted chats,
        // versions and their embeddings stayed in the in-memory database forever.
        out["trash"] = self.purge_expired(&json!({}))?;
        Ok(out)
    }
    pub(super) fn prune_logs(&self, p: &Value) -> Result<Value> {
        let current = p["now"]
            .as_i64()
            .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
        let days = p["days"].as_i64().unwrap_or(7).clamp(1, 3650);
        let cutoff = chrono::DateTime::from_timestamp_millis(current - days * 86400000)
            .ok_or_else(|| Error::new(400, "Data inválida."))?
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let jobs = self.exec(
            "DELETE FROM jobs WHERE status IN ('done','skipped') AND updated_at<?",
            &[json!(cutoff)],
        )?;
        let operations = self.exec(
            "DELETE FROM operations WHERE created_at<?",
            &[json!(cutoff)],
        )?;
        let generations=self.exec("UPDATE generations SET request_json=NULL,context_json=NULL WHERE started_at<? AND status!='running' AND (request_json IS NOT NULL OR context_json IS NOT NULL)",&[json!(cutoff)])?;
        // The full diagnostic usage of an old generation shrinks to the same summary its message keeps.
        let usage = self.summarize_usage(
            "generations",
            "started_at<?2 AND status!='running'",
            &[json!(cutoff)],
        )?;
        let flags = self.exec(
            "DELETE FROM review_flags WHERE status!='open' AND resolved_at<?",
            &[json!(cutoff)],
        )?;
        // Sync replay answers and merge bases are whole snapshots; unbounded they once filled the in-memory database.
        let sync_batches = self.trim_sync_batches(None)?;
        let sync_checkpoints = self.trim_sync_checkpoints(None, None)?;
        Ok(
            json!({"jobs":jobs,"operations":operations,"generationsTrimmed":generations,"usageTrimmed":usage,"flags":flags,
                "syncBatches":sync_batches,"syncCheckpoints":sync_checkpoints}),
        )
    }
    /// Rebuilds the database when pruning left a large free area. The vault is the whole database held in memory
    /// (SQLite's in-memory limit is 1 GiB) and is rewritten in full, so free pages cost memory, disk and time.
    /// Must run outside a transaction; a failure only keeps the larger file.
    pub(super) fn reclaim_free_space(&self) -> bool {
        let count = |pragma: &str| -> i64 {
            self.db
                .query_row(&format!("PRAGMA {pragma}"), [], |r| r.get(0))
                .unwrap_or(0)
        };
        let (free, pages, size) = (count("freelist_count"), count("page_count"), count("page_size"));
        let free_bytes = free * size;
        if free_bytes < RECLAIM_MIN_BYTES || (free * 6 < pages && free_bytes < RECLAIM_ALWAYS_BYTES) {
            return false;
        }
        self.db.execute_batch("VACUUM").is_ok()
    }
    /// Replaces the full diagnostic `usage_json` of `table` rows (those still holding `style.before`, which a summary
    /// never has) with `usage_summary`. `filter` may use `?2..` for `args`. Idempotent; processed in batches by rowid.
    pub(super) fn summarize_usage(
        &self,
        table: &str,
        filter: &str,
        args: &[Value],
    ) -> Result<usize> {
        let sql = format!(
            "SELECT rowid r,id,usage_json FROM {table} WHERE rowid>?1 AND usage_json IS NOT NULL AND instr(usage_json,'\"before\"')>0 AND {filter} ORDER BY rowid LIMIT 500"
        );
        let (mut after, mut changed) = (0i64, 0usize);
        loop {
            let mut bind = vec![json!(after)];
            bind.extend_from_slice(args);
            let batch = self.rows(&sql, &bind)?;
            let Some(last) = batch.last() else { break };
            after = n(last, "r");
            for row in &batch {
                let full = parsed(row, "usage_json", Value::Null);
                if !full.is_object() {
                    continue;
                }
                changed += self.exec(
                    &format!("UPDATE {table} SET usage_json=? WHERE id=?"),
                    &[json!(usage_summary(&full).to_string()), row["id"].clone()],
                )?;
            }
        }
        Ok(changed)
    }
}

#[derive(Default)]
struct FtsPurgeBatch {
    chunks: Vec<String>,
    memories: Vec<String>,
    episodes: Vec<String>,
    users: Vec<String>,
    assts: Vec<String>,
}
impl FtsPurgeBatch {
    fn flush(&self, db: &Database) -> Result<()> {
        db.flush_fts_owners("chunk", &self.chunks)?;
        db.flush_fts_owners("memory", &self.memories)?;
        db.flush_fts_owners("episode", &self.episodes)?;
        db.flush_fts_owners("user", &self.users)?;
        db.flush_fts_owners("asst", &self.assts)?;
        Ok(())
    }
}

impl Database {
    /// Batched FTS5 owner deletions to avoid O(N × FTS_SIZE) full virtual-table scans
    /// during single-batch or full-trash purges.
    fn flush_fts_owners(&self, kind: &str, owners: &[String]) -> Result<()> {
        if owners.is_empty() {
            return Ok(());
        }
        for chunk in owners.chunks(500) {
            let marks = vec!["?"; chunk.len()].join(",");
            let mut args = Vec::with_capacity(chunk.len() + 1);
            args.push(json!(kind));
            args.extend(chunk.iter().map(|id| json!(id)));
            self.exec(
                &format!("DELETE FROM search_fts WHERE kind=? AND owner_id IN ({marks})"),
                &args,
            )?;
        }
        Ok(())
    }
    fn unindex_deferred(&self, kind: &str, owner: &str, fts: &mut FtsPurgeBatch) -> Result<()> {
        if matches!(kind, "user" | "asst") {
            let chunk_ids: Vec<String> = self
                .rows(
                    "SELECT id FROM text_chunks WHERE kind=? AND owner_id=?",
                    &[json!(kind), json!(owner)],
                )?
                .into_iter()
                .map(|r| s(&r, "id"))
                .collect();
            if !chunk_ids.is_empty() {
                self.exec(
                    "DELETE FROM embeddings WHERE owner_type='chunk' AND owner_id IN (SELECT id FROM text_chunks WHERE kind=? AND owner_id=?)",
                    &[json!(kind), json!(owner)],
                )?;
                fts.chunks.extend(chunk_ids);
                self.exec(
                    "DELETE FROM text_chunks WHERE kind=? AND owner_id=?",
                    &[json!(kind), json!(owner)],
                )?;
            }
            if kind == "user" {
                fts.users.push(owner.to_owned());
            } else {
                fts.assts.push(owner.to_owned());
            }
        } else if kind == "memory" {
            fts.memories.push(owner.to_owned());
        } else if kind == "episode" {
            fts.episodes.push(owner.to_owned());
        } else {
            self.exec(
                "DELETE FROM search_fts WHERE kind=? AND owner_id=?",
                &[json!(kind), json!(owner)],
            )?;
        }
        Ok(())
    }
    fn delete_derived_deferred(&self, i: &str, fts: &mut FtsPurgeBatch) -> Result<()> {
        self.exec(
            "UPDATE relationships SET superseded_by=NULL,status='current' WHERE superseded_by IN (SELECT id FROM relationships WHERE source_interaction_id=?)",
            &[json!(i)],
        )?;
        for m in self.rows(
            "SELECT id FROM memories WHERE source_interaction_id=?",
            &[json!(i)],
        )? {
            let mid = s(&m, "id");
            self.unindex_deferred("memory", &mid, fts)?;
            for (table, col) in [
                ("memory_knowledge", "memory_id"),
                ("knowledge_events", "memory_id"),
                ("embeddings", "owner_id"),
            ] {
                self.exec(&format!("DELETE FROM {table} WHERE {col}=?"), &[json!(mid)])?;
            }
            self.exec(
                "DELETE FROM memory_replacements WHERE old_id=? OR new_id=?",
                &[json!(mid), json!(mid)],
            )?;
            self.exec("DELETE FROM memories WHERE id=?", &[json!(mid)])?;
        }
        for (table, col) in [
            ("knowledge_events", "source_interaction_id"),
            ("scene_states", "interaction_id"),
            ("character_states", "interaction_id"),
            ("relationships", "source_interaction_id"),
            ("threads", "opened_interaction_id"),
            ("interaction_notes", "interaction_id"),
        ] {
            self.exec(&format!("DELETE FROM {table} WHERE {col}=?"), &[json!(i)])?;
        }
        self.exec(
            "DELETE FROM characters WHERE first_interaction_id=?1 AND source='narrative' AND confirmed=0 AND kind!='user' AND NOT EXISTS(SELECT 1 FROM character_states cs JOIN interactions ix ON ix.id=cs.interaction_id WHERE cs.conv_id=characters.conv_id AND cs.entity_key=characters.name_key AND cs.interaction_id!=?1 AND ix.deleted_at IS NULL)",
            &[json!(i)],
        )?;
        self.exec(
            "UPDATE threads SET resolved_interaction_id=NULL,status='open' WHERE resolved_interaction_id=?",
            &[json!(i)],
        )?;
        for e in self.rows(
            "SELECT id FROM episodes WHERE conv_id=(SELECT conv_id FROM interactions WHERE id=?1) AND EXISTS(SELECT 1 FROM json_each(episodes.interaction_ids_json) j WHERE j.value=?1)",
            &[json!(i)],
        )? {
            let eid = s(&e, "id");
            self.unindex_deferred("episode", &eid, fts)?;
            self.exec(
                "DELETE FROM embeddings WHERE owner_type='episode' AND owner_id=?",
                &[json!(eid)],
            )?;
            self.exec("DELETE FROM episodes WHERE id=?", &[json!(eid)])?;
        }
        Ok(())
    }
    fn purge_part_deferred(&self, id: &str, fts: &mut FtsPurgeBatch) -> Result<()> {
        for v in self.rows("SELECT id FROM versions WHERE part_id=?", &[json!(id)])? {
            let vid = s(&v, "id");
            self.unindex_deferred("asst", &vid, fts)?;
            self.exec("DELETE FROM review_flags WHERE version_id=?", &[json!(vid)])?;
        }
        self.exec("DELETE FROM versions WHERE part_id=?", &[json!(id)])?;
        self.exec("DELETE FROM parts WHERE id=?", &[json!(id)])?;
        Ok(())
    }
    fn purge_interaction_deferred(&self, id: &str, fts: &mut FtsPurgeBatch) -> Result<()> {
        for part in self.rows("SELECT id FROM parts WHERE interaction_id=?", &[json!(id)])? {
            self.purge_part_deferred(&s(&part, "id"), fts)?;
        }
        self.delete_derived_deferred(id, fts)?;
        self.unindex_deferred("user", id, fts)?;
        self.exec("DELETE FROM interactions WHERE id=?", &[json!(id)])?;
        Ok(())
    }
    /// GLOBAL settings (apply to every conversation): botChars 500–8000, dialoguePct 0–100, content ≤1500.
    pub fn normalize_global_settings(raw: &Value) -> Value {
        let int = |v: &Value, min: i64, max: i64, default: i64| -> i64 {
            let n = v
                .as_f64()
                .or_else(|| v.as_str().and_then(|t| t.trim().parse::<f64>().ok()));
            match n {
                Some(x) if x.is_finite() => (x.round() as i64).clamp(min, max),
                _ => default,
            }
        };
        let float = |v: &Value, min: f64, max: f64, default: f64| -> f64 {
            let n = v
                .as_f64()
                .or_else(|| v.as_str().and_then(|t| t.trim().parse::<f64>().ok()));
            match n {
                Some(x) if x.is_finite() => ((x * 100.0).round() / 100.0).clamp(min, max),
                _ => default,
            }
        };
        let content = raw["content"]
            .as_str()
            .map(|t| rules::clip(t.replace("\r\n", "\n").trim(), 1500).to_owned())
            .unwrap_or_default();
        json!({
            "botChars": int(&raw["botChars"], 500, rules::BOT_LIMIT as i64, rules::BOT_LIMIT as i64),
            "dialoguePct": int(&raw["dialoguePct"], 0, 100, 65),
            "lengthMode": if raw["lengthMode"] == "target" { "target" } else { "maximum" },
            "monologueChars": match int(&raw["monologueChars"], -1, 2000, 300) { n if n < 0 => 300, 0 => 0, n => n.max(100) },
            "turnPacing": match raw["turnPacing"].as_str() { Some("balanced") => "balanced", Some("free") => "free", _ => "interactive" },
            "content": content,
            "temperature": float(&raw["temperature"], 0.2, 1.4, 0.8),
        })
    }
    pub(super) fn global_settings(&self) -> Result<Value> {
        let row = self.one("SELECT value FROM meta WHERE key='global_settings'", &[])?;
        let raw = row["value"]
            .as_str()
            .and_then(|t| serde_json::from_str::<Value>(t).ok())
            .unwrap_or_else(|| json!({}));
        Ok(Self::normalize_global_settings(&raw))
    }
    pub(super) fn set_global_settings(&self, patch: &Value) -> Result<Value> {
        let mut merged = self.global_settings()?;
        if let Some(obj) = patch.as_object() {
            for (k, v) in obj {
                merged[k.as_str()] = v.clone();
            }
        }
        let next = Self::normalize_global_settings(&merged);
        self.exec(
            "INSERT OR REPLACE INTO meta(key,value) VALUES('global_settings',?)",
            &[json!(next.to_string())],
        )?;
        Ok(next)
    }
    /// Permanently deletes every row of a conversation (already in the trash) using
    /// set-based bulk deletes instead of per-interaction loops.
    fn purge_conversation_rows(&self, c: &str) -> Result<()> {
        self.purge_conversation_rows_inner(c, false)
    }
    fn purge_conversation_rows_inner(&self, c: &str, skip_fts: bool) -> Result<()> {
        self.ensure_idle(c)?;
        self.exec(
            "DELETE FROM memory_knowledge WHERE memory_id IN (SELECT id FROM memories WHERE conv_id=?)",
            &[json!(c)],
        )?;
        self.exec(
            "DELETE FROM versions WHERE part_id IN (SELECT p.id FROM parts p JOIN interactions i ON i.id=p.interaction_id WHERE i.conv_id=?)",
            &[json!(c)],
        )?;
        self.exec(
            "DELETE FROM parts WHERE interaction_id IN (SELECT id FROM interactions WHERE conv_id=?)",
            &[json!(c)],
        )?;
        self.exec("DELETE FROM interactions WHERE conv_id=?", &[json!(c)])?;
        for table in [
            "character_revisions",
            "generations",
            "operations",
            "characters",
            "memories",
            "scene_states",
            "character_states",
            "relationships",
            "threads",
            "interaction_notes",
            "episodes",
            "embeddings",
            "jobs",
            "review_flags",
            "knowledge_events",
            "memory_replacements",
            "text_chunks",
            "narrative_snapshots",
            "sync_checkpoints",
        ] {
            self.exec(&format!("DELETE FROM {table} WHERE conv_id=?"), &[json!(c)])?;
        }
        if !skip_fts {
            self.exec("DELETE FROM search_fts WHERE conv_id=?", &[json!(c)])?;
        }
        // Must run last so the AFTER DELETE trigger `sync_purge` writes the tombstone and
        // clears `sync_removed`/`sync_retained` populated by the child deletes above.
        self.exec("DELETE FROM conversations WHERE id=?", &[json!(c)])?;
        self.timeline_cache.borrow_mut().retain(|t| !t.is_for(c));
        Ok(())
    }
    fn purge_conversations_batch(&self, conv_ids: &[String]) -> Result<usize> {
        if conv_ids.is_empty() {
            return Ok(0);
        }
        for cid in conv_ids {
            self.ensure_idle(cid)?;
        }
        for chunk in conv_ids.chunks(500) {
            let marks = vec!["?"; chunk.len()].join(",");
            let args: Vec<Value> = chunk.iter().map(|c| json!(c)).collect();
            self.exec(
                &format!("DELETE FROM search_fts WHERE conv_id IN ({marks})"),
                &args,
            )?;
        }
        for cid in conv_ids {
            self.purge_conversation_rows_inner(cid, true)?;
        }
        Ok(conv_ids.len())
    }
    fn purge_interaction_detached_deferred(&self, i: &Value, fts: &mut FtsPurgeBatch) -> Result<()> {
        // Re-read the parent: purging an earlier deleted interaction of the same chain (P→A→B→C) has just
        // repointed this one. Using the parent read before the loop relinked C to the purged A, cutting off
        // P and everything before it from context, UI and export.
        let parent = self.one("SELECT parent_id FROM interactions WHERE id=?", &[i["id"].clone()])?["parent_id"].clone();
        self.exec(
            "UPDATE interactions SET parent_id=? WHERE parent_id=?",
            &[parent.clone(), i["id"].clone()],
        )?;
        self.exec(
            "UPDATE conversations SET head_interaction_id=? WHERE head_interaction_id=?",
            &[parent, i["id"].clone()],
        )?;
        self.purge_interaction_deferred(&s(i, "id"), fts)
    }
    /// PERMANENTLY deletes trash items (one item or everything). Only touches rows that are already deleted.
    pub(super) fn purge_trash(&self, p: &Value) -> Result<Value> {
        let (mut conversations, mut interactions, mut parts) = (0, 0, 0);
        let mut fts = FtsPurgeBatch::default();
        if p["all"] == true {
            let conv_ids: Vec<String> = self
                .rows(
                    "SELECT id FROM conversations WHERE deleted_at IS NOT NULL",
                    &[],
                )?
                .into_iter()
                .map(|r| s(&r, "id"))
                .collect();
            conversations = self.purge_conversations_batch(&conv_ids)?;
            for i in self.rows(
                "SELECT id,conv_id,parent_id FROM interactions WHERE deleted_at IS NOT NULL",
                &[],
            )? {
                self.ensure_idle(&s(&i, "conv_id"))?;
                self.purge_interaction_detached_deferred(&i, &mut fts)?;
                interactions += 1;
            }
            for part in self.rows(
                "SELECT p.id,i.conv_id FROM parts p JOIN interactions i ON i.id=p.interaction_id WHERE p.deleted_at IS NOT NULL",
                &[],
            )? {
                self.ensure_idle(&s(&part, "conv_id"))?;
                self.purge_part_deferred(&s(&part, "id"), &mut fts)?;
                parts += 1;
            }
        } else {
            let (kind, id, conv, batch) = (s(p, "type"), s(p, "id"), s(p, "convId"), s(p, "batch"));
            match kind.as_str() {
                "conversation" => {
                    let row = self.conv(&id, true)?;
                    if row["deleted_at"].is_null() {
                        return Err(Error::new(400, "Esta conversa não está na lixeira."));
                    }
                    self.purge_conversation_rows(&id)?;
                    conversations += 1;
                }
                "interactions" | "responses" => {
                    self.conv(&conv, false)?;
                    if batch.is_empty() {
                        return Err(Error::new(400, "Lote inválido."));
                    }
                    self.ensure_idle(&conv)?;
                    if kind == "interactions" {
                        for i in self.rows(
                            "SELECT id,conv_id,parent_id FROM interactions WHERE conv_id=? AND deleted_batch=? AND deleted_at IS NOT NULL",
                            &[json!(conv), json!(batch)],
                        )? {
                            self.purge_interaction_detached_deferred(&i, &mut fts)?;
                            interactions += 1;
                        }
                    } else {
                        for part in self.rows(
                            "SELECT p.id FROM parts p JOIN interactions i ON i.id=p.interaction_id WHERE i.conv_id=? AND p.deleted_batch=? AND p.deleted_at IS NOT NULL",
                            &[json!(conv), json!(batch)],
                        )? {
                            self.purge_part_deferred(&s(&part, "id"), &mut fts)?;
                            parts += 1;
                        }
                    }
                }
                _ => return Err(Error::new(400, "Item da lixeira inválido.")),
            }
        }
        fts.flush(self)?;
        Ok(json!({"conversations":conversations,"interactions":interactions,"parts":parts}))
    }
    pub(super) fn purge_expired(&self, p: &Value) -> Result<Value> {
        let current = p["now"]
            .as_i64()
            .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
        let days = p["days"].as_i64().unwrap_or(30).clamp(1, 3650);
        let cutoff = chrono::DateTime::from_timestamp_millis(current - days * 86400000)
            .ok_or_else(|| Error::new(400, "Data inválida."))?
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let conv_ids: Vec<String> = self
            .rows(
                "SELECT id FROM conversations WHERE deleted_at IS NOT NULL AND deleted_at<?",
                &[json!(cutoff)],
            )?
            .into_iter()
            .map(|r| s(&r, "id"))
            .collect();
        let conversations = self.purge_conversations_batch(&conv_ids)?;
        // A conversation that is generating right now is skipped (next run takes it), never the whole purge.
        let mut fts = FtsPurgeBatch::default();
        let (mut interactions, mut parts) = (0, 0);
        for i in self.rows("SELECT id,conv_id,parent_id FROM interactions WHERE deleted_at IS NOT NULL AND deleted_at<?",&[json!(cutoff)])? {
            if self.ensure_idle(&s(&i, "conv_id")).is_err() {
                continue;
            }
            self.purge_interaction_detached_deferred(&i, &mut fts)?;
            interactions += 1;
        }
        for p in self.rows("SELECT p.id,i.conv_id FROM parts p JOIN interactions i ON i.id=p.interaction_id WHERE p.deleted_at IS NOT NULL AND p.deleted_at<?",&[json!(cutoff)])? {
            if self.ensure_idle(&s(&p, "conv_id")).is_err() {
                continue;
            }
            self.purge_part_deferred(&s(&p, "id"), &mut fts)?;
            parts += 1;
        }
        fts.flush(self)?;
        Ok(json!({"conversations":conversations,"interactions":interactions,"parts":parts}))
    }
    pub(super) fn summary(&self, c: &str) -> Result<Value> {
        let rows = self.rows(
            "SELECT status,count(*) n FROM jobs WHERE conv_id=? GROUP BY status",
            &[json!(c)],
        )?;
        let mut by = std::collections::HashMap::new();
        for row in rows {
            by.insert(s(&row, "status"), n(&row, "n"));
        }
        Ok(
            json!({"pending":by.get("pending").unwrap_or(&0)+by.get("running").unwrap_or(&0),"failed":by.get("failed").unwrap_or(&0),"blocked":by.get("blocked").unwrap_or(&0),
            "flags":n(&self.one("SELECT count(*) n FROM review_flags WHERE conv_id=? AND status='open'",&[json!(c)])?,"n"),"sync":self.sync_lag(c)?}),
        )
    }
}
