use super::{
    Database, PATH_CTE,
    memory::{Eligibility, memory_view},
};
use crate::{Result, n, now, parsed, rules, s};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

impl Database {
    pub(super) fn context_data(&self, p: &Value) -> Result<Value> {
        let c = s(p, "convId");
        let conv = self.conversation(&c, false)?;
        let path=self.rows(&format!("{PATH_CTE} SELECT i.id,i.seq,i.user_text IS NOT NULL has_user FROM p JOIN interactions i ON i.id=p.id WHERE i.deleted_at IS NULL ORDER BY i.seq"),&[json!(c)])?;
        let pending = p["pendingUserText"].is_string() && !p["interactionId"].is_string();
        let current_index = if pending {
            path.len()
        } else {
            p["interactionId"]
                .as_str()
                .and_then(|id| path.iter().position(|i| i["id"] == id))
                .unwrap_or(path.len().saturating_sub(1))
        };
        let current_meta = path.get(current_index);
        let current_id = current_meta.map(|i| s(i, "id"));
        let cutoff = if pending {
            path.last().map(|i| n(i, "seq") + 1).unwrap_or(1)
        } else {
            current_meta.map(|i| n(i, "seq")).unwrap_or(i64::MAX)
        };
        let before = &path[..current_index];
        let notes=self.rows(&format!("{PATH_CTE} SELECT n.* FROM interaction_notes n JOIN p ON p.id=n.interaction_id JOIN interactions i ON i.id=n.interaction_id WHERE i.deleted_at IS NULL AND n.seq<?2 ORDER BY n.seq"),&[json!(c),json!(cutoff)])?;
        let metadata=self.rows(&format!("{PATH_CTE} SELECT i.id,i.seq,p.idx,v.id version_id,length(v.content)>0 has_content FROM p active JOIN interactions i ON i.id=active.id LEFT JOIN parts p ON p.interaction_id=i.id AND p.deleted_at IS NULL LEFT JOIN versions v ON v.id=p.selected_version_id AND v.status!='generating' WHERE i.deleted_at IS NULL ORDER BY i.seq,p.idx"),&[json!(c)])?;
        let mut version_ids = HashMap::<String, Vec<Value>>::new();
        let mut complete = HashSet::new();
        for row in &metadata {
            if row["version_id"].is_string() {
                version_ids
                    .entry(s(row, "id"))
                    .or_default()
                    .push(row["version_id"].clone());
                if n(row, "has_content") != 0 {
                    complete.insert(s(row, "id"));
                }
            }
        }
        let notes = notes
            .into_iter()
            .filter(|note| {
                parsed(note, "version_ids_json", json!([]))
                    .as_array()
                    .is_some_and(|ids| {
                        version_ids
                            .get(&s(note, "interaction_id"))
                            .is_some_and(|selected| ids == selected)
                    })
            })
            .collect::<Vec<_>>();
        let noted = notes
            .iter()
            .map(|note| s(note, "interaction_id"))
            .collect::<HashSet<_>>();
        let pending_ids = before
            .iter()
            .filter(|i| complete.contains(&s(i, "id")) && !noted.contains(&s(i, "id")))
            .map(|i| s(i, "id"))
            .collect::<HashSet<_>>();
        let total_pending_lag = pending_ids.len();
        let pairs = before
            .iter()
            .filter(|i| n(i, "has_user") != 0 || complete.contains(&s(i, "id")))
            .collect::<Vec<_>>();
        let total = pairs.len();
        let limit = p["maxPairs"].as_u64().unwrap_or(50).clamp(1, 50) as usize;
        let recent_ids = pairs
            .iter()
            .skip(total.saturating_sub(limit))
            .map(|i| s(i, "id"))
            .collect::<HashSet<_>>();
        let older_pending_count = pending_ids
            .iter()
            .filter(|id| !recent_ids.contains(*id))
            .count();
        let mut needed = recent_ids.clone();
        if older_pending_count <= crate::context::MAX_INLINE_UNPROCESSED {
            needed.extend(pending_ids.iter().cloned());
        }
        if let Some(id) = &current_id {
            needed.insert(id.clone());
        }
        // Only recent, mandatory pending, and the current turn load full source text.
        let rows=self.rows("SELECT i.id,i.seq,i.user_text,p.idx,v.id version_id,v.content FROM interactions i LEFT JOIN parts p ON p.interaction_id=i.id AND p.deleted_at IS NULL LEFT JOIN versions v ON v.id=p.selected_version_id AND v.status!='generating' WHERE i.id IN (SELECT value FROM json_each(?)) ORDER BY i.seq,p.idx",&[json!(json!(needed).to_string())])?;
        let scene_rows = self.rows(
            "SELECT interaction_id, present_json FROM scene_states WHERE conv_id=? AND interaction_id IN (SELECT value FROM json_each(?)) ORDER BY seq, created_at, rowid",
            &[json!(c), json!(json!(needed).to_string())],
        )?;
        let mut presence_by_id = HashMap::<String, Vec<String>>::new();
        for row in scene_rows {
            let iid = s(&row, "interaction_id");
            let list = parsed(&row, "present_json", json!([]));
            if let Some(arr) = list.as_array() {
                let entry = presence_by_id.entry(iid).or_default();
                for item in arr {
                    if let Some(name) = item.as_str() {
                        let trimmed = name.trim();
                        if !trimmed.is_empty() && !entry.iter().any(|e| rules::key(e) == rules::key(trimmed)) {
                            entry.push(trimmed.to_string());
                        }
                    }
                }
            }
        }
        let mut by_id = HashMap::<String, Value>::new();
        for row in rows {
            let pair=by_id.entry(s(&row,"id")).or_insert_with(||json!({"id":row["id"],"seq":row["seq"],"user":row["user_text"],"assistant":"","parts":[],"complete":false,"sources":if row["user_text"].is_string(){vec![json!({"id":row["id"],"role":"user","text":row["user_text"]})]}else{vec![]}}));
            if row["content"].as_str().is_some_and(|s| !s.is_empty()) {
                pair["parts"]
                    .as_array_mut()
                    .unwrap()
                    .push(row["content"].clone());
                pair["complete"] = json!(true);
                pair["sources"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id":row["version_id"],"role":"assistant","text":row["content"]}));
            }
        }
        for pair in by_id.values_mut() {
            let pid = s(pair, "id");
            pair["assistant"] = json!(
                pair["parts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n\n")
            );
            pair["versions"] = json!(version_ids.get(&pid).cloned().unwrap_or_default());
            pair["present_entities"] = json!(presence_by_id.remove(&pid).unwrap_or_default());
        }
        let mut current = if pending {
            json!({"interactionId":null,"seq":cutoff,"userText":p["pendingUserText"],"priorParts":[]})
        } else if let Some(pair) = current_id.as_ref().and_then(|id| by_id.get(id)) {
            let mut parts = if p["overrideUserText"].is_string() {
                Vec::new()
            } else {
                pair["parts"].as_array().cloned().unwrap_or_default()
            };
            if p["dropLastPart"] == true {
                parts.pop();
            }
            json!({"interactionId":pair["id"],"seq":pair["seq"],"userText":pair["user"],"priorParts":parts})
        } else {
            Value::Null
        };
        if p["overrideUserText"].is_string() && !current.is_null() {
            current["userText"] = p["overrideUserText"].clone();
        }
        // Each speech goes out once (`user` + `assistant`). `sources` (text per source, with IDs) only goes on the last 3
        // pairs, its only use in provenance::sources and in the extraction job; `parts` only existed for `current`.
        let recent_pairs = pairs
            .iter()
            .filter(|i| recent_ids.contains(&s(i, "id")))
            .filter_map(|i| by_id.get(&s(i, "id")))
            .collect::<Vec<_>>();
        let first_with_sources = recent_pairs.len().saturating_sub(3);
        let recent = recent_pairs
            .iter()
            .enumerate()
            .map(|(at, pair)| slim_pair(pair, at >= first_with_sources))
            .collect::<Vec<_>>();
        let unprocessed = before
            .iter()
            .filter(|i| {
                let id = s(i, "id");
                pending_ids.contains(&id) && needed.contains(&id)
            })
            .filter_map(|i| by_id.get(&s(i, "id")))
            .map(|pair| slim_pair(pair, false))
            .collect::<Vec<_>>();
        let seq = before
            .iter()
            .map(|i| (s(i, "id"), n(i, "seq")))
            .collect::<HashMap<_, _>>();
        let selected = metadata
            .iter()
            .filter(|i| n(i, "seq") < cutoff)
            .filter_map(|i| i["version_id"].as_str().map(str::to_owned))
            .collect();
        let eligible = Eligibility {
            max_seq: seq.values().copied().max().unwrap_or(0),
            seq,
            selected,
        };
        let knowledge = self.knowledge_at(&c, &eligible)?;
        let mut pinned = self
            .memories_at(&c, &eligible)?
            .into_iter()
            .filter(|m| n(m, "pinned") != 0)
            .collect::<Vec<_>>();
        pinned.sort_by(|a, b| {
            b["importance"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&a["importance"].as_f64().unwrap_or(0.0))
        });
        let (relationships, threads) = self.story_at(&c, &eligible)?;
        let episodes=self.rows("SELECT * FROM episodes WHERE conv_id=? AND to_seq<? ORDER BY from_seq",&[json!(c),json!(cutoff)])?.iter().filter(|e|parsed(e,"interaction_ids_json",json!([])).as_array().unwrap().iter().all(|id|eligible.seq.contains_key(id.as_str().unwrap_or_default()))).map(|e|json!({"id":e["id"],"fromSeq":e["from_seq"],"toSeq":e["to_seq"],"summary":e["summary"],"interactionIds":parsed(e,"interaction_ids_json",json!([]))})).collect::<Vec<_>>();
        let timeline = self.timeline(&c, cutoff, Some(&metadata))?;
        let global_settings = self.global_settings()?;
        let last_synced = notes.last().map(|note| n(note, "seq")).unwrap_or(0);
        let (minimum, _, preferred) = crate::context::pair_limits(&conv);
        let notes = notes_for_prompt(notes, &recent, &episodes, minimum, preferred);
        Ok(
            json!({"conv":conv,"cast":self.cast(&c)?,"pairs":recent,"totalPairs":total,"current":current,"scene":self.scene_at(&c,cutoff)?,"beforeSeq":cutoff,"unprocessed":unprocessed,
            "sync":{"lag":total_pending_lag,"olderPending":older_pending_count,"lastSyncedSeq":last_synced,"synced":total_pending_lag == 0},
            "relationships":relationships,"threads":threads,"pathLength":path.len(),"episodes":episodes,
            "notes":notes.iter().map(|note|json!({"interactionId":note["interaction_id"],"seq":note["seq"],"summary":note["summary"]})).collect::<Vec<_>>(),
            "globalSettings":global_settings,"pinned":pinned.iter().take(12).map(|m|memory_view(m,knowledge.get(&s(m,"id")),eligible.seq.get(&s(m,"source_interaction_id")).copied())).collect::<Vec<_>>(),"timeline":timeline.summary()}),
        )
    }
    pub(super) fn timeline(
        &self,
        c: &str,
        before: i64,
        supplied: Option<&[Value]>,
    ) -> Result<std::sync::Arc<Timeline>> {
        let prompt = s(
            &self.one(
                "SELECT text FROM character_revisions WHERE conv_id=? ORDER BY rev DESC LIMIT 1",
                &[json!(c)],
            )?,
            "text",
        );
        // Same rows (and same order) as the context metadata query, when the caller already has them:
        // avoids walking the active path again.
        let queried;
        let metadata: Vec<&Value> = match supplied {
            Some(rows) => rows.iter().filter(|r| n(r, "seq") < before).collect(),
            None => {
                queried=self.rows(&format!("{PATH_CTE} SELECT i.id,i.seq,p.idx,v.id version_id FROM p active JOIN interactions i ON i.id=active.id LEFT JOIN parts p ON p.interaction_id=i.id AND p.deleted_at IS NULL LEFT JOIN versions v ON v.id=p.selected_version_id AND v.status!='generating' WHERE i.deleted_at IS NULL AND i.seq<?2 ORDER BY i.seq,p.idx"),&[json!(c),json!(before)])?;
                queried.iter().collect()
            }
        };
        let mut sources = Vec::<Value>::new();
        let mut index = HashMap::new();
        for r in metadata {
            let iid = s(r, "id");
            let idx = *index.entry(iid).or_insert_with(|| {
                sources.push(json!({"id":r["id"],"seq":r["seq"],"versions":[],"scenes":[]}));
                sources.len() - 1
            });
            if r["version_id"].is_string() {
                sources[idx]["versions"]
                    .as_array_mut()
                    .unwrap()
                    .push(r["version_id"].clone());
            }
        }
        for scene in self.rows(&format!("{PATH_CTE} SELECT s.* FROM scene_states s JOIN p ON p.id=s.interaction_id JOIN interactions i ON i.id=s.interaction_id WHERE i.deleted_at IS NULL AND s.seq<?2 ORDER BY s.seq,s.created_at,s.rowid"),&[json!(c),json!(before)])?{
            if let Some(idx)=index.get(&s(&scene,"interaction_id")){sources[*idx]["scenes"].as_array_mut().unwrap().push(json!({"id":scene["id"],"location":scene["location"],"time":scene["time_text"],"mood":scene["mood"],"present":parsed(&scene,"present_json",json!([])),"objects":parsed(&scene,"objects_json",json!([]))}));}
        }
        let mut prefix = rules::hash(&format!("rust-timeline-v4\n{prompt}"));
        for source in &mut sources {
            prefix = rules::hash(&format!("{prefix}\n{source}"));
            source["fingerprint"] = json!(prefix);
        }
        let key = format!("{c}:{before}:{prefix}");
        if let Some(hit) = self.timeline_cache.borrow().iter().find(|t| t.key == key) {
            return Ok(hit.clone());
        }
        // Each fingerprint chains the prompt and every earlier source, so the same fingerprint is always the
        // same snapshot: snapshots already held by a cached timeline of this conversation are reused as they are,
        // and only the rest is read from the database (or derived). A new turn costs one snapshot instead of a
        // reread and reparse of the whole path.
        let mut known = HashMap::<String, (std::sync::Arc<Value>, usize)>::new();
        for t in self.timeline_cache.borrow().iter().filter(|t| t.conv == c) {
            for (fingerprint, snapshot, size) in &t.snapshots {
                known
                    .entry(fingerprint.clone())
                    .or_insert_with(|| (snapshot.clone(), *size));
            }
        }
        let unknown = sources
            .iter()
            .map(|v| v["fingerprint"].clone())
            .filter(|f| !known.contains_key(f.as_str().unwrap_or_default()))
            .collect::<Vec<_>>();
        if !unknown.is_empty() {
            for row in self.rows("SELECT fingerprint,snapshot_json FROM narrative_snapshots WHERE conv_id=? AND fingerprint IN (SELECT value FROM json_each(?))",&[json!(c),json!(json!(unknown).to_string())])? {
                let size = row["snapshot_json"].as_str().map(str::len).unwrap_or(0);
                known.insert(s(&row, "fingerprint"), (std::sync::Arc::new(parsed(&row, "snapshot_json", Value::Null)), size));
            }
        }
        let missing = sources
            .iter()
            .filter(|v| !known.contains_key(&s(v, "fingerprint")))
            .map(|v| v["id"].clone())
            .collect::<Vec<_>>();
        let mut parts = HashMap::<String, Vec<Value>>::new();
        if !missing.is_empty() {
            for row in self.rows("SELECT i.id,i.user_text,p.idx,v.id version_id,v.content FROM interactions i LEFT JOIN parts p ON p.interaction_id=i.id AND p.deleted_at IS NULL LEFT JOIN versions v ON v.id=p.selected_version_id AND v.status!='generating' WHERE i.id IN (SELECT value FROM json_each(?)) ORDER BY i.seq,p.idx",&[json!(json!(missing).to_string())])?{
                let list=parts.entry(s(&row,"id")).or_insert_with(||if row["user_text"].is_null(){vec![]}else{vec![json!({"id":row["id"],"role":"user","text":row["user_text"]})]});
                if row["version_id"].is_string()&&row["content"].as_str().is_some_and(|s|!s.is_empty()){list.push(json!({"id":row["version_id"],"role":"assistant","text":row["content"]}));}
            }
        }
        let mut snapshots = Vec::<(String, std::sync::Arc<Value>, usize)>::with_capacity(sources.len());
        let mut records = Vec::new();
        for source in &mut sources {
            let fingerprint = s(source, "fingerprint");
            let entry = if let Some((snapshot, size)) = known.get(&fingerprint) {
                (fingerprint, snapshot.clone(), *size)
            } else {
                source["parts"] = json!(parts.remove(&s(source, "id")).unwrap_or_default());
                let snapshot = crate::narrative::derive_snapshots(
                    &prompt,
                    std::slice::from_ref(source),
                    snapshots.last().map(|(_, v, _)| v.as_ref()),
                )
                .remove(0);
                let text = snapshot.to_string();
                let size = text.len();
                records.push(json!({"fingerprint":fingerprint,"id":source["id"],"seq":source["seq"],"snapshot_json":text,"created_at":now()}));
                (fingerprint, std::sync::Arc::new(snapshot), size)
            };
            snapshots.push(entry);
        }
        if !records.is_empty() {
            self.exec("INSERT OR IGNORE INTO narrative_snapshots(fingerprint,conv_id,interaction_id,seq,snapshot_json,created_at) SELECT json_extract(value,'$.fingerprint'),?,json_extract(value,'$.id'),json_extract(value,'$.seq'),json_extract(value,'$.snapshot_json'),json_extract(value,'$.created_at') FROM json_each(?)",&[json!(c),json!(json!(records).to_string())])?;
            self.exec("DELETE FROM narrative_snapshots WHERE conv_id=? AND rowid NOT IN(SELECT rowid FROM narrative_snapshots WHERE conv_id=? ORDER BY rowid DESC LIMIT 4096)",&[json!(c),json!(c)])?;
        }
        let size = snapshots.iter().map(|(_, _, n)| n).sum::<usize>();
        let result = std::sync::Arc::new(Timeline {
            key,
            conv: c.to_owned(),
            anchors: json!(crate::narrative::evidence(&prompt, true)),
            prompt,
            snapshots,
            size,
        });
        let mut cache = self.timeline_cache.borrow_mut();
        cache.push(result.clone());
        // At most 8 entries and ~16 MB: long conversations cannot hold memory without a bound.
        while cache.len() > 8
            || (cache.len() > 1 && cache.iter().map(|e| e.size).sum::<usize>() > TIMELINE_CACHE_BYTES)
        {
            cache.remove(0);
        }
        Ok(result)
    }

    pub(super) fn retrieve(&self, p: &Value) -> Result<Value> {
        let c = s(p, "convId");
        let before = p["beforeSeq"].as_i64().unwrap_or(i64::MAX);
        let start = p["windowStartSeq"].as_i64().unwrap_or(i64::MAX);
        let eligible = self.eligibility(&c, before)?;
        let ids = json!(
            eligible
                .seq
                .iter()
                .map(|(id, seq)| json!({"id":id,"seq":seq}))
                .collect::<Vec<_>>()
        )
        .to_string();
        // MATERIALIZED: `active` is decoded from JSON once and gets an automatic index. Inlined, every join probe
        // re-ran json_each/json_extract over the whole path (720 turns: 25 s in debug, past the store deadline).
        let owners = "WITH active AS MATERIALIZED(SELECT json_extract(value,'$.id') id,json_extract(value,'$.seq') seq FROM json_each(?1)),owners AS(SELECT 'memory' kind,m.id owner_id,coalesce(a.seq,0) seq,m.content text,m.subject,m.importance,m.confidence,m.visibility,m.kind memory_kind,m.source_interaction_id iid,0 start_offset,0 end_offset,NULL source_id,NULL role,0 from_seq FROM memories m LEFT JOIN active a ON a.id=m.source_interaction_id WHERE m.conv_id=?2 AND m.status!='rejected' AND m.review_state='ok' AND (m.source_interaction_id IS NULL OR a.id IS NOT NULL) AND coalesce(a.seq,0)<?3 AND NOT EXISTS(SELECT 1 FROM memory_replacements r JOIN memories replacement ON replacement.id=r.new_id LEFT JOIN active ra ON ra.id=replacement.source_interaction_id WHERE r.old_id=m.id AND replacement.status!='rejected' AND (replacement.source_interaction_id IS NULL OR ra.id IS NOT NULL)) UNION ALL SELECT 'episode',e.id,e.to_seq,e.summary,NULL,0,0,NULL,NULL,NULL,0,0,NULL,NULL,e.from_seq FROM episodes e WHERE e.conv_id=?2 AND e.to_seq<?3 AND e.to_seq<?4 AND NOT EXISTS(SELECT 1 FROM json_each(e.interaction_ids_json) j WHERE j.value NOT IN (SELECT id FROM active)) UNION ALL SELECT 'chunk',t.id,a.seq,t.text,NULL,0,0,NULL,NULL,a.id,t.start_offset,t.end_offset,t.owner_id,CASE WHEN t.kind='user' THEN 'user' ELSE 'assistant' END,0 FROM text_chunks t JOIN active a ON a.id=CASE WHEN t.kind='user' THEN t.owner_id ELSE (SELECT p.interaction_id FROM parts p JOIN versions v ON v.id=p.selected_version_id WHERE v.id=t.owner_id AND p.deleted_at IS NULL AND v.status!='generating') END WHERE t.conv_id=?2 AND a.seq<?3)".to_string();
        let query = s(p, "queryText");
        let qt = rules::tokens(&query);
        let explicit_entities = p.get("entityKeys").is_some();
        let mut entities = p["entityKeys"].as_array().cloned().unwrap_or_default();
        if !explicit_entities && !query.trim().is_empty() {
            let q_padded = format!(" {} ", rules::fact_key(&query));
            let mut seen_ent = HashSet::new();
            for ch in self.rows(
                "SELECT name_key,aliases_json FROM characters WHERE conv_id=? AND active=1",
                &[json!(c)],
            )? {
                let nk = s(&ch, "name_key");
                let nk_norm = rules::fact_key(&nk);
                let mut matched =
                    nk_norm.len() >= 2 && q_padded.contains(&format!(" {nk_norm} "));
                for alias in parsed(&ch, "aliases_json", json!([]))
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    let ak = rules::fact_key(alias);
                    if ak.len() >= 2 && q_padded.contains(&format!(" {ak} ")) {
                        matched = true;
                        if seen_ent.insert(ak.clone()) {
                            entities.push(json!(ak));
                        }
                    }
                }
                if matched && !nk.is_empty() && seen_ent.insert(nk.clone()) {
                    entities.push(json!(nk));
                }
            }
        }
        let match_query = rules::fts(&query, true);
        let mut lexical = HashMap::new();
        let mut metadata = HashMap::new();
        if !match_query.is_empty() {
            for r in self.rows(&format!("{owners} SELECT o.*,bm25(search_fts) rank FROM search_fts f JOIN owners o ON o.kind=f.kind AND o.owner_id=f.owner_id WHERE search_fts MATCH ?5 AND f.conv_id=?2 ORDER BY rank LIMIT 2000"),&[json!(ids),json!(c),json!(start),json!(before),json!(match_query)])? {let key=format!("{}:{}",s(&r,"kind"),s(&r,"owner_id"));let score=1.0/(1.0+lexical.len() as f64*0.015);lexical.insert(key.clone(),score);metadata.insert(key,r);}
        }
        let content_qt: Vec<String> = qt
            .iter()
            .filter(|t| !rules::is_retrieval_stop(t))
            .cloned()
            .collect();
        if metadata.len() >= 2000 && !content_qt.is_empty() {
            let mut present_in_meta = HashSet::new();
            for row in metadata.values() {
                let toks = rules::tokens(&format!("{} {}", s(row, "subject"), s(row, "text")));
                for tok in &content_qt {
                    if toks.contains(tok) {
                        present_in_meta.insert(tok.clone());
                    }
                }
            }
            for tok in content_qt.iter().filter(|t| !present_in_meta.contains(*t)).take(12) {
                let single = format!("\"{tok}\"");
                for r in self.rows(&format!("{owners} SELECT o.*,bm25(search_fts) rank FROM search_fts f JOIN owners o ON o.kind=f.kind AND o.owner_id=f.owner_id WHERE search_fts MATCH ?5 AND f.conv_id=?2 ORDER BY rank LIMIT 24"),&[json!(ids),json!(c),json!(start),json!(before),json!(single)])? {
                    let key = format!("{}:{}", s(&r, "kind"), s(&r, "owner_id"));
                    lexical.entry(key.clone()).or_insert(0.98);
                    metadata.entry(key).or_insert(r);
                }
            }
        }
        // Entity hits must survive an absent embedding model or no lexical term overlap.
        for entity in &entities {
            if let Some(entity) = entity.as_str().filter(|s| !s.is_empty()) {
                for r in self.rows(&format!("{owners} SELECT * FROM owners WHERE kind='memory' AND lower(coalesce(subject,'')||' '||text) LIKE ?5 LIMIT 256"),&[json!(ids),json!(c),json!(start),json!(before),json!(format!("%{entity}%"))])?{metadata.entry(format!("memory:{}",s(&r,"owner_id"))).or_insert(r);}
            }
        }
        // Ambient active-scene NPCs (passed separately from `entityKeys` so rare-anchor detection
        // stays intact) seed high-importance memories when the user writes a brief contextual reply.
        let direct_entity_keys: HashSet<String> = entities
            .iter()
            .filter_map(Value::as_str)
            .map(rules::key)
            .filter(|k| !k.is_empty())
            .collect();
        let mut scene_entities = Vec::<String>::new();
        let mut seen_scene_ent = HashSet::new();
        for se in p["sceneEntities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let k = rules::key(se);
            if k.len() >= 2 && !direct_entity_keys.contains(&k) && seen_scene_ent.insert(k.clone())
            {
                scene_entities.push(k);
                if scene_entities.len() >= 8 {
                    break;
                }
            }
        }
        for se in &scene_entities {
            for r in self.rows(
                &format!("{owners} SELECT * FROM owners WHERE kind='memory' AND lower(coalesce(subject,'')||' '||text) LIKE ?5 ORDER BY importance DESC, seq DESC LIMIT 32"),
                &[json!(ids), json!(c), json!(start), json!(before), json!(format!("%{se}%"))],
            )? {
                metadata
                    .entry(format!("memory:{}", s(&r, "owner_id")))
                    .or_insert(r);
            }
        }
        let mut anchor_by_key: HashMap<String, (String, f64)> = HashMap::new();
        let mut synthetic_memories: Vec<Value> = Vec::new();
        if eligible.seq.len() >= 8 && !explicit_entities && !content_qt.is_empty() {
            let mut row_tokens: HashMap<String, HashSet<String>> =
                HashMap::with_capacity(metadata.len());
            let mut df: HashMap<String, usize> = HashMap::new();
            for (key, row) in &metadata {
                let toks = rules::tokens(&format!("{} {}", s(row, "subject"), s(row, "text")));
                for tok in &content_qt {
                    if toks.contains(tok) {
                        *df.entry(tok.clone()).or_default() += 1;
                    }
                }
                row_tokens.insert(key.clone(), toks);
            }
            let max_anchor_df = (eligible.seq.len() / 5).clamp(3, 12);
            let anchor_tokens: HashSet<String> = content_qt
                .iter()
                .filter(|t| df.get(*t).copied().unwrap_or(0) <= max_anchor_df)
                .cloned()
                .collect();
            let mut memory_matched_anchors: HashSet<String> = HashSet::new();
            for (key, toks) in &row_tokens {
                let mut spec = 0.0f64;
                let mut rarest: Option<(usize, &str)> = None;
                let mut matched_list: Vec<&str> = Vec::new();
                for tok in &anchor_tokens {
                    let freq = df.get(tok).copied().unwrap_or(0);
                    if freq >= 1 && toks.contains(tok) {
                        spec += 1.0 / (freq as f64);
                        matched_list.push(tok.as_str());
                        if rarest.is_none_or(|(best_df, _)| freq < best_df) {
                            rarest = Some((freq, tok.as_str()));
                        }
                    }
                }
                if let Some((_, rarest_tok)) = rarest {
                    anchor_by_key.insert(key.clone(), (rarest_tok.to_owned(), spec));
                    lexical
                        .entry(key.clone())
                        .and_modify(|v| *v = v.max(0.98))
                        .or_insert(0.98);
                    if key.starts_with("memory:") {
                        for tok in matched_list {
                            memory_matched_anchors.insert(tok.to_owned());
                        }
                    }
                }
            }
            let unmatched_anchors: Vec<String> = anchor_tokens
                .iter()
                .filter(|t| !memory_matched_anchors.contains(*t))
                .take(8)
                .cloned()
                .collect();
            if !unmatched_anchors.is_empty() {
                let mut seen_syn = HashSet::new();
                let mut per_tok: HashMap<String, usize> = HashMap::new();
                let scene_knowledge = |iid: &str| -> Result<Vec<Value>> {
                    if iid.is_empty() {
                        return Ok(Vec::new());
                    }
                    let sc = self.one(
                        "SELECT present_json FROM scene_states WHERE conv_id=? AND interaction_id=? ORDER BY rowid DESC LIMIT 1",
                        &[json!(c), json!(iid)],
                    )?;
                    if sc.is_null() {
                        return Ok(Vec::new());
                    }
                    Ok(parsed(&sc, "present_json", json!([]))
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|name| {
                            json!({"key":rules::key(name),"name":name,"state":"knows","via":"witnessed","belief":Value::Null})
                        })
                        .collect())
                };
                for r in self.rows(
                    "SELECT id,a_name,b_name,description,source_interaction_id FROM relationships WHERE conv_id=? AND (validity IS NULL OR validity='ok') ORDER BY created_at DESC",
                    &[json!(c)],
                )? {
                    if synthetic_memories.len() >= 4 {
                        break;
                    }
                    let iid = s(&r, "source_interaction_id");
                    let seq = if iid.is_empty() {
                        0
                    } else if let Some(&s_seq) = eligible.seq.get(&iid) {
                        if s_seq >= start {
                            continue;
                        }
                        s_seq
                    } else {
                        continue;
                    };
                    let text = format!(
                        "{} e {}: {}",
                        s(&r, "a_name"),
                        s(&r, "b_name"),
                        s(&r, "description")
                    );
                    let toks = rules::tokens(&text);
                    if let Some(tok) = unmatched_anchors.iter().find(|t| toks.contains(*t)) {
                        let cnt = per_tok.entry(tok.clone()).or_default();
                        if *cnt >= 2 {
                            continue;
                        }
                        let syn_id = format!("rel:{}", s(&r, "id"));
                        if !seen_syn.insert(syn_id.clone()) {
                            continue;
                        }
                        *cnt += 1;
                        let kn = scene_knowledge(&iid)?;
                        anchor_by_key.insert(format!("memory:{syn_id}"), (tok.clone(), 1.0));
                        synthetic_memories.push(json!({
                            "type":"memory","id":syn_id,"kind":"RELATIONSHIP","subject":r["a_name"],
                            "content":text,"text":text,"importance":0.75,"confidence":0.9,"visibility":"public",
                            "sourceInteractionId":if iid.is_empty(){Value::Null}else{json!(iid)},
                            "interactionId":if iid.is_empty(){Value::Null}else{json!(iid)},
                            "sourceSeq":seq,"seq":seq,"sourceId":Value::Null,"role":Value::Null,
                            "start":0,"end":0,"fromSeq":0,"toSeq":seq,"score":0.92,
                            "parts":{"sem":0.98,"lexical":0.98,"dense":0.0,"ent":0.0},
                            "eligible":true,"knowledge":kn
                        }));
                    }
                }
                for note in self.rows(
                    "SELECT interaction_id,seq,summary FROM interaction_notes WHERE conv_id=? AND seq<? ORDER BY seq DESC",
                    &[json!(c), json!(start)],
                )? {
                    if synthetic_memories.len() >= 4 {
                        break;
                    }
                    let iid = s(&note, "interaction_id");
                    if !eligible.seq.contains_key(&iid) {
                        continue;
                    }
                    let summary = s(&note, "summary");
                    let toks = rules::tokens(&summary);
                    if let Some(tok) = unmatched_anchors.iter().find(|t| toks.contains(*t)) {
                        let cnt = per_tok.entry(tok.clone()).or_default();
                        if *cnt >= 2 {
                            continue;
                        }
                        let syn_id = format!("note:{iid}");
                        if !seen_syn.insert(syn_id.clone()) {
                            continue;
                        }
                        *cnt += 1;
                        let kn = scene_knowledge(&iid)?;
                        let seq = n(&note, "seq");
                        anchor_by_key.insert(format!("memory:{syn_id}"), (tok.clone(), 1.0));
                        synthetic_memories.push(json!({
                            "type":"memory","id":syn_id,"kind":"EVENT","subject":Value::Null,
                            "content":summary,"text":summary,"importance":0.7,"confidence":0.85,"visibility":"public",
                            "sourceInteractionId":iid,"interactionId":iid,"sourceSeq":seq,"seq":seq,
                            "sourceId":Value::Null,"role":Value::Null,"start":0,"end":0,"fromSeq":0,"toSeq":seq,
                            "score":0.90,"parts":{"sem":0.98,"lexical":0.98,"dense":0.0,"ent":0.0},
                            "eligible":true,"knowledge":kn
                        }));
                    }
                }
            }
        }
        let vector = p["queryVec"].as_array().map(|a| {
            a.iter()
                .filter_map(|v| v.as_f64().map(|v| v as f32))
                .collect::<Vec<_>>()
        });
        let model = p["embeddingModel"].as_str().unwrap_or("bge-m3");
        let mut best = Vec::new();
        let mut seen = HashSet::new();
        let mut hybrid = false;
        let rank = |r: &Value, dense: f64| -> Option<Value> {
            let kind = s(r, "kind");
            let lex = *lexical
                .get(&format!("{kind}:{}", s(r, "owner_id")))
                .unwrap_or(&0.0);
            let sem = lex.max(if dense >= 0.4 { dense } else { 0.0 });
            let text = format!("{} {}", s(r, "subject"), s(r, "text"));
            let text_key = rules::key(&text);
            let ent = if entities
                .iter()
                .any(|e| e.as_str().is_some_and(|e| text_key.contains(e)))
            {
                1.0
            } else if kind == "memory"
                && scene_entities.iter().any(|e| text_key.contains(e.as_str()))
            {
                0.45
            } else {
                0.0
            };
            if sem == 0.0 && (kind != "memory" || ent == 0.0) {
                return None;
            }
            let overlap = rules::overlap(&qt, &rules::tokens(&text));
            let score = if kind == "memory" {
                memory_score(
                    sem,
                    overlap,
                    ent,
                    r["importance"].as_f64().unwrap_or(0.5),
                    eligible.max_seq - n(r, "seq"),
                )
            } else if kind == "episode" {
                (0.7 * sem + 0.3 * overlap + 0.12 * ent).min(1.0)
            } else {
                0.7 * sem + 0.3 * overlap
            };
            Some(
                json!({"type":if kind=="chunk"{"raw"}else{kind.as_str()},"id":r["owner_id"],"kind":r["memory_kind"],"subject":r["subject"],"content":r["text"],"text":r["text"],"importance":r["importance"],"confidence":r["confidence"],"visibility":r["visibility"],"sourceInteractionId":r["iid"],"interactionId":r["iid"],"sourceSeq":r["seq"],"seq":r["seq"],"sourceId":r["source_id"],"role":r["role"],"start":r["start_offset"],"end":r["end_offset"],"fromSeq":r["from_seq"],"toSeq":r["seq"],"score":score,"parts":{"sem":sem,"lexical":lex,"dense":dense,"ent":ent},"eligible":true,"knowledge":[]}),
            )
        };
        if let Some(v) = vector
            .as_ref()
            .filter(|v| !v.is_empty() && v.iter().all(|v| v.is_finite()))
        {
            let mut after = String::new();
            loop {
                // The embedding BLOB is decoded to f32 straight from the SQLite buffer (`rows_with_vector`).
                let page=self.rows_with_vector(&format!("{owners} SELECT o.*,e.vec,e.dim FROM embeddings e JOIN owners o ON o.kind=e.owner_type AND o.owner_id=e.owner_id WHERE e.conv_id=?2 AND e.model=?5 AND e.dim=?6 AND (e.owner_type||':'||e.owner_id)>?7 ORDER BY e.owner_type||':'||e.owner_id LIMIT 256"),&[json!(ids),json!(c),json!(start),json!(before),json!(model),json!(v.len()),json!(after)],"vec",v.len())?;
                if page.is_empty() {
                    break;
                }
                for (row, stored) in &page {
                    let key = format!("{}:{}", s(row, "kind"), s(row, "owner_id"));
                    after = key.clone();
                    let Some(vec) = stored else {
                        continue;
                    };
                    hybrid = true;
                    seen.insert(key);
                    if let Some(candidate) = rank(row, rules::cosine(v, vec)) {
                        best.push(candidate);
                    }
                }
                trim_candidates(&mut best, &anchor_by_key);
                if page.len() < 256 {
                    break;
                }
            }
        }
        for (key, row) in metadata {
            if !seen.contains(&key)
                && let Some(candidate) = rank(&row, 0.0)
            {
                best.push(candidate);
            }
        }
        best.extend(synthetic_memories);
        trim_candidates(&mut best, &anchor_by_key);
        best.sort_by(|a, b| {
            b["score"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&a["score"].as_f64().unwrap_or(0.0))
        });
        let knowledge = self.knowledge_at(&c, &eligible)?;
        let limit = p["limit"].as_u64().unwrap_or(24).clamp(1, 64) as usize;

