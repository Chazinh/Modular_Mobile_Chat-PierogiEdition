//! Direct desktop integration with the official Google Antigravity CLI (`agy acp`)
//! via the Agent Client Protocol (ACP) over JSON-RPC stdio.
//!
//! Desktop-only: on Android (`config.is_android()`), this backend is disabled.
//! Never exposes an HTTP proxy, never reads or extracts OAuth tokens, and runs in
//! an isolated profile/workspace with tools disabled for interactive user turns only.
//! Maintains a persistent ACP session per conversation (`session/new` once,
//! incremental `session/prompt` per turn, `session/resume` / `session/load` across
//! restarts) while leaving ModularChat's memory retrieval and vault schema untouched.
use crate::{Error, Result, config::Config, rules};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex as StdMutex},
    time::Duration,
};
use tokio::sync::{Mutex, watch};
use tracing::{info, warn};

pub const ANTIGRAVITY_PROVIDER_ID: &str = "antigravity";
pub const DEFAULT_ANTIGRAVITY_MODEL: &str = "gemini-helium";
pub const DEFAULT_ANTIGRAVITY_ROUTE: &str = "antigravity:gemini-helium";
pub const NEON_ANTIGRAVITY_MODEL: &str = "gemini-4-neon";
pub const NEON_ANTIGRAVITY_ROUTE: &str = "antigravity:gemini-4-neon";
pub const HYDROGEN_ANTIGRAVITY_MODEL: &str = "gemini-4-hydrogen";
pub const HYDROGEN_ANTIGRAVITY_ROUTE: &str = "antigravity:gemini-4-hydrogen";
pub const ANTIGRAVITY_ROUTES: &[&str] = &[
    DEFAULT_ANTIGRAVITY_ROUTE,
    NEON_ANTIGRAVITY_ROUTE,
];

const ACP_AUTH_URL_PREFIX: &str = "Open the following link to authenticate the ACP server: ";
const MAX_LINE_BYTES: usize = 2 * 1024 * 1024;
const MAX_LIVE_SESSIONS: usize = 8;
const MAX_PERSISTED_SESSIONS: usize = 64;
const MAX_DELIVERED_LINE_HASHES: usize = 512;
const MAX_EXTRA_ACP_TURNS: usize = 8;
const INIT_TIMEOUT: Duration = Duration::from_secs(30);
const SILENT_AUTH_TIMEOUT: Duration = Duration::from_secs(8);
const RPC_TIMEOUT: Duration = Duration::from_secs(45);
const PROMPT_IDLE_TIMEOUT: Duration = Duration::from_secs(180);
const PROMPT_TOTAL_TIMEOUT: Duration = Duration::from_secs(900);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);

/// Identifies whether a turn belongs to a persistent conversation (`conv_id: Some(...)`)
/// or is a one-shot helper call (`conv_id: None`, e.g., style repair).
#[derive(Clone, Debug, Default)]
pub struct TurnSessionContext {
    pub conv_id: Option<String>,
    pub mode: Option<String>,
}

pub fn is_antigravity_route(route: &str) -> bool {
    let lower = route.trim().to_ascii_lowercase();
    lower.starts_with("antigravity:")
        || lower == "gemini-helium"
        || lower == "gemini-4-helium"
        || lower == "helium"
        || lower == "gemini-4-neon"
        || lower == "gemini-neon"
        || lower == "neon"
        || lower == "gemini-4-hydrogen"
        || lower == "gemini-hydrogen"
        || lower == "hydrogen"
}

pub fn strip_model_prefix(route: &str) -> String {
    let trimmed = route.trim();
    let stripped = trimmed
        .strip_prefix("antigravity:")
        .or_else(|| trimmed.strip_prefix("ANTIGRAVITY:"))
        .unwrap_or(trimmed)
        .trim();
    if stripped.is_empty() {
        DEFAULT_ANTIGRAVITY_MODEL.to_owned()
    } else {
        stripped.to_owned()
    }
}

#[derive(Clone, Debug)]
pub struct AntigravityTurnResult {
    pub text: String,
    pub reasoning_chars: usize,
    pub finish_reason: Option<String>,
    pub usage: Value,
    pub capped: bool,
    pub cancelled: bool,
    pub reused_session: bool,
}

fn sha256_hex(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(64);
    for b in digest {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[derive(Clone, Debug)]
struct TurnParts {
    system_prompt: Option<String>,
    system_hash: String,
    persona: Option<String>,
    seed_history_prefix: String,
    last_is_user: bool,
    seed_prompt: String,
    incremental_prompt: String,
    prior_dialogue_len: usize,
    last_assistant_text: Option<String>,
    last_assistant_hash: Option<String>,
}

fn extract_persona_name(system_prompt: Option<&str>) -> Option<String> {
    let sys = system_prompt?;
    let marker = "\n[PERSONA DO USUÁRIO]\nO usuário interpreta ";
    let rest = sys.split_once(marker)?.1;
    let name = rest.split_once(',')?.0.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn extract_turn_parts(messages: &[Value]) -> TurnParts {
    let mut system_parts: Vec<String> = Vec::new();
    let mut dialogue: Vec<(&str, String)> = Vec::new();
    for msg in messages {
        let role = msg["role"].as_str().unwrap_or_default();
        let text = match &msg["content"] {
            Value::String(s) => s.clone(),
            Value::Array(items) => items
                .iter()
                .filter_map(|it| it["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if role == "system" {
            system_parts.push(trimmed.to_owned());
        } else if matches!(role, "user" | "assistant") {
            dialogue.push((role, trimmed.to_owned()));
        }
    }

    let anti_tool_guard = "Modo de conversa interativa (ModularChat): responda apenas com o texto da resposta solicitada. Não use ferramentas, não leia ou escreva arquivos, não execute comandos de terminal e não mencione ambiente de desenvolvimento.";
    let system_prompt = if system_parts.is_empty() {
        Some(anti_tool_guard.to_owned())
    } else {
        Some(format!("{anti_tool_guard}\n\n{}", system_parts.join("\n\n")))
    };
    let system_hash = sha256_hex(system_prompt.as_deref().unwrap_or_default());
    let persona = extract_persona_name(system_prompt.as_deref());

    let last_is_user = dialogue.last().is_some_and(|(r, _)| *r == "user");
    let split_at = if last_is_user {
        dialogue.len().saturating_sub(1)
    } else {
        dialogue.len()
    };

    let mut seed_history_prefix = String::new();
    if split_at > 0 {
        seed_history_prefix.push_str("[Histórico recente da conversa]\n");
        for (role, text) in &dialogue[..split_at] {
            let label = if *role == "user" {
                "Usuário"
            } else {
                "Assistente"
            };
            seed_history_prefix.push_str(label);
            seed_history_prefix.push_str(":\n");
            seed_history_prefix.push_str(text);
            seed_history_prefix.push_str("\n\n");
        }
        if last_is_user {
            seed_history_prefix.push_str("[Mensagem atual do usuário]\n");
        }
    }

    let seed_prompt = if dialogue.is_empty() {
        String::new()
    } else if last_is_user {
        format!("{seed_history_prefix}{}", dialogue[split_at].1)
            .trim()
            .to_owned()
    } else {
        seed_history_prefix.trim().to_owned()
    };

    let incremental_prompt = if last_is_user {
        dialogue[split_at].1.clone()
    } else {
        seed_prompt.clone()
    };

    let last_assistant_text = if split_at > 0 && dialogue[split_at - 1].0 == "assistant" {
        Some(dialogue[split_at - 1].1.clone())
    } else {
        None
    };
    let last_assistant_hash = last_assistant_text.as_deref().map(sha256_hex);

    TurnParts {
        system_prompt,
        system_hash,
        persona,
        seed_history_prefix,
        last_is_user,
        seed_prompt,
        incremental_prompt,
        prior_dialogue_len: split_at,
        last_assistant_text,
        last_assistant_hash,
    }
}

/// Converts ModularChat's assembled OpenAI-style `messages[]` into:
/// - `system_prompt`: text to attach via `_meta.antigravity.systemPrompt.append`
/// - `turn_prompt`: serialized dialogue history + latest user message (for initial seeding / one-shot calls)
pub fn format_messages_for_acp(messages: &[Value]) -> (Option<String>, String) {
    let parts = extract_turn_parts(messages);
    (parts.system_prompt, parts.seed_prompt)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionContextState {
    #[serde(default)]
    delivered_line_hashes: Vec<String>,
    #[serde(default)]
    recent_recall_turns: HashMap<String, usize>,
    #[serde(default)]
    memory_indices: HashMap<String, u32>,
    #[serde(default)]
    next_memory_index: u32,
    #[serde(default)]
    last_thread_hashes: Vec<String>,
    #[serde(default)]
    last_scene_hash: Option<String>,
    #[serde(default)]
    last_time_hash: Option<String>,
    #[serde(default)]
    last_knowledge_hash: Option<String>,
    #[serde(default)]
    last_npc_set_hash: Option<String>,
    #[serde(default)]
    last_style_anchor: Option<String>,
    #[serde(default)]
    acp_turns: usize,
}

const RECENT_RECALL_WINDOW_TURNS: usize = 3;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedSession {
    session_id: String,
    system_hash: String,
    #[serde(default)]
    last_assistant_hashes: Vec<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    thought_level: Option<String>,
    #[serde(default)]
    updated_at: i64,
    #[serde(default)]
    context_state: SessionContextState,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedSessionFile {
    #[serde(default)]
    sessions: HashMap<String, PersistedSession>,
}

fn can_reuse_session(saved: &PersistedSession, parts: &TurnParts, mode: Option<&str>) -> bool {
    if mode.is_some_and(|m| {
        m.eq_ignore_ascii_case("edit")
            || m.eq_ignore_ascii_case("regenerate")
            || m.eq_ignore_ascii_case("repair")
    }) {
        return false;
    }
    if saved.system_hash != parts.system_hash {
        return false;
    }
    if parts.prior_dialogue_len == 0 {
        return false;
    }
    let window_pairs = (parts.prior_dialogue_len / 2).max(8);
    if saved.context_state.acp_turns > window_pairs + MAX_EXTRA_ACP_TURNS {
        return false;
    }
    let Some(ref last_hash) = parts.last_assistant_hash else {
        return false;
    };
    saved.last_assistant_hashes.iter().any(|h| h == last_hash)
}

#[derive(Debug)]
struct ParsedLastUser {
    live_header: Option<String>,
    sections: Vec<(String, String)>,
    user_body: String,
    tail_reminder: Option<String>,
}

fn parse_last_user(raw: &str) -> ParsedLastUser {
    let mut live_header = None;
    let mut sections = Vec::new();
    let mut after_live = raw;

    if raw.starts_with("[CONTEXTO ATUAL DA HISTÓRIA")
        && let Some(end_idx) = raw.find("\n[FIM DO CONTEXTO]")
    {
        let block = &raw[..end_idx];
        if let Some(nl) = block.find('\n') {
            live_header = Some(block[..nl].to_owned());
            let inner = block[nl + 1..].trim_start_matches('\n');
            if !inner.is_empty() {
                for (i, chunk) in inner.split("\n\n[").enumerate() {
                    let full = if i == 0 {
                        chunk.to_owned()
                    } else {
                        format!("[{chunk}")
                    };
                    if let Some(snl) = full.find('\n') {
                        sections.push((full[..snl].to_owned(), full[snl + 1..].to_owned()));
                    } else {
                        sections.push((full, String::new()));
                    }
                }
            }
            after_live = raw[end_idx + "\n[FIM DO CONTEXTO]".len()..].trim_start_matches('\n');
        }
    }

    let (user_body, tail_reminder) = if let Some(idx) = after_live.rfind("\n\n[Lembrete:") {
        (
            after_live[..idx].to_owned(),
            Some(after_live[idx + 2..].to_owned()),
        )
    } else if after_live.starts_with("[Lembrete:") {
        (String::new(), Some(after_live.to_owned()))
    } else {
        (after_live.to_owned(), None)
    };

    ParsedLastUser {
        live_header,
        sections,
        user_body,
        tail_reminder,
    }
}

fn push_unique_hash(hashes: &mut Vec<String>, h: String) {
    if !hashes.iter().any(|existing| existing == &h) {
        hashes.push(h);
        if hashes.len() > MAX_DELIVERED_LINE_HASHES {
            let overflow = hashes.len() - MAX_DELIVERED_LINE_HASHES;
            hashes.drain(..overflow);
        }
    }
}

fn split_memory_tag(line: &str) -> Option<(u32, &str)> {
    let rest = line.strip_prefix("[M")?;
    let end = rest.find(']')?;
    let num: u32 = rest[..end].parse().ok()?;
    let after = rest[end + 1..].strip_prefix(' ')?;
    Some((num, after))
}

fn compact_knowledge_lines(body: &str, persona: Option<&str>) -> (Vec<String>, String) {
    let persona_key = persona.map(rules::key).unwrap_or_default();
    let mut npc_lines = Vec::new();
    let mut npc_keys = Vec::new();
    for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((name, groups)) = line.split_once(": ") else {
            continue;
        };
        let key = rules::key(name);
        if !persona_key.is_empty() && key == persona_key {
            continue;
        }
        npc_keys.push(key);
        let kept: Vec<&str> = groups
            .split("; ")
            .map(str::trim)
            .filter(|g| !g.is_empty() && !g.starts_with("NÃO sabe e não pode agir sobre "))
            .collect();
        if kept.is_empty() {
            npc_lines.push(format!("{name}: nenhum dos [Mi] acima"));
        } else {
            npc_lines.push(format!("{name}: {}", kept.join("; ")));
        }
    }
    npc_keys.sort();
    npc_keys.dedup();
    (npc_lines, sha256_hex(&npc_keys.join("|")))
}

fn filter_group_items(group: &str, allowed_indices: &HashSet<u32>) -> Option<String> {
    let prefix = if let Some(rest) = group.strip_prefix("sabe ") {
        ("sabe ", rest)
    } else if let Some(rest) = group.strip_prefix("acredita (pode estar errado) ") {
        ("acredita (pode estar errado) ", rest)
    } else {
        return None;
    };
    let mut kept = Vec::new();
    let bytes = prefix.1.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let Some(rel) = prefix.1[i..].find("[M") else {
            break;
        };
        let start = i + rel;
        let num_start = start + 2;
        let Some(close_rel) = prefix.1[num_start..].find(']') else {
            break;
        };
        let num_end = num_start + close_rel;
        let Ok(idx) = prefix.1[num_start..num_end].parse::<u32>() else {
            i = num_end + 1;
            continue;
        };
        let mut item_end = num_end + 1;
        // Include optional belief suffix like " (acha que foi o vento)"
        if prefix.1[item_end..].starts_with(" (")
            && let Some(paren_rel) = prefix.1[item_end + 2..].find(')')
        {
            item_end = item_end + 2 + paren_rel + 1;
        }
        if allowed_indices.contains(&idx) {
            kept.push(prefix.1[start..item_end].to_owned());
        }
        i = item_end;
    }
    if kept.is_empty() {
        None
    } else {
        Some(format!("{}{}", prefix.0, kept.join(", ")))
    }
}

fn filter_knowledge_to_indices(
    compacted_lines: &[String],
    allowed_indices: &HashSet<u32>,
) -> Vec<String> {
    let mut out = Vec::new();
    for line in compacted_lines {
        let Some((name, groups)) = line.split_once(": ") else {
            continue;
        };
        let kept: Vec<String> = groups
            .split("; ")
            .filter_map(|g| filter_group_items(g.trim(), allowed_indices))
            .collect();
        if !kept.is_empty() {
            out.push(format!("{name}: {}", kept.join("; ")));
        }
    }
    out
}

fn extract_style_clause(tail_reminder: &str) -> Option<&str> {
    let start = tail_reminder.find("ESTILO E LIMITES OBRIGATÓRIOS:")?;
    let rest = &tail_reminder[start..];
    let end = [
        "; tudo na mensagem",
        "; continue exatamente",
        "; não escreva nada por ",
        "]",
    ]
    .iter()
    .filter_map(|marker| rest.find(marker))
    .min()
    .unwrap_or(rest.len());
    Some(rest[..end].trim())
}

fn remap_memory_indices_in_line(line: &str, remap: &HashMap<u32, u32>) -> String {
    if remap.is_empty() || !line.contains("[M") {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len() + 8);
    let mut i = 0;
    while i < line.len() {
        let Some(rel) = line[i..].find("[M") else {
            out.push_str(&line[i..]);
            break;
        };
        let start = i + rel;
        out.push_str(&line[i..start]);
        let num_start = start + 2;
        if let Some(close_rel) = line[num_start..].find(']') {
            let num_end = num_start + close_rel;
            if let Ok(orig) = line[num_start..num_end].parse::<u32>() {
                let mapped = remap.get(&orig).copied().unwrap_or(orig);
                let _ = write!(&mut out, "[M{mapped}]");
                i = num_end + 1;
                continue;
            }
        }
        out.push_str("[M");
        i = num_start;
    }
    out
}

fn line_section_tag(header: &str) -> Option<&'static str> {
    if header.starts_with("[LINHA DO TEMPO ANTERIOR") {
        Some("tl")
    } else if header.starts_with("[RELAÇÕES") {
        Some("rel")
    } else {
        None
    }
}

fn format_compacted_knowledge_body(npc_lines: &[String], incremental: bool) -> String {
    if npc_lines.is_empty() {
        String::new()
    } else if incremental {
        format!(
            "Regra fechada (somente para os [Mi] novos abaixo): cada NPC só sabe/acredita nos [Mi] indicados (desconhece os demais novos).\n{}",
            npc_lines.join("\n")
        )
    } else {
        format!(
            "Regra fechada: cada NPC só sabe/acredita nos [Mi] listados para si (desconhece os demais).\n{}",
            npc_lines.join("\n")
        )
    }
}

fn prepare_acp_prompt_and_state(
    parts: &TurnParts,
    saved: Option<&PersistedSession>,
    mode: Option<&str>,
) -> (String, SessionContextState) {
    let reused = saved.is_some();
    let mut state = saved
        .map(|s| s.context_state.clone())
        .unwrap_or_default();
    if reused {
        state.acp_turns = state.acp_turns.saturating_add(1);
    } else {
        state = SessionContextState {
            acp_turns: (parts.prior_dialogue_len / 2) + 1,
            ..SessionContextState::default()
        };
    }

    if !parts.last_is_user {
        return (parts.seed_prompt.clone(), state);
    }

    let parsed = parse_last_user(&parts.incremental_prompt);
    let mut out_sections = Vec::<String>::new();

    // Pre-inspect knowledge and memories together so delta updates stay self-contained.
    let knowledge_sec = parsed
        .sections
        .iter()
        .find(|(h, _)| h.starts_with("[CONHECIMENTO POR PERSONAGEM"));
    let memories_sec = parsed
        .sections
        .iter()
        .find(|(h, _)| h.starts_with("[MEMÓRIAS RELEVANTES"));

    let (raw_compacted_npc_lines, npc_set_hash) = knowledge_sec
        .map(|(_, body)| compact_knowledge_lines(body, parts.persona.as_deref()))
        .unwrap_or_else(|| (Vec::new(), String::new()));

    let delivered_snapshot: HashSet<String> = if reused {
        state.delivered_line_hashes.iter().cloned().collect()
    } else {
        HashSet::new()
    };
    let prev_recall_turns: HashMap<String, usize> = if reused {
        saved
            .map(|s| s.context_state.recent_recall_turns.clone())
            .unwrap_or_default()
    } else {
        HashMap::new()
    };
    let current_turn = state.acp_turns;
    state
        .recent_recall_turns
        .retain(|_, t| current_turn.saturating_sub(*t) <= 6);
    if !reused {
        state.memory_indices.clear();
        state.next_memory_index = 0;
        state.last_thread_hashes.clear();
    }

    let mut index_remap: HashMap<u32, u32> = HashMap::new();
    let mut new_memory_lines: Vec<String> = Vec::new();
    let mut new_memory_indices: HashSet<u32> = HashSet::new();
    let mut all_memory_lines: Vec<String> = Vec::new();
    let mut mem_hashes: Vec<(String, bool)> = Vec::new();
    if let Some((_, mem_body)) = memories_sec {
        for line in mem_body.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let (idx_opt, norm) = match split_memory_tag(line) {
                Some((idx, rest)) => (Some(idx), rest),
                None => (None, line),
            };
            let is_pinned = norm.starts_with("(fixada, ") || norm.starts_with("(fixada)");
            let h = sha256_hex(&format!("mem:{norm}"));
            // Assign a session-stable [M#] index so chronological re-sorting in context.rs never
            // reuses an earlier turn's [M1]/[M2] label for a different memory in the same session.
            let (stable_idx_opt, rendered_line) = if let Some(orig_idx) = idx_opt {
                let stable_idx = if let Some(&existing) = state.memory_indices.get(&h) {
                    existing
                } else {
                    state.next_memory_index = state.next_memory_index.saturating_add(1).max(1);
                    let assigned = state.next_memory_index;
                    state.memory_indices.insert(h.clone(), assigned);
                    assigned
                };
                index_remap.insert(orig_idx, stable_idx);
                (Some(stable_idx), format!("[M{stable_idx}] {norm}"))
            } else {
                (None, line.to_owned())
            };
            all_memory_lines.push(rendered_line.clone());
            let already_active = if !reused {
                false
            } else if is_pinned {
                delivered_snapshot.contains(&h)
            } else {
                prev_recall_turns
                    .get(&h)
                    .is_some_and(|&t| current_turn.saturating_sub(t) <= RECENT_RECALL_WINDOW_TURNS)
            };
            if !already_active {
                new_memory_lines.push(rendered_line);
                if let Some(stable_idx) = stable_idx_opt {
                    new_memory_indices.insert(stable_idx);
                }
            }
            if is_pinned {
                push_unique_hash(&mut state.delivered_line_hashes, h.clone());
            }
            mem_hashes.push((h, is_pinned));
        }
    }

    let compacted_npc_lines: Vec<String> = raw_compacted_npc_lines
        .iter()
        .map(|l| remap_memory_indices_in_line(l, &index_remap))
        .collect();
    let compacted_knowledge_body = format_compacted_knowledge_body(&compacted_npc_lines, false);
    let knowledge_hash = (!compacted_knowledge_body.is_empty())
        .then(|| sha256_hex(&compacted_knowledge_body));

    let prev_knowledge_hash = saved.and_then(|s| s.context_state.last_knowledge_hash.clone());
    let prev_npc_set_hash = saved.and_then(|s| s.context_state.last_npc_set_hash.clone());
    let npc_set_changed = reused
        && prev_npc_set_hash.is_some()
        && prev_npc_set_hash.as_deref() != Some(npc_set_hash.as_str());

    let (emit_knowledge_body, emit_memories_lines, emitted_all_memories): (
        Option<String>,
        Option<Vec<String>>,
        bool,
    ) = if !reused {
        let kb = (!compacted_knowledge_body.is_empty()).then_some(compacted_knowledge_body);
        let ml = (!all_memory_lines.is_empty()).then_some(all_memory_lines);
        (kb, ml, true)
    } else if !new_memory_lines.is_empty() && !npc_set_changed {
        let filtered_npc = filter_knowledge_to_indices(&compacted_npc_lines, &new_memory_indices);
        let kb = if filtered_npc.is_empty() {
            None
        } else {
            Some(format_compacted_knowledge_body(&filtered_npc, true))
        };
        (kb, Some(new_memory_lines), false)
    } else if knowledge_hash.is_some() && knowledge_hash != prev_knowledge_hash {
        let kb = (!compacted_knowledge_body.is_empty()).then_some(compacted_knowledge_body);
        let ml = (!all_memory_lines.is_empty()).then_some(all_memory_lines);
        (kb, ml, true)
    } else if !new_memory_lines.is_empty() {
        let kb = (!compacted_knowledge_body.is_empty()).then_some(compacted_knowledge_body);
        let ml = (!all_memory_lines.is_empty()).then_some(all_memory_lines);
        (kb, ml, true)
    } else {
        (None, None, false)
    };

    if emit_memories_lines.is_some() {
        for (h, is_pinned) in &mem_hashes {
            if *is_pinned {
                continue;
            }
            let was_recent = prev_recall_turns
                .get(h)
                .is_some_and(|&t| current_turn.saturating_sub(t) <= RECENT_RECALL_WINDOW_TURNS);
            if emitted_all_memories || !was_recent {
                state.recent_recall_turns.insert(h.clone(), current_turn);
            }
        }
    }

    if knowledge_hash.is_some() {
        state.last_knowledge_hash = knowledge_hash;
        state.last_npc_set_hash = Some(npc_set_hash);
    }

    let prev_thread_hashes: Vec<String> = if reused {
        saved
            .map(|s| s.context_state.last_thread_hashes.clone())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut saw_threads_section = false;

    for (hdr, body) in &parsed.sections {
        if hdr.starts_with("[CONHECIMENTO POR PERSONAGEM") {
            if let Some(ref kb) = emit_knowledge_body {
                out_sections.push(format!("{hdr}\n{kb}"));
            }
            continue;
        }
        if hdr.starts_with("[MEMÓRIAS RELEVANTES") {
            if let Some(ref ml) = emit_memories_lines {
                out_sections.push(format!("{hdr}\n{}", ml.join("\n")));
            }
            continue;
        }
        if hdr.starts_with("[THREADS ABERTAS") {
            saw_threads_section = true;
            let lines: Vec<String> = body
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect();
            let cur_hashes: Vec<String> = lines
                .iter()
                .map(|l| sha256_hex(&format!("thr:{l}")))
                .collect();
            let cur_set: HashSet<&str> = cur_hashes.iter().map(String::as_str).collect();
            let prev_set: HashSet<&str> = prev_thread_hashes.iter().map(String::as_str).collect();
            let removed_any = reused && prev_thread_hashes.iter().any(|h| !cur_set.contains(h.as_str()));
            if !reused {
                if !lines.is_empty() {
                    out_sections.push(format!("{hdr}\n{}", lines.join("\n")));
                }
            } else if removed_any {
                if lines.is_empty() {
                    out_sections.push(
                        "[THREADS ABERTAS — atualizadas]\nTodas as pendências anteriores foram resolvidas ou desmentidas.".to_owned(),
                    );
                } else {
                    out_sections.push(format!(
                        "[THREADS ABERTAS — lista atualizada; pendências anteriores ausentes foram resolvidas ou desmentidas]\n{}",
                        lines.join("\n")
                    ));
                }
            } else {
                let added: Vec<String> = lines
                    .iter()
                    .zip(cur_hashes.iter())
                    .filter(|(_, h)| !prev_set.contains(h.as_str()))
                    .map(|(l, _)| l.clone())
                    .collect();
                if !added.is_empty() {
                    out_sections.push(format!("{hdr}\n{}", added.join("\n")));
                }
            }
            state.last_thread_hashes = cur_hashes;
            continue;
        }
        if let Some(tag) = line_section_tag(hdr) {
            let mut kept = Vec::new();
            for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
                let h = sha256_hex(&format!("{tag}:{line}"));
                if !reused || !delivered_snapshot.contains(&h) {
                    kept.push(line.to_owned());
                }
                push_unique_hash(&mut state.delivered_line_hashes, h);
            }
            if !kept.is_empty() {
                out_sections.push(format!("{hdr}\n{}", kept.join("\n")));
            }
            continue;
        }
        if hdr.starts_with("[ARCOS ANTERIORES RELEVANTES") {
            let mut kept = Vec::new();
            for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
                let h = sha256_hex(&format!("arc:{line}"));
                let already_recent = reused
                    && prev_recall_turns
                        .get(&h)
                        .is_some_and(|&t| current_turn.saturating_sub(t) <= RECENT_RECALL_WINDOW_TURNS);
                if !already_recent {
                    kept.push(line.to_owned());
                    state.recent_recall_turns.insert(h, current_turn);
                }
            }
            if !kept.is_empty() {
                out_sections.push(format!("{hdr}\n{}", kept.join("\n")));
            }
            continue;
        }
        if hdr.starts_with("[TRECHOS ORIGINAIS ANTIGOS CITADOS") {
            let mut kept = Vec::new();
            for para in body.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
                let h = sha256_hex(&format!("raw:{para}"));
                let already_recent = reused
                    && prev_recall_turns
                        .get(&h)
                        .is_some_and(|&t| current_turn.saturating_sub(t) <= RECENT_RECALL_WINDOW_TURNS);
                if !already_recent {
                    kept.push(para.to_owned());
                    state.recent_recall_turns.insert(h, current_turn);
                }
            }
            if !kept.is_empty() {
                out_sections.push(format!("{hdr}\n{}", kept.join("\n\n")));
            }
            continue;
        }
        if hdr.starts_with("[CENA ATUAL") || hdr.starts_with("[CENA ANTERIOR") {
            let h = sha256_hex(&format!("{hdr}\n{body}"));
            let is_transition = hdr.contains("transição de cena detectada");
            if !reused || is_transition || state.last_scene_hash.as_deref() != Some(h.as_str()) {
                out_sections.push(if body.is_empty() {
                    hdr.clone()
                } else {
                    format!("{hdr}\n{body}")
                });
            }
            state.last_scene_hash = Some(h);
            continue;
        }
        if hdr.starts_with("[TEMPO NARRATIVO ANTERIOR") {
            let h = sha256_hex(body);
            if !reused || state.last_time_hash.as_deref() != Some(h.as_str()) {
                out_sections.push(format!("{hdr}\n{body}"));
            }
            state.last_time_hash = Some(h);
            continue;
        }
        // [PROVENIÊNCIA DE CITAÇÕES RECENTES] and any other section are emitted directly.
        out_sections.push(if body.is_empty() {
            hdr.clone()
        } else {
            format!("{hdr}\n{body}")
        });
    }
    if reused && !saw_threads_section && !prev_thread_hashes.is_empty() {
        out_sections.push(
            "[THREADS ABERTAS — atualizadas]\nTodas as pendências anteriores foram resolvidas ou desmentidas.".to_owned(),
        );
        state.last_thread_hashes.clear();
    }

    let mut prompt_last = String::new();
    if !out_sections.is_empty() {
        let header = if reused {
            "[CONTEXTO ATUAL DA HISTÓRIA — atualização incremental]"
        } else {
            parsed
                .live_header
                .as_deref()
                .unwrap_or("[CONTEXTO ATUAL DA HISTÓRIA]")
        };
        prompt_last.push_str(header);
        prompt_last.push_str("\n\n");
        prompt_last.push_str(&out_sections.join("\n\n"));
        prompt_last.push_str("\n[FIM DO CONTEXTO]\n\n");
    }

    prompt_last.push_str(&parsed.user_body);

    if let Some(ref tail) = parsed.tail_reminder {
        let style_clause = extract_style_clause(tail);
        if !reused {
            if let Some(sc) = style_clause {
                state.last_style_anchor = Some(sc.to_owned());
            }
            if !prompt_last.is_empty() {
                prompt_last.push_str("\n\n");
            }
            prompt_last.push_str(tail);
        } else {
            let is_continue = mode.is_some_and(|m| m.eq_ignore_ascii_case("continue"))
                || tail.contains("continue exatamente de onde a resposta parou");
            let style_changed = match style_clause {
                Some(sc) => state.last_style_anchor.as_deref() != Some(sc),
                None => false,
            };
            if let Some(sc) = style_clause {
                state.last_style_anchor = Some(sc.to_owned());
            }
            if is_continue || style_changed {
                let mut pieces = Vec::new();
                if let Some(sc) = style_clause {
                    pieces.push(sc);
                }
                if is_continue {
                    pieces.push("continue exatamente de onde a resposta parou");
                }
                if !pieces.is_empty() {
                    if !prompt_last.is_empty() {
                        prompt_last.push_str("\n\n");
                    }
                    prompt_last.push_str(&format!("[Lembrete: {}]", pieces.join("; ")));
                }
            }
        }
    }

    let final_prompt = if reused {
        prompt_last
    } else {
        format!("{}{}", parts.seed_history_prefix, prompt_last)
            .trim()
            .to_owned()
    };
    (final_prompt, state)
}

fn sessions_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join("acp_sessions.json")
}