        let mut mem_pool: Vec<Value> = Vec::new();
        let mut ep_pool: Vec<Value> = Vec::new();
        let mut raw_pool: Vec<Value> = Vec::new();
        for candidate in best {
            match candidate["type"].as_str() {
                Some("memory") => mem_pool.push(candidate),
                Some("raw") => raw_pool.push(candidate),
                _ => ep_pool.push(candidate),
            }
        }

        let mut candidates = Vec::new();
        let mut picked_mem_ids = HashSet::new();
        if !anchor_by_key.is_empty() {
            let mut anchor_mems: Vec<(usize, String, f64, f64)> = mem_pool
                .iter()
                .enumerate()
                .filter_map(|(idx, m)| {
                    anchor_by_key
                        .get(&anchor_key(m))
                        .map(|(tok, spec)| (idx, tok.clone(), *spec, m["score"].as_f64().unwrap_or(0.0)))
                })
                .collect();
            anchor_mems.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| b.3.total_cmp(&a.3)));
            let mut covered_toks = HashSet::new();
            let mut chosen_indices = Vec::new();
            for (idx, tok, _, _) in &anchor_mems {
                if chosen_indices.len() >= 4.min(limit) {
                    break;
                }
                if covered_toks.insert(tok.clone()) {
                    chosen_indices.push(*idx);
                }
            }
            for (idx, _, _, _) in &anchor_mems {
                if chosen_indices.len() >= 4.min(limit) {
                    break;
                }
                if !chosen_indices.contains(idx) {
                    chosen_indices.push(*idx);
                }
            }
            for idx in chosen_indices {
                let mut candidate = mem_pool[idx].clone();
                let mid = s(&candidate, "id");
                if picked_mem_ids.insert(mid.clone()) {
                    if candidate["knowledge"].as_array().is_none_or(Vec::is_empty) {
                        candidate["knowledge"] = json!(knowledge.get(&mid).cloned().unwrap_or_default());
                    }
                    candidates.push(candidate);
                }
            }
        }
        for mut candidate in mem_pool {
            if candidates.len() >= limit {
                break;
            }
            let mid = s(&candidate, "id");
            if picked_mem_ids.insert(mid.clone()) {
                if candidate["knowledge"].as_array().is_none_or(Vec::is_empty) {
                    candidate["knowledge"] = json!(knowledge.get(&mid).cloned().unwrap_or_default());
                }
                candidates.push(candidate);
            }
        }
        for ep in ep_pool.into_iter().take(4) {
            candidates.push(ep);
        }

        let mut raw = Vec::new();
        let mut counts = HashMap::<String, usize>::new();
        let mut picked_raw_ids = HashSet::new();
        if !anchor_by_key.is_empty() {
            let mut anchor_raws: Vec<(usize, String, f64, f64)> = raw_pool
                .iter()
                .enumerate()
                .filter_map(|(idx, r)| {
                    anchor_by_key
                        .get(&anchor_key(r))
                        .map(|(tok, spec)| (idx, tok.clone(), *spec, r["score"].as_f64().unwrap_or(0.0)))
                })
                .collect();
            anchor_raws.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| b.3.total_cmp(&a.3)));
            let mut covered_toks = HashSet::new();
            let mut covered_iids = HashSet::new();
            let mut chosen_raw_idx = Vec::new();
            for (idx, tok, _, _) in &anchor_raws {
                if chosen_raw_idx.len() >= 2 {
                    break;
                }
                let iid = s(&raw_pool[*idx], "interactionId");
                if covered_toks.insert(tok.clone()) && covered_iids.insert(iid) {
                    chosen_raw_idx.push(*idx);
                }
            }
            for (idx, _, _, _) in &anchor_raws {
                if chosen_raw_idx.len() >= 2 {
                    break;
                }
                let iid = s(&raw_pool[*idx], "interactionId");
                if !chosen_raw_idx.contains(idx) && covered_iids.insert(iid) {
                    chosen_raw_idx.push(*idx);
                }
            }
            for idx in chosen_raw_idx {
                if raw.len() >= 4 {
                    break;
                }
                let hit = raw_pool[idx].clone();
                let hit_id = s(&hit, "id");
                let iid = s(&hit, "interactionId");
                let hit_role = s(&hit, "role");
                let seq = n(&hit, "seq");
                if !picked_raw_ids.insert(hit_id) {
                    continue;
                }
                let companion = if raw.len() + 1 < 4 && !iid.is_empty() && seq < start {
                    let opp_role = if hit_role == "user" { "assistant" } else { "user" };
                    let row = if opp_role == "user" {
                        self.one(
                            "SELECT id,owner_id,start_offset,end_offset,text FROM text_chunks WHERE conv_id=? AND kind='user' AND owner_id=? ORDER BY start_offset LIMIT 1",
                            &[json!(c), json!(iid)],
                        )?
                    } else {
                        self.one(
                            "SELECT t.id,t.owner_id,t.start_offset,t.end_offset,t.text FROM text_chunks t JOIN parts p ON p.selected_version_id=t.owner_id JOIN versions v ON v.id=p.selected_version_id WHERE t.conv_id=? AND t.kind='asst' AND p.interaction_id=? AND p.deleted_at IS NULL AND v.status!='generating' ORDER BY p.idx,t.start_offset LIMIT 1",
                            &[json!(c), json!(iid)],
                        )?
                    };
                    if !row.is_null() && picked_raw_ids.insert(s(&row, "id")) {
                        let raw_text = s(&row, "text");
                        let clipped = rules::clip(&raw_text, 900).to_owned();
                        let start_off = n(&row, "start_offset");
                        let end_off = start_off + rules::utf16_len(&clipped) as i64;
                        let hit_score = hit["score"].as_f64().unwrap_or(0.5);
                        Some(json!({
                            "type":"raw","id":row["id"],"kind":Value::Null,"subject":Value::Null,
                            "content":clipped,"text":clipped,"importance":0,"confidence":0,"visibility":Value::Null,
                            "sourceInteractionId":iid,"interactionId":iid,"sourceSeq":seq,"seq":seq,
                            "sourceId":row["owner_id"],"role":opp_role,"start":start_off,"end":end_off,
                            "fromSeq":0,"toSeq":seq,"score":hit_score * 0.99,
                            "parts":{"sem":0.95,"lexical":0.95,"dense":0.0,"ent":0.0},"eligible":true,"knowledge":[]
                        }))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(comp) = companion {
                    if hit_role == "user" {
                        raw.push(hit);
                        raw.push(comp);
                    } else {
                        raw.push(comp);
                        raw.push(hit);
                    }
                    *counts.entry(iid).or_default() += 2;
                } else {
                    raw.push(hit);
                    *counts.entry(iid).or_default() += 1;
                }
            }
        }
        for candidate in raw_pool {
            if raw.len() >= 4 {
                break;
            }
            let cid = s(&candidate, "id");
            if picked_raw_ids.contains(&cid) {
                continue;
            }
            let count = counts.entry(s(&candidate, "interactionId")).or_default();
            if *count < 2 {
                picked_raw_ids.insert(cid);
                *count += 1;
                raw.push(candidate);
            }
        }
        Ok(
            json!({"privateMemories":candidates.iter().filter(|m|m["visibility"]=="private").take(14).cloned().collect::<Vec<_>>(),"candidates":candidates,"raw":raw,"method":if hybrid{"hybrid"}else{"lexical"},"embeddingModel":p["embeddingModel"]}),
        )
    }
}
/// Pair without the redundant text copies (see `context_data`).
fn slim_pair(pair: &Value, with_sources: bool) -> Value {
    let present = pair["present_entities"]
        .as_array()
        .or_else(|| pair["present"].as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = json!({
        "id": pair["id"],
        "seq": pair["seq"],
        "user": pair["user"],
        "assistant": pair["assistant"],
        "complete": pair["complete"],
        "versions": pair["versions"],
        "present_entities": present,
    });
    if with_sources {
        out["sources"] = pair["sources"].clone();
    }
    out
}
/// Notes `context::assemble` can use. The timeline only reads notes BEFORE the history window and not
/// covered by an episode. The window is the first pair of the last `take` (preferred on the ladder, minimum in the worst case):
/// a note from the minimum window on never gets in; a note covered by an episode already summarized before the
/// preferred (smallest) window is covered on every step of the ladder. Everything else stays whole.
fn notes_for_prompt(
    notes: Vec<Value>,
    recent: &[Value],
    episodes: &[Value],
    minimum: usize,
    preferred: usize,
) -> Vec<Value> {
    let window = |take: usize| {
        recent
            .get(recent.len().saturating_sub(take.min(recent.len())))
            .map(|p| n(p, "seq"))
    };
    let (Some(widest), Some(narrowest)) = (window(minimum), window(preferred)) else {
        return notes;
    };
    let covered = episodes
        .iter()
        .filter(|e| n(e, "toSeq") < narrowest)
        .flat_map(|e| e["interactionIds"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect::<HashSet<_>>();
    notes
        .into_iter()
        .filter(|note| {
            n(note, "seq") < widest && !covered.contains(s(note, "interaction_id").as_str())
        })
        .collect()
}
pub fn memory_score(sem: f64, overlap: f64, entity: f64, importance: f64, age: i64) -> f64 {
    0.48 * sem
        + 0.22 * overlap
        + 0.15 * entity
        + 0.1 * importance
        + 0.05 / (1.0 + (age.max(0) as f64) / 60.0)
}
fn anchor_key(candidate: &Value) -> String {
    let t = s(candidate, "type");
    let kind = if t == "raw" { "chunk" } else { t.as_str() };
    format!("{kind}:{}", s(candidate, "id"))
}
fn trim_candidates(best: &mut Vec<Value>, anchors: &HashMap<String, (String, f64)>) {
    best.sort_by(|a, b| {
        b["score"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&a["score"].as_f64().unwrap_or(0.0))
    });
    let mut counts = HashMap::new();
    best.retain(|m| {
        if anchors.contains_key(&anchor_key(m)) {
            return true;
        }
        let count = counts.entry(s(m, "type")).or_insert(0);
        *count += 1;
        *count <= if m["type"] == "raw" { 32 } else { 64 }
    });
}

const TIMELINE_CACHE_BYTES: usize = 16 * 1024 * 1024;
/// Narrative timeline up to a point of the path: one snapshot per interaction, keyed by its chained fingerprint.
/// The full view (`narrative::view`) is only built for the memory overview; the context needs just the summary.
pub(crate) struct Timeline {
    key: String,
    conv: String,
    prompt: String,
    anchors: Value,
    /// (fingerprint, snapshot, approximate serialized size)
    snapshots: Vec<(String, std::sync::Arc<Value>, usize)>,
    size: usize,
}
impl Timeline {
    pub(super) fn is_for(&self, conv: &str) -> bool {
        self.conv == conv
    }
    /// What the context assembly reads: the same fields `narrative::view` gives, without the snapshot list.
    pub(super) fn summary(&self) -> Value {
        json!({"version":3,"basis":"narrative","anchors":self.anchors,"current":self.snapshots.last().map(|(_, v, _)| v.as_ref())})
    }
    pub(super) fn view(&self) -> Value {
        let snapshots = self
            .snapshots
            .iter()
            .map(|(_, v, _)| v.as_ref().clone())
            .collect::<Vec<_>>();
        crate::narrative::view(&self.prompt, &snapshots)
    }
}