fn load_persisted_sessions(profile_dir: &Path) -> HashMap<String, PersistedSession> {
    let path = sessions_file_path(profile_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return HashMap::new();
    };
    serde_json::from_str::<PersistedSessionFile>(&text)
        .map(|f| f.sessions)
        .unwrap_or_default()
}

fn save_persisted_sessions(profile_dir: &Path, sessions: &mut HashMap<String, PersistedSession>) {
    if sessions.len() > MAX_PERSISTED_SESSIONS {
        let mut by_age: Vec<(String, i64)> = sessions
            .iter()
            .map(|(k, v)| (k.clone(), v.updated_at))
            .collect();
        by_age.sort_by_key(|(_, ts)| *ts);
        let remove_count = sessions.len() - MAX_PERSISTED_SESSIONS;
        for (k, _) in by_age.into_iter().take(remove_count) {
            sessions.remove(&k);
        }
    }
    let _ = std::fs::create_dir_all(profile_dir);
    let path = sessions_file_path(profile_dir);
    let tmp = profile_dir.join("acp_sessions.json.tmp");
    let payload = PersistedSessionFile {
        sessions: sessions.clone(),
    };
    if let Ok(text) = serde_json::to_string_pretty(&payload)
        && std::fs::write(&tmp, text).is_ok()
    {
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

fn collect_select_values(option: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for entry in option["options"].as_array().into_iter().flatten() {
        if let Some(val) = entry["value"].as_str() {
            out.push(val.to_owned());
        } else if let Some(group) = entry["options"].as_array() {
            for item in group {
                if let Some(val) = item["value"].as_str() {
                    out.push(val.to_owned());
                }
            }
        }
    }
    out
}

/// Resolves the ACP `configId` and model value to pass to `session/set_config_option`.
pub fn select_antigravity_model(
    config_options: &[Value],
    requested: &str,
) -> Option<(String, String)> {
    let model_opt = config_options.iter().find(|opt| {
        (opt["id"].as_str() == Some("model") || opt["category"].as_str() == Some("model"))
            && opt["type"].as_str() == Some("select")
    });
    let Some(opt) = model_opt else {
        return Some(("model".to_owned(), requested.to_owned()));
    };
    let config_id = opt["id"].as_str().unwrap_or("model").to_owned();
    let values = collect_select_values(opt);
    let req_lower = requested.trim().to_ascii_lowercase();

    if let Some(found) = values
        .iter()
        .find(|v| v.eq_ignore_ascii_case(req_lower.as_str()))
    {
        return Some((config_id, found.clone()));
    }

    let wants_neon = req_lower.contains("neon") && !req_lower.contains("orchestrator");
    let wants_hydrogen = req_lower.contains("hydrogen");
    let wants_helium = req_lower.contains("helium");
    let wants_carbon = req_lower.contains("carbon") && !req_lower.contains("orchestrator");

    let candidates: &[&str] = if wants_neon {
        &["gemini-4-neon", "gemini-neon", "neon"]
    } else if wants_hydrogen {
        &["gemini-4-hydrogen", "gemini-hydrogen", "hydrogen"]
    } else if wants_carbon {
        &["gemini-4-carbon", "gemini-carbon", "carbon"]
    } else if wants_helium {
        &["gemini-helium", "gemini-4-helium", "helium"]
    } else {
        &[]
    };
    for candidate in candidates {
        if let Some(found) = values
            .iter()
            .find(|v| v.eq_ignore_ascii_case(candidate))
        {
            return Some((config_id, found.clone()));
        }
    }
    if wants_neon {
        if let Some(found) = values.iter().find(|v| {
            let l = v.to_ascii_lowercase();
            l.contains("neon") && !l.contains("orchestrator")
        }) {
            return Some((config_id, found.clone()));
        }
    } else if wants_hydrogen {
        if let Some(found) = values
            .iter()
            .find(|v| v.to_ascii_lowercase().contains("hydrogen"))
        {
            return Some((config_id, found.clone()));
        }
    } else if wants_carbon {
        if let Some(found) = values.iter().find(|v| {
            let l = v.to_ascii_lowercase();
            l.contains("carbon") && !l.contains("orchestrator")
        }) {
            return Some((config_id, found.clone()));
        }
    } else if wants_helium {
        if let Some(found) = values
            .iter()
            .find(|v| v.to_ascii_lowercase().contains("helium"))
        {
            return Some((config_id, found.clone()));
        }
    } else if let Some(found) = values.iter().find(|v| {
        let l = v.to_ascii_lowercase();
        l == req_lower
            || l.strip_suffix("-low").is_some_and(|b| b == req_lower)
            || l.strip_suffix("-medium").is_some_and(|b| b == req_lower)
            || l.strip_suffix("-high").is_some_and(|b| b == req_lower)
            || l.strip_suffix("-xhigh").is_some_and(|b| b == req_lower)
    }) {
        return Some((config_id, found.clone()));
    }
    Some((config_id, requested.to_owned()))
}

pub fn select_helium_model(config_options: &[Value], requested: &str) -> Option<(String, String)> {
    select_antigravity_model(config_options, requested)
}

/// Resolves the ACP `thought_level` config option for deep thinking ON (`high`/`medium`)
/// or OFF (minimum advertised level: `off`/`none`/`disabled`/`minimal`/`low`).
pub fn select_thought_level(
    config_options: &[Value],
    thinking_enabled: bool,
    requested_effort: Option<&str>,
) -> Option<(String, String)> {
    let opt = config_options.iter().find(|opt| {
        opt["category"].as_str() == Some("thought_level")
            && opt["type"].as_str() == Some("select")
    })?;
    let config_id = opt["id"].as_str()?.to_owned();
    let values = collect_select_values(opt);
    if values.is_empty() {
        return None;
    }

    let priorities: Vec<&str> = if !thinking_enabled {
        vec!["off", "none", "disabled", "minimal", "low"]
    } else {
        match requested_effort.map(|e| e.trim().to_ascii_lowercase()).as_deref() {
            Some("medium") => vec!["medium", "low", "high"],
            Some("low") => vec!["low", "medium", "high"],
            Some("xhigh") => vec!["xhigh", "high", "medium"],
            _ => vec!["high", "xhigh", "medium"],
        }
    };

    for wanted in priorities {
        if let Some(found) = values.iter().find(|v| v.eq_ignore_ascii_case(wanted)) {
            return Some((config_id, found.clone()));
        }
    }
    None
}

fn extract_auth_url(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix(ACP_AUTH_URL_PREFIX) {
        let url = rest.trim();
        if url.starts_with("https://accounts.google.com/") {
            return Some(url.to_owned());
        }
    }
    if let Some(idx) = trimmed.find("https://accounts.google.com/") {
        let url = trimmed[idx..].split_whitespace().next().unwrap_or_default();
        if !url.is_empty() {
            return Some(url.to_owned());
        }
    }
    None
}

fn is_auth_required_error(code: i64, message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    code == -32000
        || lower.contains("authentication required")
        || lower.contains("sign in")
        || lower.contains("unauthenticated")
        || lower.contains("not authenticated")
        || lower.contains("login required")
}

#[cfg(not(target_os = "android"))]
fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(not(target_os = "android"))]
fn find_t3_managed_binary() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)?;
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => ("win32-x64", "agy.exe"),
        ("windows", "aarch64") => ("win32-arm64", "agy.exe"),
        ("macos", "aarch64") => ("darwin-arm64", "antigravity"),
        ("macos", "x86_64") => ("darwin-x64", "antigravity"),
        ("linux", "x86_64") => ("linux-x64", "antigravity"),
        ("linux", "aarch64") => ("linux-arm64", "antigravity"),
        _ => return None,
    };
    let root = home
        .join(".t3")
        .join("tools")
        .join("antigravity-acp")
        .join(target.0);
    let active_path = root.join("active.json");
    if let Ok(text) = std::fs::read_to_string(&active_path)
        && let Ok(val) = serde_json::from_str::<Value>(&text)
        && let Some(release_id) = val["releaseId"].as_str()
        && !release_id.is_empty()
        && !release_id.contains(['/', '\\', '.'])
    {
        let exe = root.join("versions").join(release_id).join(target.1);
        if exe.is_file() {
            return Some(exe);
        }
    }
    None
}

#[cfg(not(target_os = "android"))]
pub fn resolve_binary() -> Option<PathBuf> {
    if std::env::var("MC_ANTIGRAVITY_DISABLED").as_deref() == Ok("1") {
        return None;
    }
    if let Ok(explicit) = std::env::var("MC_ANTIGRAVITY_BIN") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if path.is_file() {
                return Some(path);
            }
            warn!(path = %path.display(), "MC_ANTIGRAVITY_BIN não encontrado");
            return None;
        }
    }
    let path_names: &[&str] = if cfg!(windows) {
        &["agy.exe", "agy.cmd"]
    } else {
        &["agy", "antigravity"]
    };
    if let Some(found) = find_in_path(path_names) {
        return Some(found);
    }
    if let Some(found) = find_t3_managed_binary() {
        return Some(found);
    }
    if let Some(home) = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
    {
        let cli_bin = home
            .join(".gemini")
            .join("antigravity-cli")
            .join("bin")
            .join(if cfg!(windows) { "agy.exe" } else { "agy" });
        if cli_bin.is_file() {
            return Some(cli_bin);
        }
    }
    None
}

#[cfg(target_os = "android")]
pub fn resolve_binary() -> Option<PathBuf> {
    None
}

#[derive(Default)]
struct StderrState {
    lines: VecDeque<String>,
    last_auth_url: Option<String>,
}

impl StderrState {
    fn push(&mut self, line: String) {
        if let Some(url) = extract_auth_url(&line) {
            self.last_auth_url = Some(url);
        }
        if self.lines.len() >= 32 {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }
}

#[derive(Clone, Debug, Default)]
struct StatusSnapshot {
    running: bool,
    initialized: bool,
    authenticated: bool,
    version: Option<String>,
    system_prompt_append: bool,
    last_error: Option<String>,
    login_in_progress: bool,
    auth_url: Option<String>,
}

#[cfg(not(target_os = "android"))]
#[derive(Clone, Debug, Default)]
struct LiveSession {
    config_options: Vec<Value>,
    model: Option<String>,
    thought_level: Option<String>,
    last_used: u64,
}

#[cfg(not(target_os = "android"))]
struct AcpProcess {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    stdout: tokio::io::BufReader<tokio::process::ChildStdout>,
    stderr_state: Arc<StdMutex<StderrState>>,
    next_id: u64,
    initialized: bool,
    authenticated: bool,
    version: Option<String>,
    system_prompt_append: bool,
    supports_resume: bool,
    supports_load: bool,
    live_sessions: HashMap<String, LiveSession>,
    session_tick: u64,
}

#[cfg(not(target_os = "android"))]
impl AcpProcess {
    async fn spawn(binary: &Path, profile_dir: &Path, workspace_dir: &Path, allow_browser: bool) -> Result<Self> {
        tokio::fs::create_dir_all(profile_dir).await?;
        tokio::fs::create_dir_all(workspace_dir).await?;
        let _ = tokio::fs::create_dir_all(workspace_dir.join(".git")).await;

        let mut cmd = if binary
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("py"))
        {
            let mut c = tokio::process::Command::new("python");
            c.arg(binary);
            c
        } else if binary
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("mjs") || e.eq_ignore_ascii_case("js"))
        {
            let mut c = tokio::process::Command::new("node");
            c.arg(binary);
            c
        } else {
            tokio::process::Command::new(binary)
        };

        cmd.args([
            "acp",
            "--gemini-dir",
            &profile_dir.to_string_lossy(),
            "--app-data-dir",
            "antigravity-acp",
            "--include-default-customizations=false",
        ])
        .current_dir(workspace_dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

        // Strip conflicting Google/Gemini env vars so the isolated profile governs auth cleanly.
        for key in [
            "GEMINI_API_KEY",
            "GOOGLE_API_KEY",
            "GOOGLE_APPLICATION_CREDENTIALS",
            "GOOGLE_CLOUD_PROJECT",
            "GOOGLE_CLOUD_LOCATION",
            "GOOGLE_CLOUD_QUOTA_PROJECT",
            "GOOGLE_GENAI_USE_VERTEXAI",
            "GCLOUD_PROJECT",
            "CLOUDSDK_CORE_PROJECT",
            "AGY_ACP_CCPA_PROJECT",
            "AGY_ACP_ENABLE_OAUTH",
            "BROWSER",
            "SSH_CONNECTION",
        ] {
            cmd.env_remove(key);
        }
        cmd.env("GEMINI_HOME", profile_dir)
            .env("AGY_ACP_FORCE_FILE_STORAGE", "1")
            .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
        if !allow_browser {
            // Suppress accidental browser launches outside explicit login flows.
            cmd.env("BROWSER", "true");
        }

        #[cfg(windows)]
        {
            cmd.creation_flags(0x0800_0000);
        }

        let mut child = cmd.spawn().map_err(|e| {
            Error::new(
                502,
                format!("Não foi possível iniciar o Antigravity CLI (agy acp): {e}"),
            )
            .extra("code", "PROVIDER_UNAVAILABLE")
        })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Error::new(500, "stdin do Antigravity CLI indisponível."))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Error::new(500, "stdout do Antigravity CLI indisponível."))?;
        let stderr = child.stderr.take();
        let stderr_state = Arc::new(StdMutex::new(StderrState::default()));
        if let Some(stderr) = stderr {
            let sink = stderr_state.clone();
            tokio::spawn(async move {
                use tokio::io::{AsyncBufReadExt, BufReader};
                let mut reader = BufReader::new(stderr);
                let mut line = String::new();
                while let Ok(n) = reader.read_line(&mut line).await {
                    if n == 0 {
                        break;
                    }
                    let trimmed = line.trim().to_owned();
                    if !trimmed.is_empty() {
                        sink.lock().unwrap_or_else(|e| e.into_inner()).push(trimmed);
                    }
                    line.clear();
                }
            });
        }

        Ok(Self {
            child,
            stdin,
            stdout: tokio::io::BufReader::new(stdout),
            stderr_state,
            next_id: 1,
            initialized: false,
            authenticated: false,
            version: None,
            system_prompt_append: false,
            supports_resume: false,
            supports_load: false,
            live_sessions: HashMap::new(),
            session_tick: 0,
        })
    }

    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    async fn send_json(&mut self, value: &Value) -> Result<()> {
        use tokio::io::AsyncWriteExt;
        let mut line = serde_json::to_string(value)
            .map_err(|e| Error::new(500, format!("Falha JSON ACP: {e}")))?;
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await.map_err(|_| {
            Error::new(502, "Conexão com o Antigravity CLI foi encerrada.")
                .extra("code", "PROVIDER_UNAVAILABLE")
        })?;
        self.stdin.flush().await.map_err(|_| {
            Error::new(502, "Falha ao enviar mensagem ao Antigravity CLI.")
                .extra("code", "PROVIDER_UNAVAILABLE")
        })?;
        Ok(())
    }

    async fn read_json_line(&mut self, timeout: Duration) -> Result<Value> {
        use tokio::io::AsyncBufReadExt;
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let mut raw = Vec::new();
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(
                    Error::new(504, "Tempo limite esgotado aguardando o Antigravity CLI.")
                        .extra("code", "UPSTREAM_TIMEOUT"),
                );
            }
            let n = tokio::time::timeout(remaining, self.stdout.read_until(b'\n', &mut raw))
                .await
                .map_err(|_| {
                    Error::new(504, "Tempo limite esgotado aguardando o Antigravity CLI.")
                        .extra("code", "UPSTREAM_TIMEOUT")
                })?
                .map_err(|_| {
                    Error::new(502, "Falha de leitura do Antigravity CLI.")
                        .extra("code", "PROVIDER_UNAVAILABLE")
                })?;
            if n == 0 {
                return Err(
                    Error::new(502, "O processo Antigravity CLI encerrou inesperadamente.")
                        .extra("code", "PROVIDER_UNAVAILABLE"),
                );
            }
            if raw.len() > MAX_LINE_BYTES {
                return Err(Error::new(502, "Linha ACP excedeu o limite de tamanho."));
            }
            let text = String::from_utf8_lossy(&raw);
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(url) = extract_auth_url(trimmed) {
                self.stderr_state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .last_auth_url = Some(url);
                continue;
            }
            if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                return Ok(val);
            }
        }
    }

    async fn reject_incoming_request(&mut self, msg: &Value) -> Result<()> {
        let Some(id) = msg.get("id") else {
            return Ok(());
        };
        let method = msg["method"].as_str().unwrap_or_default();
        let reply = if method == "session/request_permission" {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "outcome": { "outcome": "cancelled" } }
            })
        } else if method.contains("elicitation") {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "action": "decline" }
            })
        } else {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": "Tools and file/terminal access are disabled in ModularChat."
                }
            })
        };
        self.send_json(&reply).await
    }

    async fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.send_json(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        }))
        .await?;

        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(Error::new(
                    504,
                    format!("Tempo limite esgotado em {method} no Antigravity CLI."),
                )
                .extra("code", "UPSTREAM_TIMEOUT"));
            }
            let msg = self.read_json_line(remaining).await?;
            if msg.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(err) = msg.get("error") {
                    let code = err["code"].as_i64().unwrap_or(-32000);
                    let detail = err["message"]
                        .as_str()
                        .unwrap_or("Erro retornado pelo Antigravity CLI.");
                    if is_auth_required_error(code, detail) {
                        self.authenticated = false;
                        return Err(Error::new(
                            401,
                            "Conta Google não autenticada no Antigravity CLI. Conecte sua conta Google no servidor do PC (start-server.bat).",
                        )
                        .extra("code", "ANTIGRAVITY_AUTH_REQUIRED"));
                    }
                    return Err(Error::new(
                        502,
                        format!("Antigravity CLI ({method}): {}", rules::clip(detail, 240)),
                    )
                    .extra("code", "PROVIDER_UNAVAILABLE"));
                }
                return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
            }
            // Agent-to-client request while waiting for RPC reply -> deny tool/permission cleanly.
            if msg.get("id").is_some() && msg.get("method").is_some() {
                let _ = self.reject_incoming_request(&msg).await;
            }
        }
    }

    async fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        self.send_json(&json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params
        }))
        .await
    }

    async fn initialize(&mut self) -> Result<()> {
        if self.initialized {
            return Ok(());
        }
        let result = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientCapabilities": {},
                    "clientInfo": {
                        "name": "modularchat",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
                INIT_TIMEOUT,
            )
            .await?;
        self.version = result["agentInfo"]["version"].as_str().map(str::to_owned);
        let caps = &result["agentCapabilities"];
        self.system_prompt_append =
            caps["_meta"]["antigravity"]["systemPrompt"]["append"] == Value::Bool(true);
        self.supports_resume = !caps["sessionCapabilities"]["resume"].is_null()
            || !caps["session_capabilities"]["resume"].is_null();
        self.supports_load = caps["loadSession"] == Value::Bool(true)
            || caps["load_session"] == Value::Bool(true)
            || !caps["sessionCapabilities"]["load"].is_null()
            || !caps["session_capabilities"]["load"].is_null();
        self.initialized = true;
        Ok(())
    }

    async fn close_session_best_effort(&mut self, session_id: &str) {
        self.live_sessions.remove(session_id);
        if self.is_alive() {
            let _ = self
                .request(
                    "session/close",
                    json!({ "sessionId": session_id }),
                    Duration::from_secs(3),
                )
                .await;
        }
    }

    async fn evict_lru_if_full(&mut self, max_live: usize) {
        while self.live_sessions.len() >= max_live {
            let oldest = self
                .live_sessions
                .iter()
                .min_by_key(|(_, s)| s.last_used)
                .map(|(id, _)| id.clone());
            let Some(sid) = oldest else { break };
            self.close_session_best_effort(&sid).await;
        }
    }

    /// Attempts to reattach a persisted session on a newly spawned ACP process using
    /// `session/resume` (preferred, no history replay) or `session/load`.
    async fn resume_persisted_session(
        &mut self,
        session_id: &str,
        workspace_dir: &Path,
    ) -> Result<Option<Vec<Value>>> {
        let params = json!({
            "sessionId": session_id,
            "cwd": workspace_dir.to_string_lossy(),
            "mcpServers": []
        });
        if self.supports_resume {
            match self.request("session/resume", params.clone(), RPC_TIMEOUT).await {
                Ok(res) => {
                    let opts = res["configOptions"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    return Ok(Some(opts));
                }
                Err(err) if err.extra["code"] == "ANTIGRAVITY_AUTH_REQUIRED" => return Err(err),
                Err(err) => {
                    warn!(
                        session_id,
                        error = %err.message,
                        "session/resume falhou no Antigravity CLI; tentando fallback"
                    );
                }
            }
        }
        if self.supports_load {
            match self.request("session/load", params, RPC_TIMEOUT).await {
                Ok(res) => {
                    let opts = res["configOptions"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    return Ok(Some(opts));
                }
                Err(err) if err.extra["code"] == "ANTIGRAVITY_AUTH_REQUIRED" => return Err(err),
                Err(err) => {
                    warn!(
                        session_id,
                        error = %err.message,
                        "session/load falhou no Antigravity CLI; iniciando nova sessão"
                    );
                }
            }
        }
        Ok(None)
    }

    async fn kill(&mut self) {
        self.live_sessions.clear();
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
    }
}

struct Inner {
    enabled: bool,
    binary_path: Option<PathBuf>,
    profile_dir: PathBuf,
    workspace_dir: PathBuf,
    #[cfg(not(target_os = "android"))]
    process: Mutex<Option<AcpProcess>>,
    #[cfg(not(target_os = "android"))]
    sessions: StdMutex<HashMap<String, PersistedSession>>,
    login_lock: Mutex<()>,
    status: StdMutex<StatusSnapshot>,
}

pub fn resolve_workspace_dir(_config: &Config) -> PathBuf {
    if let Some(explicit) = std::env::var_os("MC_ANTIGRAVITY_WORKSPACE_DIR")
        .filter(|v| !v.is_empty())
    {
        return PathBuf::from(explicit);
    }
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("ModularChat")
        .join("antigravity-workspace")
}

#[cfg(not(target_os = "android"))]
struct AcpProcessGuard<'a> {
    slot: tokio::sync::MutexGuard<'a, Option<AcpProcess>>,
    in_flight_rpc: bool,
}

#[cfg(not(target_os = "android"))]
impl Drop for AcpProcessGuard<'_> {
    fn drop(&mut self) {
        if self.in_flight_rpc {
            if let Some(mut proc) = self.slot.take() {
                let _ = proc.child.start_kill();
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
async fn wait_cancelled(cancelled: &mut watch::Receiver<bool>) {
    if *cancelled.borrow() {
        return;
    }
    while cancelled.changed().await.is_ok() {
        if *cancelled.borrow() {
            return;
        }
    }
    std::future::pending::<()>().await;
}

#[derive(Clone)]
pub struct AntigravityClient(Arc<Inner>);

impl AntigravityClient {
    pub fn disabled(data_dir: &Path) -> Self {
        Self(Arc::new(Inner {
            enabled: false,
            binary_path: None,
            profile_dir: data_dir.join("antigravity-profile"),
            workspace_dir: data_dir.join("antigravity-workspace"),
            #[cfg(not(target_os = "android"))]
            process: Mutex::new(None),
            #[cfg(not(target_os = "android"))]
            sessions: StdMutex::new(HashMap::new()),
            login_lock: Mutex::new(()),
            status: StdMutex::new(StatusSnapshot::default()),
        }))
    }

    pub fn new(config: &Config) -> Self {
        if config.is_android() {
            return Self::disabled(&config.data_dir);
        }
        if std::env::var("MC_RUST_UPSTREAM_ENABLED").as_deref() == Ok("0") {
            return Self::disabled(&config.data_dir);
        }
        let binary_path = resolve_binary();
        let profile_dir = std::env::var_os("MC_ANTIGRAVITY_PROFILE_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| config.data_dir.join("antigravity-profile"));
        let workspace_dir = resolve_workspace_dir(config);
        let enabled = binary_path.is_some();
        let has_token = Self::has_saved_token_at(&profile_dir);
        #[cfg(not(target_os = "android"))]
        let persisted_sessions = load_persisted_sessions(&profile_dir);
        Self(Arc::new(Inner {
            enabled,
            binary_path,
            profile_dir,
            workspace_dir,
            #[cfg(not(target_os = "android"))]
            process: Mutex::new(None),
            #[cfg(not(target_os = "android"))]
            sessions: StdMutex::new(persisted_sessions),
            login_lock: Mutex::new(()),
            status: StdMutex::new(StatusSnapshot {
                authenticated: has_token,
                ..StatusSnapshot::default()
            }),
        }))
    }

    fn disconnected_marker_at(profile_dir: &Path) -> PathBuf {
        profile_dir.join("disconnected")
    }

    fn is_locally_disconnected(profile_dir: &Path) -> bool {
        Self::disconnected_marker_at(profile_dir).is_file()
    }

    fn has_unified_session_marker() -> bool {
        if std::env::var("MC_ANTIGRAVITY_BIN").is_ok()
            || std::env::var("MC_ANTIGRAVITY_IGNORE_UNIFIED_SESSION").as_deref() == Ok("1")
        {
            return false;
        }
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .is_some_and(|home| {
                home.join(".gemini")
                    .join("antigravity-unified-session")
                    .is_file()
            })
    }

    /// Existence-only check for Antigravity's own saved credential file or unified PC session
    /// (never reads file contents). Respects ModularChat's local `disconnected` marker.
    fn has_saved_token_at(profile_dir: &Path) -> bool {
        if Self::is_locally_disconnected(profile_dir) {
            return false;
        }
        if std::env::var("MC_ANTIGRAVITY_ASSUME_AUTH").as_deref() == Ok("1") {
            return true;
        }
        if profile_dir
            .join("antigravity-acp")
            .join("acp_token.json")
            .is_file()
        {
            return true;
        }
        Self::has_unified_session_marker()
    }

    pub fn is_available(&self) -> bool {
        self.0.enabled && self.0.binary_path.is_some()
    }

    pub fn profile_dir(&self) -> &Path {
        &self.0.profile_dir
    }

    pub fn workspace_dir(&self) -> &Path {
        &self.0.workspace_dir
    }

    pub fn record_accepted_repair(&self, conv_id: &str, repaired_text: &str) {
        #[cfg(not(target_os = "android"))]
        {
            let cid = conv_id.trim();
            let trimmed = repaired_text.trim();
            if cid.is_empty() || trimmed.is_empty() {
                return;
            }
            let hash = sha256_hex(trimmed);
            let mut map = self.0.sessions.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = map.get_mut(cid) {
                if !entry.last_assistant_hashes.iter().any(|h| h == &hash) {
                    entry.last_assistant_hashes.push(hash);
                }
                entry.updated_at = chrono::Utc::now().timestamp_millis();
                save_persisted_sessions(&self.0.profile_dir, &mut map);
            }
        }
        #[cfg(target_os = "android")]
        {
            let _ = (conv_id, repaired_text);
        }
    }

    pub fn binary_path(&self) -> Option<&Path> {
        self.0.binary_path.as_deref()
    }

    /// Starts the persistent `agy acp` process on server boot (like T3 Code does),
    /// running the `initialize` handshake without blocking HTTP startup or opening a browser.
    pub fn warmup(&self) {
        #[cfg(not(target_os = "android"))]
        {
            if !self.is_available() {
                return;
            }
            let client = self.clone();
            tokio::spawn(async move {
                match client.ensure_initialized().await {
                    Ok((version, authenticated)) => {
                        info!(
                            version = version.as_deref().unwrap_or("unknown"),
                            authenticated,
                            "Antigravity CLI (agy acp) pronto"
                        );
                    }
                    Err(err) => {
                        warn!(error = %err.message, "Antigravity CLI não iniciou no warm-up");
                    }
                }
            });
        }
    }

    #[cfg(not(target_os = "android"))]
    async fn ensure_initialized(&self) -> Result<(Option<String>, bool)> {
        let Some(binary) = &self.0.binary_path else {
            return Err(Error::new(
                503,
                "Antigravity CLI (agy) não encontrado neste PC.",
            )
            .extra("code", "PROVIDER_UNAVAILABLE"));
        };
        let mut guard = self.0.process.lock().await;
        let needs_spawn = match guard.as_mut() {
            Some(proc) => !proc.is_alive(),
            None => true,
        };
        if needs_spawn {
            if let Some(mut old) = guard.take() {
                old.kill().await;
            }
            let mut proc =
                AcpProcess::spawn(binary, &self.0.profile_dir, &self.0.workspace_dir, false)
                    .await?;
            if let Err(err) = proc.initialize().await {
                proc.kill().await;
                self.0.status.lock().unwrap_or_else(|e| e.into_inner()).last_error =
                    Some(err.message.clone());
                return Err(err);
            }
            // Silently authenticate if the profile already holds a saved credential, unified session, or test fixture.
            if Self::has_saved_token_at(&self.0.profile_dir) {
                if proc
                    .request(
                        "authenticate",
                        json!({ "methodId": "oauth-personal" }),
                        SILENT_AUTH_TIMEOUT,
                    )
                    .await
                    .is_ok()
                {
                    proc.authenticated = true;
                }
            }
            let version = proc.version.clone();
            let authed = proc.authenticated;
            let append = proc.system_prompt_append;
            *guard = Some(proc);
            let mut st = self.0.status.lock().unwrap_or_else(|e| e.into_inner());
            st.running = true;
            st.initialized = true;
            st.authenticated = authed;
            st.version = version.clone();
            st.system_prompt_append = append;
            st.last_error = None;
            return Ok((version, st.authenticated));
        }

        let proc = guard.as_mut().unwrap();
        if !proc.authenticated && Self::has_saved_token_at(&self.0.profile_dir) {
            if proc
                .request(
                    "authenticate",
                    json!({ "methodId": "oauth-personal" }),
                    SILENT_AUTH_TIMEOUT,
                )
                .await
                .is_ok()
            {
                proc.authenticated = true;
                self.0.status.lock().unwrap_or_else(|e| e.into_inner()).authenticated = true;
            }
        }
        Ok((proc.version.clone(), proc.authenticated))
    }

    pub async fn status(&self) -> Value {
        let disconnected = Self::is_locally_disconnected(&self.0.profile_dir);
        let has_token = Self::has_saved_token_at(&self.0.profile_dir);
        let snap = {
            let mut st = self.0.status.lock().unwrap_or_else(|e| e.into_inner());
            if disconnected {
                st.authenticated = false;
            } else if has_token && !st.initialized {
                st.authenticated = true;
            }
            st.clone()
        };
        json!({
            "available": self.is_available(),
            "running": snap.running,
            "initialized": snap.initialized,
            "authenticated": snap.authenticated,
            "loginInProgress": snap.login_in_progress,
            "version": snap.version,
            "model": DEFAULT_ANTIGRAVITY_MODEL,
            "route": DEFAULT_ANTIGRAVITY_ROUTE,
            "profileDir": self.0.profile_dir.to_string_lossy(),
            "binaryFound": self.0.binary_path.is_some(),
            "authUrl": snap.auth_url,
            "error": snap.last_error,
        })
    }

    /// Triggers official Google OAuth sign-in via the unmodified `agy acp` process
    /// (opening the system browser on the PC) and persists credentials inside ModularChat's
    /// isolated `--gemini-dir` profile.
    pub async fn start_login(&self) -> Result<Value> {
        #[cfg(target_os = "android")]
        {
            return Err(Error::new(
                409,
                "Login do Antigravity CLI disponível apenas no servidor do PC.",
            ));
        }

        #[cfg(not(target_os = "android"))]
        {
            let Some(binary) = self.0.binary_path.clone() else {
                return Err(Error::new(
                    503,
                    "Antigravity CLI (agy.exe) não encontrado neste PC.",
                ));
            };

            let _login_guard = self.0.login_lock.lock().await;
            {
                let mut st = self.0.status.lock().unwrap_or_else(|e| e.into_inner());
                if st.login_in_progress {
                    return Ok(json!({
                        "ok": true,
                        "started": false,
                        "loginInProgress": true,
                        "authUrl": st.auth_url,
                        "message": "Login do Antigravity já está em andamento no navegador do PC."
                    }));
                }
                st.login_in_progress = true;
                st.last_error = None;
                st.auth_url = None;
            }

            // Re-enabling login clears any prior local disconnect marker from option [4].
            let _ = std::fs::remove_file(Self::disconnected_marker_at(&self.0.profile_dir));

            // Close idle process before login so the profile directory has a single writer.
            if let Some(mut existing) = self.0.process.lock().await.take() {
                existing.kill().await;
            }

            let client = self.clone();
            tokio::spawn(async move {
                let outcome: Result<()> = async {
                    let mut proc = AcpProcess::spawn(
                        &binary,
                        &client.0.profile_dir,
                        &client.0.workspace_dir,
                        true,
                    )
                    .await?;
                    proc.initialize().await?;
                    let stderr_watch = proc.stderr_state.clone();
                    let status_client = client.clone();
                    let url_poller = tokio::spawn(async move {
                        for _ in 0..100 {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                            let url = stderr_watch
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .last_auth_url
                                .clone();
                            if let Some(url) = url {
                                status_client
                                    .0
                                    .status
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .auth_url = Some(url);
                                break;
                            }
                        }
                    });
                    let res = proc
                        .request(
                            "authenticate",
                            json!({ "methodId": "oauth-personal" }),
                            LOGIN_TIMEOUT,
                        )
                        .await;
                    url_poller.abort();
                    match res {
                        Ok(_) => {
                            proc.authenticated = true;
                            let version = proc.version.clone();
                            let append = proc.system_prompt_append;
                            *client.0.process.lock().await = Some(proc);
                            let mut st =
                                client.0.status.lock().unwrap_or_else(|e| e.into_inner());
                            st.running = true;
                            st.initialized = true;
                            st.authenticated = true;
                            st.version = version;
                            st.system_prompt_append = append;
                            st.auth_url = None;
                            st.last_error = None;
                            Ok(())
                        }
                        Err(e) => {
                            proc.kill().await;
                            Err(e)
                        }
                    }
                }
                .await;

                let mut st = client.0.status.lock().unwrap_or_else(|e| e.into_inner());
                st.login_in_progress = false;
                if let Err(err) = outcome {
                    st.last_error = Some(err.message);
                }
            });

            // Wait briefly for the OAuth URL (if printed) or instant auth completion.
            for _ in 0..20 {
                tokio::time::sleep(Duration::from_millis(150)).await;
                let snap = self.0.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if snap.authenticated && !snap.login_in_progress {
                    return Ok(json!({
                        "ok": true,
                        "authenticated": true,
                        "loginInProgress": false,
                        "message": "Conta Google conectada ao Antigravity CLI."
                    }));
                }
                if snap.auth_url.is_some() {
                    return Ok(json!({
                        "ok": true,
                        "authenticated": false,
                        "loginInProgress": true,
                        "authUrl": snap.auth_url,
                        "message": "Conclua o login Google aberto no navegador do PC."
                    }));
                }
                if !snap.login_in_progress && snap.last_error.is_some() {
                    return Err(Error::new(
                        502,
                        snap.last_error
                            .unwrap_or_else(|| "Falha ao iniciar login no Antigravity CLI.".into()),
                    ));
                }
            }

            let snap = self.0.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
            Ok(json!({
                "ok": true,
                "authenticated": snap.authenticated,
                "loginInProgress": snap.login_in_progress,
                "authUrl": snap.auth_url,
                "message": "Login iniciado no navegador do PC. Conclua a autorização e clique em Atualizar status."
            }))
        }
    }

    pub async fn stream_turn<F, Fut>(
        &self,
        model: &str,
        messages: &[Value],
        thinking_enabled: bool,
        effort: Option<&str>,
        session_ctx: TurnSessionContext,
        mut cancelled: watch::Receiver<bool>,
        mut on_delta: F,
    ) -> Result<AntigravityTurnResult>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = bool>,
    {
        #[cfg(target_os = "android")]
        {
            let _ = (
                model,
                messages,
                thinking_enabled,
                effort,
                session_ctx,
                cancelled,
                &mut on_delta,
            );
            return Err(Error::new(
                409,
                "Modelos via Antigravity CLI exigem conexão com o servidor do PC.",
            )
            .extra("code", "REMOTE_MODEL_UNAVAILABLE"));
        }

        #[cfg(not(target_os = "android"))]
        {
            let Some(binary) = self.0.binary_path.clone() else {
                return Err(Error::new(
                    503,
                    "Antigravity CLI (agy.exe) não encontrado neste PC.",
                )
                .extra("code", "PROVIDER_UNAVAILABLE"));
            };

            let parts = extract_turn_parts(messages);
            if parts.seed_prompt.is_empty() {
                return Err(Error::new(400, "Mensagem vazia para o Antigravity CLI."));
            }

            let conv_id = session_ctx
                .conv_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let clear_saved_session = |cid_opt: &Option<String>| {
                if let Some(cid) = cid_opt {
                    let mut map = self.0.sessions.lock().unwrap_or_else(|e| e.into_inner());
                    if map.remove(cid).is_some() {
                        save_persisted_sessions(&self.0.profile_dir, &mut map);
                    }
                }
            };
            let cancelled_result = || AntigravityTurnResult {
                text: String::new(),
                reasoning_chars: 0,
                finish_reason: Some("cancelled".to_owned()),
                usage: Value::Null,
                capped: false,
                cancelled: true,
                reused_session: false,
            };
            if *cancelled.borrow() {
                clear_saved_session(&conv_id);
                return Ok(cancelled_result());
            }

            let raw_guard = tokio::select! {
                biased;
                _ = wait_cancelled(&mut cancelled) => {
                    clear_saved_session(&conv_id);
                    return Ok(cancelled_result());
                }
                g = self.0.process.lock() => g,
            };
            let mut guard = AcpProcessGuard {
                slot: raw_guard,
                in_flight_rpc: false,
            };
            if *cancelled.borrow() {
                clear_saved_session(&conv_id);
                return Ok(cancelled_result());
            }

            let needs_spawn = match guard.slot.as_mut() {
                Some(proc) => !proc.is_alive(),
                None => true,
            };
            if needs_spawn {
                if let Some(mut old) = guard.slot.take() {
                    old.kill().await;
                }
                let mut proc =
                    AcpProcess::spawn(&binary, &self.0.profile_dir, &self.0.workspace_dir, false)
                        .await?;
                let init_res = tokio::select! {
                    biased;
                    _ = wait_cancelled(&mut cancelled) => {
                        proc.kill().await;
                        clear_saved_session(&conv_id);
                        return Ok(cancelled_result());
                    }
                    res = proc.initialize() => res,
                };
                if let Err(err) = init_res {
                    proc.kill().await;
                    return Err(err);
                }
                *guard.slot = Some(proc);
            }
            if !guard.slot.as_ref().unwrap().initialized {
                guard.in_flight_rpc = true;
                let init_res = {
                    let proc = guard.slot.as_mut().unwrap();
                    tokio::select! {
                        biased;
                        _ = wait_cancelled(&mut cancelled) => None,
                        res = proc.initialize() => Some(res),
                    }
                };
                match init_res {
                    None => {
                        if let Some(mut proc) = guard.slot.take() {
                            proc.kill().await;
                        }
                        guard.in_flight_rpc = false;
                        clear_saved_session(&conv_id);
                        return Ok(cancelled_result());
                    }
                    Some(Err(err)) => {
                        if let Some(mut proc) = guard.slot.take() {
                            proc.kill().await;
                        }
                        guard.in_flight_rpc = false;
                        return Err(err);
                    }
                    Some(Ok(())) => {
                        guard.in_flight_rpc = false;
                    }
                }
            }

            // Ensure authenticated before creating or resuming a session.
            if Self::is_locally_disconnected(&self.0.profile_dir) {
                guard.slot.as_mut().unwrap().authenticated = false;
                self.0.status.lock().unwrap_or_else(|e| e.into_inner()).authenticated = false;
                return Err(Error::new(
                    401,
                    "Conta Google desconectada no ModularChat. Use a opção [3] no start-server.bat no servidor do PC.",
                )
                .extra("code", "ANTIGRAVITY_AUTH_REQUIRED"));
            }
            if !guard.slot.as_ref().unwrap().authenticated {
                if !Self::has_saved_token_at(&self.0.profile_dir) {
                    return Err(Error::new(
                        401,
                        "Conta Google não conectada ao Antigravity CLI. Conecte sua conta Google no servidor do PC (start-server.bat).",
                    )
                    .extra("code", "ANTIGRAVITY_AUTH_REQUIRED"));
                }
                guard.in_flight_rpc = true;
                let auth_res = {
                    let proc = guard.slot.as_mut().unwrap();
                    tokio::select! {
                        biased;
                        _ = wait_cancelled(&mut cancelled) => None,
                        res = proc.request(
                            "authenticate",
                            json!({ "methodId": "oauth-personal" }),
                            SILENT_AUTH_TIMEOUT,
                        ) => Some(res),
                    }
                };
                match auth_res {
                    None => {
                        if let Some(mut proc) = guard.slot.take() {
                            proc.kill().await;
                        }
                        guard.in_flight_rpc = false;
                        clear_saved_session(&conv_id);
                        return Ok(cancelled_result());
                    }
                    Some(Err(err)) => {
                        if let Some(mut proc) = guard.slot.take() {
                            proc.kill().await;
                        }
                        guard.in_flight_rpc = false;
                        self.0.status.lock().unwrap_or_else(|e| e.into_inner()).authenticated = false;
                        if err.status == 504 {
                            return Err(Error::new(
                                401,
                                "Conta Google não autenticada no Antigravity CLI. Use a opção [3] no start-server.bat no servidor do PC.",
                            )
                            .extra("code", "ANTIGRAVITY_AUTH_REQUIRED"));
                        }
                        return Err(err);
                    }
                    Some(Ok(_)) => {
                        guard.in_flight_rpc = false;
                        guard.slot.as_mut().unwrap().authenticated = true;
                        self.0.status.lock().unwrap_or_else(|e| e.into_inner()).authenticated = true;
                    }
                }
            }

            // Decide whether to reuse/resume a persistent ACP session for this conversation.
            let mode = session_ctx.mode.as_deref();
            let saved_entry = conv_id.as_deref().and_then(|cid| {
                self.0
                    .sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(cid)
                    .cloned()
            });

            let mut reused_session = false;
            let mut session_id = String::new();
            let mut config_options: Vec<Value> = Vec::new();
            let mut current_model: Option<String> = None;
            let mut current_thought: Option<String> = None;

            if let Some(ref saved) = saved_entry {
                if can_reuse_session(saved, &parts, mode) {
                    if let Some(live) = guard
                        .slot
                        .as_ref()
                        .unwrap()
                        .live_sessions
                        .get(&saved.session_id)
                        .cloned()
                    {
                        reused_session = true;
                        session_id = saved.session_id.clone();
                        config_options = live.config_options;
                        current_model = live.model;
                        current_thought = live.thought_level;
                    } else {
                        guard.in_flight_rpc = true;
                        let resume_res = {
                            let proc = guard.slot.as_mut().unwrap();
                            proc.evict_lru_if_full(MAX_LIVE_SESSIONS).await;
                            tokio::select! {
                                biased;
                                _ = wait_cancelled(&mut cancelled) => None,
                                res = proc.resume_persisted_session(&saved.session_id, &self.0.workspace_dir) => Some(res),
                            }
                        };
                        match resume_res {
                            None => {
                                if let Some(mut proc) = guard.slot.take() {
                                    proc.kill().await;
                                }
                                guard.in_flight_rpc = false;
                                clear_saved_session(&conv_id);
                                return Ok(cancelled_result());
                            }
                            Some(Ok(Some(opts))) => {
                                guard.in_flight_rpc = false;
                                reused_session = true;
                                session_id = saved.session_id.clone();
                                config_options = opts;
                                current_model = saved.model.clone();
                                current_thought = saved.thought_level.clone();
                            }
                            Some(Ok(None)) => {
                                guard.in_flight_rpc = false;
                            }
                            Some(Err(err)) => {
                                guard.in_flight_rpc = false;
                                if err.extra["code"] != "ANTIGRAVITY_AUTH_REQUIRED" {
                                    if let Some(mut proc) = guard.slot.take() {
                                        proc.kill().await;
                                    }
                                }
                                return Err(err);
                            }
                        }
                    }
                } else if guard
                    .slot
                    .as_ref()
                    .unwrap()
                    .live_sessions
                    .contains_key(&saved.session_id)
                {
                    // Conversation branched, edited, regenerated, cleared, or system prompt changed:
                    // close the stale live session before seeding a clean one.
                    guard.in_flight_rpc = true;
                    guard
                        .slot
                        .as_mut()
                        .unwrap()
                        .close_session_best_effort(&saved.session_id)
                        .await;
                    guard.in_flight_rpc = false;
                }
            }

            let (prompt_text, next_context_state) = if reused_session {
                prepare_acp_prompt_and_state(&parts, saved_entry.as_ref(), mode)
            } else {
                let (seed_text, seed_state) = prepare_acp_prompt_and_state(&parts, None, mode);
                let mut new_params = json!({
                    "cwd": self.0.workspace_dir.to_string_lossy(),
                    "mcpServers": []
                });
                let text = if guard.slot.as_ref().unwrap().system_prompt_append {
                    if let Some(sys) = &parts.system_prompt {
                        new_params["_meta"] = json!({
                            "antigravity": {
                                "systemPrompt": {
                                    "append": sys
                                }
                            }
                        });
                    }
                    seed_text
                } else if let Some(sys) = &parts.system_prompt {
                    format!("[Instruções do sistema]\n{sys}\n\n{seed_text}")
                } else {
                    seed_text
                };

                guard.in_flight_rpc = true;
                let session_res = {
                    let proc = guard.slot.as_mut().unwrap();
                    if conv_id.is_some() {
                        proc.evict_lru_if_full(MAX_LIVE_SESSIONS).await;
                    }
                    tokio::select! {
                        biased;
                        _ = wait_cancelled(&mut cancelled) => None,
                        res = proc.request("session/new", new_params, RPC_TIMEOUT) => Some(res),
                    }
                };
                let session_res = match session_res {
                    None => {
                        if let Some(mut proc) = guard.slot.take() {
                            proc.kill().await;
                        }
                        guard.in_flight_rpc = false;
                        clear_saved_session(&conv_id);
                        return Ok(cancelled_result());
                    }
                    Some(Ok(res)) => {
                        guard.in_flight_rpc = false;
                        res
                    }
                    Some(Err(err)) => {
                        guard.in_flight_rpc = false;
                        if err.extra["code"] != "ANTIGRAVITY_AUTH_REQUIRED" {
                            if let Some(mut proc) = guard.slot.take() {
                                proc.kill().await;
                            }
                        }
                        return Err(err);
                    }
                };
                session_id = session_res["sessionId"]
                    .as_str()
                    .ok_or_else(|| Error::new(502, "Antigravity CLI não retornou sessionId."))?
                    .to_owned();
                config_options = session_res["configOptions"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                (text, seed_state)
            };

            // Select model (gemini-helium / gemini-4-neon) when creating/resuming or when model changed.
            let target_model = strip_model_prefix(model);
            let mut model_updated = false;
            if let Some((config_id, model_value)) =
                select_antigravity_model(&config_options, &target_model)
            {
                let needs_model_update = !reused_session
                    || current_model
                        .as_deref()
                        .is_none_or(|m| !m.eq_ignore_ascii_case(&model_value));
                if needs_model_update {
                    guard.in_flight_rpc = true;
                    let res = {
                        let proc = guard.slot.as_mut().unwrap();
                        tokio::select! {
                            biased;
                            _ = wait_cancelled(&mut cancelled) => None,
                            r = proc.request(
                                "session/set_config_option",
                                json!({
                                    "sessionId": session_id,
                                    "configId": config_id,
                                    "value": model_value,
                                }),
                                RPC_TIMEOUT,
                            ) => Some(r),
                        }
                    };
                    match res {
                        None => {
                            if let Some(mut proc) = guard.slot.take() {
                                proc.kill().await;
                            }
                            guard.in_flight_rpc = false;
                            clear_saved_session(&conv_id);
                            return Ok(cancelled_result());
                        }
                        Some(Ok(val)) => {
                            guard.in_flight_rpc = false;
                            if let Some(updated) = val["configOptions"].as_array() {
                                config_options = updated.clone();
                            }
                            current_model = Some(model_value);
                            model_updated = true;
                        }
                        Some(Err(err)) => {
                            guard.in_flight_rpc = false;
                            if let Some(proc) = guard.slot.as_mut() {
                                proc.close_session_best_effort(&session_id).await;
                            }
                            clear_saved_session(&conv_id);
                            return Err(err);
                        }
                    }
                }
            }

            // Select thought level (high / medium / low / off-minimal) when creating, switching models, or when toggled/changed.
            if let Some((config_id, thought_value)) =
                select_thought_level(&config_options, thinking_enabled, effort)
            {
                let needs_thought_update = !reused_session
                    || model_updated
                    || current_thought
                        .as_deref()
                        .is_none_or(|t| !t.eq_ignore_ascii_case(&thought_value));
                if needs_thought_update {
                    guard.in_flight_rpc = true;
                    let res = {
                        let proc = guard.slot.as_mut().unwrap();
                        tokio::select! {
                            biased;
                            _ = wait_cancelled(&mut cancelled) => None,
                            r = proc.request(
                                "session/set_config_option",
                                json!({
                                    "sessionId": session_id,
                                    "configId": config_id,
                                    "value": thought_value,
                                }),
                                RPC_TIMEOUT,
                            ) => Some(r),
                        }
                    };
                    match res {
                        None => {
                            if let Some(mut proc) = guard.slot.take() {
                                proc.kill().await;
                            }
                            guard.in_flight_rpc = false;
                            clear_saved_session(&conv_id);
                            return Ok(cancelled_result());
                        }
                        Some(Ok(val)) => {
                            guard.in_flight_rpc = false;
                            if let Some(updated) = val["configOptions"].as_array() {
                                config_options = updated.clone();
                            }
                            current_thought = Some(thought_value);
                        }
                        Some(Err(err)) => {
                            guard.in_flight_rpc = false;
                            warn!(
                                error = %err.message,
                                config_id = %config_id,
                                thought_value = %thought_value,
                                "Antigravity CLI recusou thought_level; prosseguindo com padrão da sessão"
                            );
                        }
                    }
                }
            }

            if *cancelled.borrow() {
                if let Some(proc) = guard.slot.as_mut() {
                    proc.close_session_best_effort(&session_id).await;
                }
                clear_saved_session(&conv_id);
                return Ok(cancelled_result());
            }

            // Send prompt and stream session/update notifications.
            guard.in_flight_rpc = true;
            let prompt_req_id = {
                let proc = guard.slot.as_mut().unwrap();
                let id = proc.next_id;
                proc.next_id += 1;
                proc.send_json(&json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "method": "session/prompt",
                    "params": {
                        "sessionId": session_id,
                        "prompt": [{ "type": "text", "text": prompt_text }]
                    }
                }))
                .await?;
                id
            };

            let total_deadline = tokio::time::Instant::now() + PROMPT_TOTAL_TIMEOUT;
            let mut full_text = String::new();
            let mut reasoning_chars = 0usize;
            let mut finish_reason: Option<String> = None;
            let mut usage = Value::Null;
            let mut capped = false;
            let mut was_cancelled = false;
            let mut sent_cancel = false;
            let mut pipe_desynced = false;

            let loop_res: Result<()> = loop {
                if *cancelled.borrow() && !sent_cancel {
                    sent_cancel = true;
                    was_cancelled = true;
                    if let Some(proc) = guard.slot.as_mut() {
                        let _ = proc
                            .notify("session/cancel", json!({ "sessionId": session_id }))
                            .await;
                    }
                }
                let remaining_total =
                    total_deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining_total.is_zero() {
                    pipe_desynced = true;
                    break Err(Error::new(
                        504,
                        "Tempo limite total excedido no Antigravity CLI.",
                    )
                    .extra("code", "UPSTREAM_TIMEOUT"));
                }
                let step_timeout = if sent_cancel {
                    Duration::from_millis(600)
                } else {
                    remaining_total.min(PROMPT_IDLE_TIMEOUT)
                };

                let next_msg = if sent_cancel {
                    guard.slot.as_mut().unwrap().read_json_line(step_timeout).await
                } else {
                    let proc = guard.slot.as_mut().unwrap();
                    tokio::select! {
                        biased;
                        _ = wait_cancelled(&mut cancelled) => {
                            sent_cancel = true;
                            was_cancelled = true;
                            let _ = proc.notify("session/cancel", json!({ "sessionId": session_id })).await;
                            continue;
                        }
                        msg = proc.read_json_line(step_timeout) => msg,
                    }
                };

                let msg = match next_msg {
                    Ok(m) => m,
                    Err(_err) if sent_cancel => {
                        // Process did not settle cancel quickly; drop and recycle cleanly.
                        if let Some(mut proc) = guard.slot.take() {
                            proc.kill().await;
                        }
                        break Ok(());
                    }
                    Err(err) => {
                        pipe_desynced = true;
                        break Err(err);
                    }
                };

                // Final response to session/prompt.
                if msg.get("id").and_then(Value::as_u64) == Some(prompt_req_id) {
                    if let Some(err) = msg.get("error") {
                        let code = err["code"].as_i64().unwrap_or(-32000);
                        let detail = err["message"]
                            .as_str()
                            .unwrap_or("Erro durante geração no Antigravity CLI.");
                        if is_auth_required_error(code, detail) {
                            if let Some(proc) = guard.slot.as_mut() {
                                proc.authenticated = false;
                            }
                            self.0
                                .status
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .authenticated = false;
                            break Err(Error::new(
                                401,
                                "Sessão do Antigravity CLI expirou. Reconecte sua conta Google no servidor do PC (start-server.bat).",
                            )
                            .extra("code", "ANTIGRAVITY_AUTH_REQUIRED"));
                        }
                        break Err(Error::new(
                            502,
                            format!("Antigravity CLI: {}", rules::clip(detail, 240)),
                        )
                        .extra("code", "PROVIDER_UNAVAILABLE"));
                    }
                    let result = msg.get("result").cloned().unwrap_or(Value::Null);
                    let stop = result["stopReason"]
                        .as_str()
                        .unwrap_or("end_turn");
                    finish_reason = Some(match stop {
                        "max_tokens" => "length".to_owned(),
                        "cancelled" => {
                            was_cancelled = true;
                            "cancelled".to_owned()
                        }
                        _ => "stop".to_owned(),
                    });
                    if !result["usage"].is_null() {
                        usage = result["usage"].clone();
                    }
                    break Ok(());
                }

                // Incoming agent-to-client request (permission, fs, terminal) -> reject immediately.
                if msg.get("id").is_some() && msg.get("method").is_some() {
                    if let Some(proc) = guard.slot.as_mut() {
                        let _ = proc.reject_incoming_request(&msg).await;
                    }
                    continue;
                }

                // Incoming ACP session/update notification.
                if msg["method"].as_str() == Some("session/update") {
                    let params = &msg["params"];
                    if params["sessionId"].as_str() != Some(session_id.as_str()) {
                        continue;
                    }
                    let update = &params["update"];
                    match update["sessionUpdate"].as_str().unwrap_or_default() {
                        "agent_message_chunk" => {
                            if update["content"]["type"].as_str() == Some("text")
                                && let Some(text) = update["content"]["text"].as_str()
                                && !text.is_empty()
                                && !capped
                                && !was_cancelled
                            {
                                full_text.push_str(text);
                                if on_delta(text.to_owned()).await {
                                    capped = true;
                                    sent_cancel = true;
                                    if let Some(proc) = guard.slot.as_mut() {
                                        let _ = proc
                                            .notify(
                                                "session/cancel",
                                                json!({ "sessionId": session_id }),
                                            )
                                            .await;
                                    }
                                }
                            }
                        }
                        "agent_thought_chunk" => {
                            if let Some(text) = update["content"]["text"].as_str() {
                                reasoning_chars =
                                    reasoning_chars.saturating_add(rules::utf16_len(text));
                            }
                        }
                        "usage_update" => {
                            if let Some(u) = update.get("usage").filter(|v| !v.is_null()) {
                                usage = u.clone();
                            } else {
                                let input = update["inputTokens"]
                                    .as_u64()
                                    .or_else(|| update["used"].as_u64());
                                let output = update["outputTokens"].as_u64();
                                if input.is_some() || output.is_some() {
                                    usage = json!({
                                        "prompt_tokens": input,
                                        "completion_tokens": output,
                                    });
                                }
                            }
                        }
                        _ => {}
                    }
                }
            };

            if pipe_desynced {
                if let Some(mut proc) = guard.slot.take() {
                    proc.kill().await;
                }
            }
            guard.in_flight_rpc = false;

            // Keep persistent conversation sessions open; close one-shot or failed/cancelled sessions.
            let keep_persistent = conv_id.is_some()
                && loop_res.is_ok()
                && !was_cancelled
                && !capped
                && !full_text.trim().is_empty();

            if keep_persistent {
                let cid = conv_id.as_ref().unwrap();
                let mut tf = rules::ThinkFilter::default();
                let mut visible = tf.push(&full_text);
                visible.push_str(&tf.flush());
                let visible_trimmed = visible.trim();
                let mut hashes = vec![sha256_hex(visible_trimmed)];
                if mode.is_some_and(|m| m.eq_ignore_ascii_case("continue"))
                    && let Some(ref prev) = parts.last_assistant_text
                {
                    let combined = format!("{prev}\n\n{visible_trimmed}");
                    hashes.push(sha256_hex(combined.trim()));
                } else if mode.is_some_and(|m| m.eq_ignore_ascii_case("repair"))
                    && let Some(ref prev_hash) = parts.last_assistant_hash
                {
                    // If generation.rs rejects the style-repair candidate and keeps the original draft,
                    // keeping the original hash ensures the next turn still reuses this persistent session.
                    hashes.push(prev_hash.clone());
                }
                if let Some(proc) = guard.slot.as_mut() {
                    if proc.is_alive() {
                        proc.session_tick = proc.session_tick.saturating_add(1);
                        let tick = proc.session_tick;
                        proc.live_sessions.insert(
                            session_id.clone(),
                            LiveSession {
                                config_options,
                                model: current_model.clone(),
                                thought_level: current_thought.clone(),
                                last_used: tick,
                            },
                        );
                    } else {
                        *guard.slot = None;
                    }
                }
                let mut map = self.0.sessions.lock().unwrap_or_else(|e| e.into_inner());
                map.insert(
                    cid.clone(),
                    PersistedSession {
                        session_id,
                        system_hash: parts.system_hash,
                        last_assistant_hashes: hashes,
                        model: current_model,
                        thought_level: current_thought,
                        updated_at: chrono::Utc::now().timestamp_millis(),
                        context_state: next_context_state,
                    },
                );
                save_persisted_sessions(&self.0.profile_dir, &mut map);
            } else {
                clear_saved_session(&conv_id);
                if let Some(proc) = guard.slot.as_mut() {
                    if proc.is_alive() {
                        proc.close_session_best_effort(&session_id).await;
                    } else if loop_res.is_err() {
                        *guard.slot = None;
                    }
                }
            }

            loop_res?;

            Ok(AntigravityTurnResult {
                text: full_text,
                reasoning_chars,
                finish_reason,
                usage,
                capped,
                cancelled: was_cancelled,
                reused_session,
            })
        }
    }

    pub async fn complete_text(
        &self,
        model: &str,
        messages: &[Value],
        thinking_enabled: bool,
        effort: Option<&str>,
        cancelled: watch::Receiver<bool>,
    ) -> Result<AntigravityTurnResult> {
        self.complete_text_with_context(
            model,
            messages,
            thinking_enabled,
            effort,
            TurnSessionContext::default(),
            cancelled,
        )
        .await
    }

    pub async fn complete_text_with_context(
        &self,
        model: &str,
        messages: &[Value],
        thinking_enabled: bool,
        effort: Option<&str>,
        session_ctx: TurnSessionContext,
        cancelled: watch::Receiver<bool>,
    ) -> Result<AntigravityTurnResult> {
        self.stream_turn(
            model,
            messages,
            thinking_enabled,
            effort,
            session_ctx,
            cancelled,
            |_| async { false },
        )
        .await
    }

    pub async fn shutdown(&self) {
        #[cfg(not(target_os = "android"))]
        {
            if let Some(mut proc) = self.0.process.lock().await.take() {
                proc.kill().await;
            }
            let mut st = self.0.status.lock().unwrap_or_else(|e| e.into_inner());
            st.running = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_detection_and_prefix_stripping() {
        assert!(is_antigravity_route("antigravity:gemini-helium"));
        assert!(is_antigravity_route("gemini-helium"));
        assert!(is_antigravity_route("gemini-4-helium"));
        assert!(is_antigravity_route("helium"));
        assert!(is_antigravity_route("antigravity:gemini-4-neon"));
        assert!(is_antigravity_route("gemini-4-neon"));
        assert!(is_antigravity_route("gemini-neon"));
        assert!(is_antigravity_route("neon"));
        assert!(!is_antigravity_route("colab:gemma-4-31b"));
        assert_eq!(
            strip_model_prefix("antigravity:gemini-helium"),
            "gemini-helium"
        );
        assert_eq!(strip_model_prefix("gemini-helium"), "gemini-helium");
        assert_eq!(
            strip_model_prefix("antigravity:gemini-4-neon"),
            "gemini-4-neon"
        );
    }

    #[test]
    fn select_thought_level_maps_high_medium_and_thinking_off() {
        let opts = vec![json!({
            "id": "thought_level",
            "category": "thought_level",
            "type": "select",
            "currentValue": "high",
            "options": [
                {"value": "low", "name": "Low"},
                {"value": "medium", "name": "Medium"},
                {"value": "high", "name": "High"},
                {"value": "xhigh", "name": "Extra High"}
            ]
        })];
        assert_eq!(
            select_thought_level(&opts, true, Some("high")),
            Some(("thought_level".into(), "high".into()))
        );
        assert_eq!(
            select_thought_level(&opts, true, Some("medium")),
            Some(("thought_level".into(), "medium".into()))
        );
        // Deep thinking OFF picks minimum supported value ("low" when "off"/"none"/"minimal" absent).
        assert_eq!(
            select_thought_level(&opts, false, Some("high")),
            Some(("thought_level".into(), "low".into()))
        );

        let opts_with_off = vec![json!({
            "id": "thinking",
            "category": "thought_level",
            "type": "select",
            "options": [
                {"value": "off", "name": "Off"},
                {"value": "medium", "name": "Medium"},
                {"value": "high", "name": "High"}
            ]
        })];
        assert_eq!(
            select_thought_level(&opts_with_off, false, Some("high")),
            Some(("thinking".into(), "off".into()))
        );
    }

    #[test]
    fn select_helium_model_prefers_advertised_helium_option() {
        let opts = vec![json!({
            "id": "model",
            "category": "model",
            "type": "select",
            "options": [
                {"value": "gemini-pro-orchestrator-neon"},
                {"value": "gemini-4-neon"},
                {"value": "gemini-helium"},
                {"value": "gemini-4-carbon"}
            ]
        })];
        assert_eq!(
            select_helium_model(&opts, "gemini-helium"),
            Some(("model".into(), "gemini-helium".into()))
        );
        assert_eq!(
            select_antigravity_model(&opts, "gemini-4-neon"),
            Some(("model".into(), "gemini-4-neon".into()))
        );
        assert_eq!(
            select_antigravity_model(&opts, "gemini-neon"),
            Some(("model".into(), "gemini-4-neon".into()))
        );
        assert_eq!(
            select_antigravity_model(&opts, "neon"),
            Some(("model".into(), "gemini-4-neon".into()))
        );
    }

    #[test]
    fn format_messages_extracts_system_and_formats_history() {
        let msgs = vec![
            json!({"role": "system", "content": "Narre em português."}),
            json!({"role": "user", "content": "Oi!"}),
            json!({"role": "assistant", "content": "Lia: Olá!"}),
            json!({"role": "user", "content": "Tudo bem?"}),
        ];
        let (sys, prompt) = format_messages_for_acp(&msgs);
        assert!(sys.as_deref().unwrap().contains("Narre em português."));
        assert!(sys.as_deref().unwrap().contains("Não use ferramentas"));
        assert!(prompt.contains("[Histórico recente da conversa]"));
        assert!(prompt.contains("Usuário:\nOi!"));
        assert!(prompt.contains("Assistente:\nLia: Olá!"));
        assert!(prompt.contains("[Mensagem atual do usuário]\nTudo bem?"));
    }

    #[test]
    fn persistent_session_reuse_checks_continuity_and_preserves_turn_memories() {
        let turn1 = vec![
            json!({"role": "system", "content": "Narre em português."}),
            json!({"role": "user", "content": "[CONTEXTO ATUAL DA HISTÓRIA]\nMemória A\n[FIM DO CONTEXTO]\n\nOi!"}),
        ];
        let p1 = extract_turn_parts(&turn1);
        assert_eq!(p1.prior_dialogue_len, 0);
        assert!(p1.incremental_prompt.contains("Memória A"));
        assert!(!p1.seed_prompt.contains("[Histórico recente da conversa]"));

        let saved = PersistedSession {
            session_id: "sess-1".into(),
            system_hash: p1.system_hash.clone(),
            last_assistant_hashes: vec![sha256_hex("Lia: Olá!")],
            model: Some("gemini-helium".into()),
            thought_level: Some("high".into()),
            updated_at: 1,
            context_state: SessionContextState::default(),
        };

        // Turn 2: normal send with freshly retrieved Memory B -> reuses session and sends ONLY Turn 2 + Memory B.
        let turn2 = vec![
            json!({"role": "system", "content": "Narre em português."}),
            json!({"role": "user", "content": "Oi!"}),
            json!({"role": "assistant", "content": "Lia: Olá!"}),
            json!({"role": "user", "content": "[CONTEXTO ATUAL DA HISTÓRIA]\nMemória B\n[FIM DO CONTEXTO]\n\nTudo bem?"}),
        ];
        let p2 = extract_turn_parts(&turn2);
        assert!(can_reuse_session(&saved, &p2, Some("send")));
        assert!(can_reuse_session(&saved, &p2, Some("continue")));
        assert!(!can_reuse_session(&saved, &p2, Some("regenerate")));
        assert!(p2.incremental_prompt.contains("Memória B"));
        assert!(p2.incremental_prompt.contains("Tudo bem?"));
        assert!(!p2.incremental_prompt.contains("[Histórico recente da conversa]"));
        assert!(!p2.incremental_prompt.contains("Oi!"));

        // Edited/branched assistant reply -> must NOT reuse stale session.
        let edited = vec![
            json!({"role": "system", "content": "Narre em português."}),
            json!({"role": "user", "content": "Oi!"}),
            json!({"role": "assistant", "content": "Lia: Outra resposta."}),
            json!({"role": "user", "content": "Tudo bem?"}),
        ];
        assert!(!can_reuse_session(&saved, &extract_turn_parts(&edited), Some("send")));

        // Edited character/system prompt -> must NOT reuse stale session.
        let changed_sys = vec![
            json!({"role": "system", "content": "Narre em português. Nova regra."}),
            json!({"role": "user", "content": "Oi!"}),
            json!({"role": "assistant", "content": "Lia: Olá!"}),
            json!({"role": "user", "content": "Tudo bem?"}),
        ];
        assert!(!can_reuse_session(&saved, &extract_turn_parts(&changed_sys), Some("send")));

        // Cleared conversation -> must NOT reuse stale session.
        assert!(!can_reuse_session(&saved, &p1, Some("send")));

        // Repair mode -> must NOT reuse main persistent session.
        assert!(!can_reuse_session(&saved, &p2, Some("repair")));

        // Rolling window cap -> must rotate once acp_turns > window_pairs + MAX_EXTRA_ACP_TURNS.
        let mut overgrown = saved.clone();
        overgrown.context_state.acp_turns = 8 + MAX_EXTRA_ACP_TURNS + 1;
        assert!(!can_reuse_session(&overgrown, &p2, Some("send")));
    }

    #[test]
    fn acp_closed_world_compaction_and_delta_dedup() {
        let sys = "Regras.\n\n[PERSONA DO USUÁRIO]\nO usuário interpreta Alex, controlado exclusivamente por ele.\n";
        let turn1_user = "[CONTEXTO ATUAL DA HISTÓRIA — informação do narrador]\n\n\
[CENA ANTERIOR — referência]\nLocal: Sala\nPresentes: Alex, Lia\n\n\
[CONHECIMENTO POR PERSONAGEM — sem metagaming]\n\
Lia: sabe [M1]; NÃO sabe e não pode agir sobre [M2]\n\
Alex: sabe [M1], [M2]\n\n\
[MEMÓRIAS RELEVANTES]\n\
[M1] (fixada, fact) Mundo: A porta tem selo azul.\n\
[M2] (fact) Lia: Segredo do cofre.\n\
[FIM DO CONTEXTO]\n\n\
Oi Lia!\n\n\
[Lembrete: pt-BR; formato *ação* / Nome: fala; ESTILO E LIMITES OBRIGATÓRIOS: tamanho máximo até 1.500 car.; ~65% falas; tudo na mensagem acima já aconteceu]";

        let p1 = extract_turn_parts(&[
            json!({"role": "system", "content": sys}),
            json!({"role": "user", "content": turn1_user}),
        ]);
        let (seed, s1) = prepare_acp_prompt_and_state(&p1, None, Some("send"));
        assert!(!seed.contains("Alex: sabe"), "persona line must be dropped from ACP knowledge: {seed}");
        assert!(!seed.contains("NÃO sabe e não pode agir sobre"), "negative knowledge list must be compacted: {seed}");
        assert!(seed.contains("Regra fechada:"));
        assert!(seed.contains("Lia: sabe [M1]"));
        assert!(seed.contains("Segredo do cofre."));

        let saved = PersistedSession {
            session_id: "sess-delta".into(),
            system_hash: p1.system_hash.clone(),
            last_assistant_hashes: vec![sha256_hex("Lia: Oi!")],
            model: Some("gemini-helium".into()),
            thought_level: Some("low".into()),
            updated_at: 1,
            context_state: s1,
        };

        // Turn 2: identical scene, memories, knowledge and style -> context and reminder omitted.
        let p2 = extract_turn_parts(&[
            json!({"role": "system", "content": sys}),
            json!({"role": "user", "content": "Oi Lia!"}),
            json!({"role": "assistant", "content": "Lia: Oi!"}),
            json!({"role": "user", "content": turn1_user.replace("Oi Lia!", "E agora?")}),
        ]);
        let (delta2, s2) = prepare_acp_prompt_and_state(&p2, Some(&saved), Some("send"));
        assert!(!delta2.contains("[CONTEXTO ATUAL DA HISTÓRIA"), "{delta2}");
        assert!(!delta2.contains("[Lembrete:"), "{delta2}");
        assert!(!delta2.contains("Segredo do cofre."), "{delta2}");
        assert!(delta2.contains("E agora?"));
        assert_eq!(s2.acp_turns, 2);

        // Turn 3: new memory added + same NPC set -> only the new memory and its knowledge entry are sent.
        let turn3_user = "[CONTEXTO ATUAL DA HISTÓRIA — informação do narrador]\n\n\
[CENA ANTERIOR — referência]\nLocal: Sala\nPresentes: Alex, Lia\n\n\
[CONHECIMENTO POR PERSONAGEM — sem metagaming]\n\
Lia: sabe [M1], [M3]; NÃO sabe e não pode agir sobre [M2]\n\
Alex: sabe [M1], [M2], [M3]\n\n\
[MEMÓRIAS RELEVANTES]\n\
[M1] (fixada, fact) Mundo: A porta tem selo azul.\n\
[M2] (fact) Lia: Segredo do cofre.\n\
[M3] (fact) Lia: O medalhão brilha.\n\
[FIM DO CONTEXTO]\n\n\
Olha o medalhão!\n\n\
[Lembrete: pt-BR; formato *ação* / Nome: fala; ESTILO E LIMITES OBRIGATÓRIOS: tamanho máximo até 1.500 car.; ~65% falas; tudo na mensagem acima já aconteceu]";
        let saved2 = PersistedSession { context_state: s2, ..saved };
        let p3 = extract_turn_parts(&[
            json!({"role": "system", "content": sys}),
            json!({"role": "user", "content": "Oi Lia!"}),
            json!({"role": "assistant", "content": "Lia: Oi!"}),
            json!({"role": "user", "content": turn3_user}),
        ]);
        let (delta3, mut s3) = prepare_acp_prompt_and_state(&p3, Some(&saved2), Some("send"));
        assert!(delta3.contains("O medalhão brilha."), "{delta3}");
        assert!(delta3.contains("Lia: sabe [M3]"), "{delta3}");
        assert!(!delta3.contains("A porta tem selo azul."), "{delta3}");
        assert!(!delta3.contains("Segredo do cofre."), "{delta3}");
        assert!(!delta3.contains("[M1]"), "{delta3}");

        // Turn 8 (> RECENT_RECALL_WINDOW_TURNS after Turn 1): re-triggered dynamic memory and raw
        // excerpt MUST be re-delivered while the pinned memory stays deduplicated session-wide.
        s3.acp_turns = 7;
        let saved_later = PersistedSession {
            context_state: s3,
            ..saved2
        };
        let turn8_user = "[CONTEXTO ATUAL DA HISTÓRIA — informação do narrador]\n\n\
[CENA ANTERIOR — referência]\nLocal: Sala\nPresentes: Alex, Lia\n\n\
[CONHECIMENTO POR PERSONAGEM — sem metagaming]\n\
Lia: sabe [M1], [M2]\n\
Alex: sabe [M1], [M2]\n\n\
[MEMÓRIAS RELEVANTES]\n\
[M1] (fixada, fact) Mundo: A porta tem selo azul.\n\
[M2] (fact) Lia: Segredo do cofre.\n\n\
[TRECHOS ORIGINAIS ANTIGOS CITADOS]\n\
Vou te chamar de Arasy a partir de hoje.\n\
[FIM DO CONTEXTO]\n\n\
Ei Arasy, lembra do cofre?\n\n\
[Lembrete: pt-BR; formato *ação* / Nome: fala; ESTILO E LIMITES OBRIGATÓRIOS: tamanho máximo até 1.500 car.; ~65% falas; tudo na mensagem acima já aconteceu]";
        let p8 = extract_turn_parts(&[
            json!({"role": "system", "content": sys}),
            json!({"role": "user", "content": "Oi Lia!"}),
            json!({"role": "assistant", "content": "Lia: Oi!"}),
            json!({"role": "user", "content": turn8_user}),
        ]);
        let (delta8, mut s8) = prepare_acp_prompt_and_state(&p8, Some(&saved_later), Some("send"));
        assert!(
            delta8.contains("Segredo do cofre."),
            "Dynamic memory re-triggered >3 turns later must be re-delivered: {delta8}"
        );
        assert!(
            delta8.contains("Vou te chamar de Arasy a partir de hoje."),
            "Raw excerpt triggered on Turn 8 must be delivered: {delta8}"
        );
        assert!(
            !delta8.contains("A porta tem selo azul."),
            "Pinned static memory must remain deduplicated across session: {delta8}"
        );

        // Turn 9 (consecutive turn): the raw excerpt delivered on Turn 8 is omitted to save tokens.
        let saved8 = PersistedSession {
            context_state: s8.clone(),
            ..saved_later
        };
        let (delta9, _) = prepare_acp_prompt_and_state(&p8, Some(&saved8), Some("send"));
        assert!(
            !delta9.contains("Vou te chamar de Arasy a partir de hoje."),
            "Raw excerpt from immediate previous turn should be deduplicated: {delta9}"
        );

        // Turn 13 (>3 turns after Turn 8): re-triggering the same raw excerpt re-delivers it.
        s8.acp_turns = 12;
        let saved12 = PersistedSession {
            context_state: s8,
            ..saved8
        };
        let (delta13, _) = prepare_acp_prompt_and_state(&p8, Some(&saved12), Some("send"));
        assert!(
            delta13.contains("Vou te chamar de Arasy a partir de hoje."),
            "Raw excerpt re-triggered >3 turns later must be re-delivered: {delta13}"
        );
    }

    #[test]
    fn acp_stable_memory_indices_prevent_chronological_collision() {
        let sys = "Regras.\n\n[PERSONA DO USUÁRIO]\nO usuário interpreta Alex, controlado exclusivamente por ele.\n";
        let turn1_user = "[CONTEXTO ATUAL DA HISTÓRIA — informação do narrador]\n\n\
[CONHECIMENTO POR PERSONAGEM — sem metagaming]\n\
Lia: sabe [M1]\n\
Alex: sabe [M1]\n\n\
[MEMÓRIAS RELEVANTES]\n\
[M1] (EVENT, T4) Lia: A janela do segundo andar foi quebrada.\n\
[FIM DO CONTEXTO]\n\n\
Vamos checar lá em cima.";
        let p1 = extract_turn_parts(&[
            json!({"role": "system", "content": sys}),
            json!({"role": "user", "content": turn1_user}),
        ]);
        let (seed, s1) = prepare_acp_prompt_and_state(&p1, None, Some("send"));
        assert!(seed.contains("[M1] (EVENT, T4)"), "{seed}");
        assert!(seed.contains("Lia: sabe [M1]"), "{seed}");

        let saved = PersistedSession {
            session_id: "sess-chrono".into(),
            system_hash: p1.system_hash.clone(),
            last_assistant_hashes: vec![sha256_hex("Lia: Vamos.")],
            model: Some("gemini-helium".into()),
            thought_level: Some("low".into()),
            updated_at: 1,
            context_state: s1,
        };

        // Turn 2: an older memory (T2) is retrieved and sorted chronologically BEFORE T4,
        // so context.rs labels T2 as [M1] and T4 as [M2]. ACP must assign a fresh [M2] to T2
        // instead of colliding with Turn 1's [M1] (T4), and scope closed-world to new [Mi] only.
        let turn2_user = "[CONTEXTO ATUAL DA HISTÓRIA — informação do narrador]\n\n\
[CONHECIMENTO POR PERSONAGEM — sem metagaming]\n\
Lia: sabe [M1], [M2]\n\
Alex: sabe [M1], [M2]\n\n\
[MEMÓRIAS RELEVANTES]\n\
[M1] (EVENT, T2) Alex: Alex chegou de trem na estação.\n\
[M2] (EVENT, T4) Lia: A janela do segundo andar foi quebrada.\n\
[FIM DO CONTEXTO]\n\n\
E sobre a estação?";
        let p2 = extract_turn_parts(&[
            json!({"role": "system", "content": sys}),
            json!({"role": "user", "content": "Vamos checar lá em cima."}),
            json!({"role": "assistant", "content": "Lia: Vamos."}),
            json!({"role": "user", "content": turn2_user}),
        ]);
        let (delta2, _) = prepare_acp_prompt_and_state(&p2, Some(&saved), Some("send"));
        assert!(
            delta2.contains("[M2] (EVENT, T2) Alex: Alex chegou de trem na estação."),
            "Newly surfaced older memory must get stable [M2] without reusing [M1]: {delta2}"
        );
        assert!(
            !delta2.contains("[M1]"),
            "Already-active [M1] (T4) must not be collided with or re-sent: {delta2}"
        );
        assert!(
            delta2.contains("Lia: sabe [M2]")
                && delta2.contains("somente para os [Mi] novos abaixo"),
            "Incremental knowledge must remap to [M2] and scope closed-world to newly delivered items: {delta2}"
        );
    }

    #[test]
    fn acp_resolved_threads_notify_persistent_session() {
        let sys = "Regras.\n\n[PERSONA DO USUÁRIO]\nO usuário interpreta Alex, controlado exclusivamente por ele.\n";
        let turn1_user = "[CONTEXTO ATUAL DA HISTÓRIA — informação do narrador]\n\n\
[THREADS ABERTAS]\n\
O mercenário atirador ainda está no prédio principal.\n\
Encontro marcado com Tatiana às 20h.\n\
[FIM DO CONTEXTO]\n\n\
Vamos conversar.";
        let p1 = extract_turn_parts(&[
            json!({"role": "system", "content": sys}),
            json!({"role": "user", "content": turn1_user}),
        ]);
        let (_, s1) = prepare_acp_prompt_and_state(&p1, None, Some("send"));
        let saved1 = PersistedSession {
            session_id: "sess-thr".into(),
            system_hash: p1.system_hash.clone(),
            last_assistant_hashes: vec![sha256_hex("Lia: Certo.")],
            model: Some("gemini-helium".into()),
            thought_level: Some("low".into()),
            updated_at: 1,
            context_state: s1,
        };

        // Turn 2: debunked sniper thread was resolved -> only the 20h meeting remains.
        let turn2_user = "[CONTEXTO ATUAL DA HISTÓRIA — informação do narrador]\n\n\
[THREADS ABERTAS]\n\
Encontro marcado com Tatiana às 20h.\n\
[FIM DO CONTEXTO]\n\n\
Pronto, resolvido.";
        let p2 = extract_turn_parts(&[
            json!({"role": "system", "content": sys}),
            json!({"role": "user", "content": "Vamos conversar."}),
            json!({"role": "assistant", "content": "Lia: Certo."}),
            json!({"role": "user", "content": turn2_user}),
        ]);
        let (delta2, s2) = prepare_acp_prompt_and_state(&p2, Some(&saved1), Some("send"));
        assert!(
            delta2.contains("lista atualizada; pendências anteriores ausentes foram resolvidas ou desmentidas")
                && delta2.contains("Encontro marcado com Tatiana às 20h.")
                && !delta2.contains("mercenário atirador"),
            "ACP must explicitly supersede resolved threads instead of leaving them stale in session memory: {delta2}"
        );

        // Turn 3: all threads resolved -> section omitted by context.rs -> ACP emits closure notice.
        let p3 = extract_turn_parts(&[
            json!({"role": "system", "content": sys}),
            json!({"role": "user", "content": "Pronto, resolvido."}),
            json!({"role": "assistant", "content": "Lia: Ótimo."}),
            json!({"role": "user", "content": "Vamos jantar."}),
        ]);
        let saved2 = PersistedSession {
            last_assistant_hashes: vec![sha256_hex("Lia: Ótimo.")],
            context_state: s2,
            ..saved1
        };
        let (delta3, _) = prepare_acp_prompt_and_state(&p3, Some(&saved2), Some("send"));
        assert!(
            delta3.contains("Todas as pendências anteriores foram resolvidas ou desmentidas."),
            "Clearing all open threads must notify persistent ACP session: {delta3}"
        );
    }

    #[test]
    fn disconnected_marker_overrides_saved_token_and_unified_session() {
        let dir = tempfile::tempdir().unwrap();
        let acp_dir = dir.path().join("antigravity-acp");
        std::fs::create_dir_all(&acp_dir).unwrap();
        std::fs::write(acp_dir.join("acp_token.json"), "{}").unwrap();
        assert!(AntigravityClient::has_saved_token_at(dir.path()));

        // Local disconnect marker created by start-server.bat option [4] blocks auth even if tokens/unified session exist.
        std::fs::write(AntigravityClient::disconnected_marker_at(dir.path()), "1").unwrap();
        assert!(AntigravityClient::is_locally_disconnected(dir.path()));
        assert!(!AntigravityClient::has_saved_token_at(dir.path()));

        // Removing the marker re-enables saved token / unified session.
        std::fs::remove_file(AntigravityClient::disconnected_marker_at(dir.path())).unwrap();
        assert!(AntigravityClient::has_saved_token_at(dir.path()));
    }

    #[test]
    fn select_antigravity_model_resolves_custom_cli_models_without_falling_back_to_helium() {
        let options = vec![json!({
            "id": "model",
            "category": "model",
            "type": "select",
            "currentValue": "gemini-helium",
            "options": [
                {"value": "gemini-helium", "name": "Gemini Helium"},
                {"value": "gemini-4-neon", "name": "Gemini 4 Neon"},
                {"value": "gemini-4-hydrogen", "name": "Gemini 4 Hydrogen"},
                {"value": "gemini-4-carbon", "name": "Gemini 4 Carbon"},
                {"value": "claude-opus-5-5", "name": "Claude Opus 5.5"}
            ]
        })];

        assert_eq!(
            select_antigravity_model(&options, "gemini-4-hydrogen"),
            Some(("model".into(), "gemini-4-hydrogen".into()))
        );
        assert_eq!(
            select_antigravity_model(&options, "gemini-4-neon"),
            Some(("model".into(), "gemini-4-neon".into()))
        );
        assert_eq!(
            select_antigravity_model(&options, "gemini-4-carbon"),
            Some(("model".into(), "gemini-4-carbon".into()))
        );
        assert_eq!(
            select_antigravity_model(&options, "claude-opus-5-5"),
            Some(("model".into(), "claude-opus-5-5".into()))
        );
        assert_eq!(
            select_antigravity_model(&options, "future-custom-cli-model"),
            Some(("model".into(), "future-custom-cli-model".into()))
        );
    }
}
