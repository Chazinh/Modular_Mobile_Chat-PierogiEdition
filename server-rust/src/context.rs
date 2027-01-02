//! Context assembly with coverage-checked history compression and explicit token estimates.
use crate::{Result, n, presets::Plan, rules, s, style_policy};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

const DEFAULT_CORE_PROMPT: &str = include_str!("core-prompt.example.txt");

static CORE_PROMPT_DATA_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Registers the active `DATA_DIR` so optional personal `DATA_DIR/core-prompt.txt`
/// overrides are loaded at runtime without ever being compiled into release binaries.
pub fn set_core_prompt_data_dir(dir: PathBuf) {
    if let Ok(mut guard) = CORE_PROMPT_DATA_DIR.write() {
        *guard = Some(dir);
    }
}

fn core_prompt_template_from_dir(dir: Option<&Path>) -> String {
    if let Some(d) = dir
        && let Ok(raw) = std::fs::read_to_string(d.join("core-prompt.txt"))
    {
        let clean = raw.trim_start_matches('\u{feff}').trim();
        if !clean.is_empty() {
            return clean.to_owned();
        }
    }
    DEFAULT_CORE_PROMPT.to_owned()
}

pub fn load_core_prompt_template() -> String {
    if let Some(env_path) = std::env::var_os("MC_CORE_PROMPT_FILE") {
        let p = PathBuf::from(env_path);
        if let Ok(raw) = std::fs::read_to_string(&p) {
            let clean = raw.trim_start_matches('\u{feff}').trim();
            if !clean.is_empty() {
                return clean.to_owned();
            }
        }
    }
    if let Ok(guard) = CORE_PROMPT_DATA_DIR.read() {
        return core_prompt_template_from_dir(guard.as_deref());
    }
    DEFAULT_CORE_PROMPT.to_owned()
}

pub const CONTINUE: &str = "Continue a cena exatamente de onde parou, no mesmo formato, sem repetir o que já foi escrito e sem agir por mim.";
pub const MAX_INLINE_UNPROCESSED: usize = 2;
pub struct Context {
    pub messages: Vec<Value>,
    pub report: Value,
    pub raw_estimate: usize,
    pub selected_history_len: usize,
}

/// Result of scene presence resolution during context assembly.
#[derive(Debug, Clone)]
pub struct ScenePresenceResolution {
    pub effective_scene: Value,
    pub effective_present: Vec<String>,
    pub invalidated_characters: Vec<String>,
    pub transition_detected: bool,
}

/// Detects scene/location transitions and invalidates stale N-1 presence cache to eliminate ghost characters.
pub fn resolve_scene_presence(
    scene: &Value,
    current_user: &str,
    _pairs: &[Value],
    persona: &str,
) -> ScenePresenceResolution {
    if scene.is_null() || !scene.is_object() {
        return ScenePresenceResolution {
            effective_scene: scene.clone(),
            effective_present: Vec::new(),
            invalidated_characters: Vec::new(),
            transition_detected: false,
        };
    }

    let raw_present: Vec<String> = array(&scene["present"])
        .iter()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect();

    let transition_detected = detect_transition_in_text(current_user);

    if !transition_detected {
        return ScenePresenceResolution {
            effective_scene: scene.clone(),
            effective_present: raw_present,
            invalidated_characters: Vec::new(),
            transition_detected: false,
        };
    }

    let is_solo = detect_solo_movement(current_user);
    let mut effective_present = Vec::<String>::new();
    let mut invalidated = Vec::<String>::new();
    let persona_key = rules::key(persona);

    effective_present.push(persona.to_string());

    if !is_solo {
        for char_name in &raw_present {
            let key = rules::key(char_name);
            if key == persona_key {
                continue;
            }
            if accompanies_transition(char_name, current_user) {
                if !effective_present.iter().any(|c| rules::key(c) == key) {
                    effective_present.push(char_name.clone());
                }
            } else if !invalidated.iter().any(|c| rules::key(c) == key) {
                invalidated.push(char_name.clone());
            }
        }
    } else {
        for char_name in &raw_present {
            let key = rules::key(char_name);
            if key != persona_key && !invalidated.iter().any(|c| rules::key(c) == key) {
                invalidated.push(char_name.clone());
            }
        }
    }

    let mut modified_scene = scene.clone();
    modified_scene["present"] = json!(effective_present);
    // Invalidate room-specific objects from previous room
    modified_scene["objects"] = json!([]);
    let present_keys: HashSet<String> = effective_present.iter().map(|n| rules::key(n)).collect();
    if let Some(chars) = modified_scene["characters"].as_array_mut() {
        chars.retain(|c| present_keys.contains(&rules::key(&s(c, "name"))));
    }
    modified_scene["transition_detected"] = json!(true);

    ScenePresenceResolution {
        effective_scene: modified_scene,
        effective_present,
        invalidated_characters: invalidated,
        transition_detected: true,
    }
}

fn detect_transition_in_text(text: &str) -> bool {
    let lower = text.to_lowercase();
    const NON_TRANSITION_EXCLUSIONS: &[&str] = &[
        "entra em pânico", "entra em panico", "entra em choque", "entra em transe", "entra em colapso", "entra em detalhes",
        "entro em pânico", "entro em panico", "entro em choque", "entro em transe", "entro em colapso",
        "sai do sério", "sai do serio", "saio do sério", "saio do serio", "saiu do sério", "saiu do serio",
        "sai do controle", "saio do controle", "saiu do controle",
        "olhar volta para", "olhos voltam para", "atenção volta para", "atencao volta para", "conversa segue para",
        "conversa volta para", "assunto volta para", "assunto segue para",
        "chego no meu limite", "chego ao meu limite", "chega no seu limite", "chega ao limite",
        "deixo o copo", "deixo a porta", "deixo o livro", "deixo o bilhete", "deixo a chave",
        "deixo a bolsa", "deixo o prato", "deixo o telefone", "deixo o celular",
        "deixa o copo", "deixa a porta", "deixa o livro", "deixa o bilhete", "deixa a chave",
        "deixando o copo", "deixando a porta", "deixando o livro",
    ];
    let mut sanitized = lower.clone();
    for exc in NON_TRANSITION_EXCLUSIONS {
        if sanitized.contains(exc) {
            sanitized = sanitized.replace(exc, " ");
        }
    }

    const MOVEMENT_PREFIXES: &[&str] = &[
        "vai para", "vai até", "vai ao", "vai à", "vou para", "vou até", "vou ao", "vou à",
        "vamos para", "vamos até", "vamos ao", "vamos à", "foi para", "foi até", "foi ao", "foi à",
        "fui para", "fui até", "fui ao", "fui à", "fomos para", "fomos até", "fomos ao", "fomos à",
        "caminha para", "caminha até", "caminho para", "caminho até", "caminhamos para", "caminhamos até",
        "sai da", "sai do", "sai de", "saio da", "saio do", "saio de",
        "saímos da", "saímos do", "saímos de", "saímos para", "saímos até", "saímos ao", "saímos à",
        "saimos da", "saimos do", "saimos de", "saimos para", "saimos até", "saimos ao", "saimos à",
        "saiu da", "saiu do", "saiu de", "deixa a", "deixa o", "deixo a", "deixo o", "deixando a", "deixando o",
        "entra na", "entra no", "entra em", "entro na", "entro no", "entro em", "entramos na", "entramos no",
        "chega na", "chega no", "chego na", "chego no", "chegamos na", "chegamos no", "chegou na", "chegou no",
        "segue para", "sigo para", "seguimos para", "dirige-se para", "dirijo-me para",
        "volta para", "volto para", "voltamos para", "retorna para", "retorno para",
        "indo para", "saindo da", "saindo do", "entrando na", "entrando no",
    ];
    if MOVEMENT_PREFIXES.iter().any(|prefix| contains_word_sequence(&sanitized, prefix)) {
        return true;
    }
    const TIME_JUMPS: &[&str] = &[
        "mais tarde", "no dia seguinte", "horas depois", "minutos depois",
        "na manhã seguinte", "à noite", "no outro dia", "dias depois",
    ];
    if TIME_JUMPS.iter().any(|jump| lower.contains(jump)) {
        return true;
    }
    if lower.contains("[cena:") || lower.contains("[local:") {
        return true;
    }
    false
}

fn contains_word_sequence(text: &str, phrase: &str) -> bool {
    let mut search_from = 0;
    while let Some(pos) = text[search_from..].find(phrase) {
        let abs_pos = search_from + pos;
        let before_ok = abs_pos == 0 || !text[..abs_pos].chars().last().map_or(false, |c| c.is_alphanumeric());
        let after_pos = abs_pos + phrase.len();
        let after_ok = after_pos == text.len() || !text[after_pos..].chars().next().map_or(false, |c| c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        if let Some(ch) = text[abs_pos..].chars().next() {
            search_from = abs_pos + ch.len_utf8();
        } else {
            break;
        }
    }
    false
}

fn detect_solo_movement(text: &str) -> bool {
    let lower = text.to_lowercase();
    const SOLO_INDICATORS: &[&str] = &[
        "sozinho", "sozinha", "sozinhos", "sozinhas",
        "a sós", "sem ninguém", "desacompanhado", "desacompanhada",
        "por conta própria", "sozinho.", "sozinha.",
    ];
    SOLO_INDICATORS.iter().any(|ind| lower.contains(ind))
}

fn accompanies_transition(char_name: &str, text: &str) -> bool {
    let lower_text = text.to_lowercase();
    let lower_name = char_name.to_lowercase();
    if !lower_text.contains(&lower_name) {
        return false;
    }
    let left_behind = [
        format!("deixo {lower_name}"),
        format!("deixa {lower_name}"),
        format!("deixando {lower_name}"),
        format!("sem {lower_name}"),
    ];
    if left_behind.iter().any(|p| lower_text.contains(p)) {
        return false;
    }

    let stay_indicators = [
        format!("{lower_name}, fique"),
        format!("{lower_name} fique"),
        format!("{lower_name}, fica"),
        format!("{lower_name} fica"),
        format!("{lower_name}, espere"),
        format!("{lower_name} espere"),
        format!("{lower_name}, espera"),
        format!("{lower_name} espera"),
        format!("{lower_name}, permaneça"),
        format!("{lower_name} permaneça"),
        format!("{lower_name}, permanece"),
        format!("{lower_name} permanece"),
        format!("fique aqui, {lower_name}"),
        format!("fica aqui, {lower_name}"),
        format!("espere aqui, {lower_name}"),
        format!("espera aqui, {lower_name}"),
        format!("{lower_name}, cuide"),
        format!("{lower_name}, vigie"),
    ];
    if stay_indicators.iter().any(|p| lower_text.contains(p)) {
        return false;
    }

    let words: Vec<&str> = lower_text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let word_stream = words.join(" ");
    let normalized_stay = [
        format!("{lower_name} fique"),
        format!("{lower_name} fica"),
        format!("{lower_name} espere"),
        format!("{lower_name} espera"),
        format!("{lower_name} permaneça"),
        format!("{lower_name} permaneca"),
        format!("{lower_name} permanece"),
        format!("{lower_name} aguarde"),
        format!("{lower_name} vigie"),
        format!("{lower_name} cuide"),
        format!("fique aqui {lower_name}"),
        format!("fica aqui {lower_name}"),
        format!("espere aqui {lower_name}"),
        format!("espera aqui {lower_name}"),
    ];
    if normalized_stay.iter().any(|p| word_stream.contains(p)) {
        return false;
    }

    let companion_patterns = [
        format!("com {lower_name}"),
        format!("e {lower_name}"),
        format!("{lower_name} e eu"),
        format!("{lower_name} me acompanha"),
        format!("{lower_name} nos acompanha"),
        format!("{lower_name} me segue"),
        format!("{lower_name} vem"),
        format!("junto com {lower_name}"),
        format!("juntos com {lower_name}"),
        format!("levando {lower_name}"),
        format!("puxando {lower_name}"),
        format!("chamando {lower_name}"),
        format!("mão de {lower_name}"),
        format!("olha para {lower_name}"),
        format!("diz a {lower_name}"),
        format!("diz para {lower_name}"),
        format!("chama {lower_name}"),
        format!("pega {lower_name}"),
        format!("abraça {lower_name}"),
    ];
    if companion_patterns.iter().any(|p| lower_text.contains(p)) {
        return true;
    }
    let plural_movement = ["saímos", "vamos", "caminhamos", "fomos", "juntos", "juntas"];
    if plural_movement.iter().any(|m| lower_text.contains(m)) {
        return true;
    }
    false
}

/// (minimum, maximum, preferred) recent history pairs, clamped (8–50).
pub fn pair_limits(conv: &Value) -> (usize, usize, usize) {
    let settings = &conv["settings"]["context"];
    let maximum = settings["maxPairs"].as_u64().unwrap_or(50).clamp(8, 50) as usize;
    let minimum = settings["minPairs"]
        .as_u64()
        .unwrap_or(8)
        .clamp(8, maximum as u64) as usize;
    let preferred = settings["preferredPairs"]
        .as_u64()
        .unwrap_or(15)
        .clamp(minimum as u64, maximum as u64) as usize;
    (minimum, maximum, preferred)
}
/// How many recent pairs the store must load: the `assemble` ladder never goes past the preferred value, and
/// retrieval expands to the smallest coverage-checked window.
pub fn pairs_to_load(conv: &Value) -> usize {
    let (_, maximum, preferred) = pair_limits(conv);
    preferred.min(maximum)
}

/// Retrieval window start aligned strictly with the active history window cutoff.
/// Does not lock to 8; starts with preferred pairs (clamped by maxPairs) and only descends
/// to summarized rungs when history token volume exceeds softLimit.
pub fn retrieval_window_start(data: &Value) -> i64 {
    retrieval_window_start_for(data, false)
}
pub fn default_context_hard_limit() -> u64 {
    static LIMIT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        std::env::var("MC_DEFAULT_CONTEXT_HARD_LIMIT")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(32_000)
    })
}

fn history_ladder(
    data: &Value,
    available: &[Value],
    minimum: usize,
    preferred: usize,
    compact: bool,
    settings: &Value,
) -> Vec<usize> {
    let mut ladder = vec![
        preferred,
        preferred.saturating_sub(2).max(minimum),
        preferred.saturating_sub(5).max(minimum),
        ((preferred * 2) / 3).max(minimum),
        (preferred / 2).max(minimum),
        ((preferred * 2) / 5).max(minimum),
        (preferred / 3).max(minimum),
        (preferred / 4).max(minimum),
        minimum,
    ];
    if !compact && settings["adaptiveHistory"] != false {
        let summarized = [16, 12, 10, 8]
            .into_iter()
            .filter(|take| *take < minimum && summarized_before(data, available, *take));
        ladder.extend(summarized);
    }
    ladder.sort_unstable_by(|a, b| b.cmp(a));
    ladder.dedup();
    ladder
}

pub fn effective_context_limits(
    conv: &Value,
    context_window_override: Option<u64>,
    max_tokens: u64,
    compact: bool,
) -> (usize, usize) {
    let settings = &conv["settings"]["context"];
    let context_window = context_window_override.unwrap_or_else(|| {
        let preset = crate::presets::by_id(&crate::s(conv, "presetId"));
        preset["contextWindow"].as_u64().unwrap_or(128_000)
    });
    let input_capacity = context_window
        .saturating_sub(max_tokens.saturating_add(64))
        .max(1);
    let hard_cap = if compact {
        input_capacity
    } else {
        input_capacity.max(128_000)
    };
    let hard = settings["hardLimit"]
        .as_u64()
        .unwrap_or_else(|| input_capacity.min(default_context_hard_limit()).max(1))
        .clamp(1, hard_cap) as usize;
    let soft = settings["softLimit"]
        .as_u64()
        .unwrap_or_else(|| ((hard as f64) * 0.85) as u64)
        .clamp(1, hard as u64) as usize;
    (hard, soft)
}

/// `compact` must mirror `assemble`: the phone's local model keeps only 6 pairs. Using the full 30-pair ladder
/// here excluded turns 7..30 from retrieval while `assemble` left them out of the history too, so they vanished.
pub fn retrieval_window_start_for(data: &Value, compact: bool) -> i64 {
    retrieval_window_start_with_limits(data, compact, None, 0)
}

pub fn retrieval_window_start_for_plan(data: &Value, plan: &Plan) -> i64 {
    retrieval_window_start_with_limits(
        data,
        plan.controls["mobileCompact"] == true,
        plan.capacity["contextWindow"].as_u64(),
        plan.body["max_tokens"].as_u64().unwrap_or(0),
    )
}

pub fn retrieval_window_start_with_limits(
    data: &Value,
    compact: bool,
    context_window_override: Option<u64>,
    max_tokens: u64,
) -> i64 {
    let pairs = array(&data["pairs"]);
    let (minimum, maximum, preferred) = if compact { (0, 6, 6) } else { pair_limits(&data["conv"]) };
    let settings = &data["conv"]["settings"]["context"];
    let (_hard, soft) = effective_context_limits(&data["conv"], context_window_override, max_tokens, compact);

    let available = &pairs[pairs.len().saturating_sub(maximum)..];
    let ladder = history_ladder(data, available, minimum, preferred, compact, settings);

    let fixed_overhead_raw = if compact { 600 } else { 2200 }
        + rules::estimate(&s(&data["conv"], "prompt"))
        + rules::estimate(&s(&data["current"], "userText"));

    let mut selected_take = ladder.last().copied().unwrap_or(minimum).min(available.len());
    for &step in &ladder {
        let take = step.min(available.len());
        let slice = &available[available.len().saturating_sub(take)..];
        let slice_raw: usize = slice
            .iter()
            .map(|p| {
                rules::estimate(p["user"].as_str().unwrap_or_default())
                    + rules::estimate(p["assistant"].as_str().unwrap_or_default())
                    + 8
            })
            .sum();
        if rules::budget_raw(fixed_overhead_raw + slice_raw, None) <= soft {
            selected_take = take;
            break;
        }
    }

    pairs
        .get(pairs.len().saturating_sub(selected_take))
        .map(|p| n(p, "seq"))
        .unwrap_or(n(&data["current"], "seq"))
}
pub fn assemble(
    data: &Value,
    retrieval: &Value,
    mode: &str,
    plan: &Plan,
    calibration: Option<f64>,
) -> Result<Context> {
    let conv = &data["conv"];
    let persona = conv["persona"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("Alex");
    let settings = &conv["settings"]["context"];
    let compact = plan.controls["mobileCompact"] == true;
    let (minimum, maximum, preferred) = if compact {
        (0, 6, 6)
    } else {
        pair_limits(conv)
    };
    let (hard, soft) = effective_context_limits(
        conv,
        plan.capacity["contextWindow"].as_u64(),
        plan.body["max_tokens"].as_u64().unwrap_or(0),
        compact,
    );
    let target = settings["targetTokens"]
        .as_u64()
        .unwrap_or_else(|| ((soft as f64) * 0.87) as u64)
        .clamp(1, soft as u64) as usize;
    // The ladder below repeats up to ~10 times: everything it reads from `data`/`retrieval` is borrowed, not cloned.
    let pairs = array(&data["pairs"]);
    let current = &data["current"];
    let current_user = s(current, "userText");
    let continuation = mode == "continue"
        || mode == "regenerate"
            && current["priorParts"]
                .as_array()
                .is_some_and(|a| !a.is_empty());
    let scene_resolution = resolve_scene_presence(&data["scene"], &current_user, pairs, persona);
    let present = &scene_resolution.effective_present;
    let persona_key = rules::key(persona);
    let npc_count = present
        .iter()
        .filter(|name| rules::key(name) != persona_key)
        .count()
        .max(1);
    let available = &pairs[pairs.len().saturating_sub(maximum)..];
    let ladder = history_ladder(data, available, minimum, preferred, compact, settings);
    // global settings (character limit, dialogue × narration ratio, content text): same text as the former Node server
    let gs = &data["globalSettings"];
    let dialogue = gs["dialoguePct"].as_i64().unwrap_or(65).clamp(0, 100);
    static STYLE_EXAMPLES: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    let style_examples = STYLE_EXAMPLES.get_or_init(|| {
        serde_json::from_str(include_str!("style-examples.json"))
            .expect("bundled style examples must be valid JSON")
    });
    let style = style_examples
        .as_array()
        .unwrap()
        .iter()
        .find(|s| dialogue <= s["max"].as_i64().unwrap())
        .unwrap();
    let style_detail = style["detail"].as_str().unwrap();
    // 0% and 100% do not allow the mixed format: rules and reminder follow the same restriction as the example and the check.
    let narration = 100 - dialogue;
    let (format_rules, format_short) = match dialogue {
        0 => (
            "- Somente narração, ações e reações em terceira pessoa, entre *asteriscos*, em parágrafos curtos — nunca entre parênteses () nem chaves {}. Não escreva falas diretas nem blocos \"Nome: fala\".
- Sem listas, sem títulos, sem marcações extras, sem emojis de enfeite."
                .to_string(),
            "somente narração e reações entre *asteriscos* (nunca () ou {})".to_string(),
        ),
        100 => (
            "- Somente falas em texto claro, sempre com o nome do personagem: \"Nome: fala\". Não escreva narração, ações entre asteriscos nem rubricas entre parênteses () ou chaves {}.
- Sem listas, sem títulos, sem marcações extras, sem emojis de enfeite."
                .to_string(),
            "somente falas Nome: fala (sem () ou {})".to_string(),
        ),
        _ => (
            format!(
                "- Narração, ações, movimentos, expressões, reações e jeito da voz em terceira pessoa, sempre entre *asteriscos* em parágrafos próprios — NUNCA entre parênteses (), colchetes [] ou chaves {{}}. Evite rótulos repetitivos com a palavra \"tom\" (como \"tom divertido\", \"tom bravo\", \"em tom sério\"); descreva a voz e emoção de forma natural e variada na narração (ex.: *a voz embarga*, *voz animada*, *solta um riso curto*, *a voz sai baixa e tensa*).
- Falas puras em texto claro, sempre com o nome do personagem: \"Nome: fala\". Mantenha cada linha \"Nome: fala\" dedicada apenas ao que o personagem diz em voz alta — não insira blocos de *asteriscos* dentro da fala nem conte *asteriscos* como diálogo.
- Tudo entre *asteriscos* (ações, reações e nuances da voz) conta exclusivamente como narração ({narration}%), nunca como fala ({dialogue}%). O volume de palavras realmente ditas em \"Nome: fala\" (fora de *asteriscos*) deve cumprir integralmente os {dialogue}% configurados.
- Parágrafos de narração e falas podem se alternar livremente na mesma resposta. Sem listas, sem títulos, sem marcações extras, sem emojis de enfeite."
            ),
            format!(
                "formato *narração/reação* (conta nos {narration}%) / Nome: fala pura (conta nos {dialogue}%; sem *asteriscos* dentro da fala, nunca () ou {{}}; varie a voz sem repetir \"tom\")"
            ),
        ),
    };
    let bot_chars = gs["botChars"]
        .as_i64()
        .unwrap_or(rules::BOT_LIMIT as i64)
        .clamp(500, rules::BOT_LIMIT as i64);
    let content = gs["content"].as_str().unwrap_or_default().trim();
    let size_target = if rules::target_mode(gs) {
        let (minimum, stretch, hard) = rules::reply_bounds(gs);
        format!(
            "Tamanho alvo: em torno de {} unidades UTF-16 (faixa aceitável de {} a {}). É um alvo aproximado, não um teto: desenvolva a cena até concluí-la, sem enchimento nem recapitulação do que já aconteceu, terminando numa frase completa. Nunca passe de {} unidades.",
            thousands(bot_chars),
            thousands(minimum as i64),
            thousands(stretch as i64),
            thousands(hard as i64)
        )
    } else {
        format!(
            "Tamanho máximo: até {} unidades UTF-16. Responda menos quando a reação já estiver completa; não preencha o limite nem prolongue a cena para atingir um mínimo.",
            thousands(bot_chars)
        )
    };
    let turn_control = style_policy::turn_instruction_stable(gs);
    let token_hint = format!(
        "Orçamento visível estimado: ~{} tokens; conclua frases completas dentro do limite.",
        (bot_chars + 2) / 3
    );
    let size_target = format!("{size_target} {token_hint}");
    let content_block = if content.is_empty() {
        String::new()
    } else {
        format!(
            "\n\n[DIRETRIZES GLOBAIS DE PERSONALIZAÇÃO DO CHAT — prioridade em todas as cenas]\nCONTEÚDO E EXPLICITUDE (definido pelo usuário; vale para toda a história):\n{content}"
        )
    };
    let temp = gs["temperature"].as_f64().unwrap_or(0.8);
    let creativity_rule = if temp < 0.6 {
        "SEGUIMENTO NARRATIVO E CRIATIVIDADE: Mantenha fidelidade estrita ao rumo estabelecido da história, aos fatos consolidados e às reações esperadas dos personagens, priorizando coerência, consistência e continuidade sobre reviravoltas repentinas."
    } else if temp > 0.95 {
        "SEGUIMENTO NARRATIVO E CRIATIVIDADE: Explore maior liberdade narrativa e criatividade no desenvolvimento da cena, trazendo reviravoltas orgânicas, detalhes inesperados e iniciativas ricas dos personagens, mantendo a coerência do mundo."
    } else {
        "SEGUIMENTO NARRATIVO E CRIATIVIDADE: Equilibre fidelidade à continuidade da narrativa com criatividade espontânea nas reações e desdobramentos da cena."
    };
    let core = load_core_prompt_template()
        .replace("{{persona}}", persona)
        .replace("{{PERSONA}}", &persona.to_uppercase())
        .replace(
            "{{style_lead}}",
            if dialogue == 0 {
                "Use somente narração"
            } else if dialogue == 100 {
                "Use somente falas"
            } else if dialogue >= 50 {
                "Priorize as falas dos personagens, respeitando o controle de turnos"
            } else {
                "Priorize a narração, com falas pontuais"
            },
        )
        .replace("{{dialogue}}", &dialogue.to_string())
        .replace("{{narration}}", &(100 - dialogue).to_string())
        .replace("{{format_rules}}", &format_rules)
        .replace("{{format_example}}", style["example"].as_str().unwrap())
        .replace("{{style_detail}}", style_detail)
        .replace("{{creativity_rule}}", creativity_rule)
        .replace("{{size_target}}", &size_target)
        .replace("{{turn_control}}", &turn_control)
        .replace("{{limit}}", &thousands(rules::reply_bounds(gs).2 as i64))
        .replace("{{content_block}}", &content_block);
    let char_replacement = resolve_char_replacement(conv, data);
    let card = s(conv, "prompt")
        .replace("{{user}}", persona)
        .replace("{{char}}", &char_replacement);
    let notes = conv["personaProfile"]["description"]
        .as_str()
        .or(conv["settings"]["personaNotes"].as_str())
        .unwrap_or_default();
    let pov_matrix = build_pov_matrix(persona);
    let system = format!(
        "{core}\n\n[PERSONALIZAÇÃO DO PERSONAGEM E DO MUNDO — lei da história]\n{card}\n\n[PERSONA DO USUÁRIO]\nO usuário interpreta {persona}, controlado exclusivamente por ele.\n{notes}\n\n{pov_matrix}"
    );
    // Attribution appears once, before the current message. IDs and full evidence
    // remain available to the local attribution/review pipeline.
    let recent_sources = crate::provenance::sources(pairs);
    let provenance = crate::provenance::block(&current_user, &recent_sources);
    let where_to = if continuation {
        "continue exatamente de onde a resposta parou"
    } else {
        "tudo na mensagem acima já aconteceu como escrito: comece DEPOIS dela, sem reescrevê-la"
    };
    // Size, ratio, examples and turn pacing are already in the stable system prefix.
    let global_anchor = if !content.is_empty() {
        "; obedeça estritamente às diretrizes globais de personalização e à ficha"
    } else {
        "; obedeça à ficha de personalização"
    };
    let size_reminder = if rules::target_mode(gs) {
        let (_, _, hard) = rules::reply_bounds(gs);
        format!(
            "tamanho alvo ~{} car. (teto {})",
            thousands(bot_chars),
            thousands(hard as i64)
        )
    } else {
        format!("tamanho máximo até {} car.", thousands(bot_chars))
    };
    let monologue_limit = style_policy::effective_monologue_limit(gs, Some(npc_count));
    let monologue_reminder = if monologue_limit == 0 {
        String::new()
    } else {
        format!("; máx. {monologue_limit} car./fala seguida")
    };
    let ratio_reminder = match dialogue {
        0 => "0% falas / 100% narração (somente *asteriscos*)".to_string(),
        100 => "100% falas (somente \"Nome: fala\") / 0% narração".to_string(),
        _ => format!(
            "~{dialogue}% falas puras ditas em \"Nome: fala\" e ~{narration}% narração (tudo entre *asteriscos*, incluindo reações e jeito da voz, conta como narração)"
        ),
    };
    let pacing_reminder = match gs["turnPacing"].as_str() {
        Some("balanced") => "; reação + no máx. 1 acontecimento",
        Some("free") => "",
        _ => "; devolva a vez após reação curta",
    };
    let style_reminder = format!(
        "ESTILO E LIMITES OBRIGATÓRIOS: {size_reminder}; {ratio_reminder}{monologue_reminder}{pacing_reminder}"
    );
    let tail = format!(
        "[Lembrete: pt-BR; {format_short}; {style_reminder}; {where_to}; distinga fato ocorrido na cena do que foi apenas dito/hipotetizado/blefado em fala; não escreva nada por {persona}{global_anchor}; sem metagaming: personagens ausentes nos turnos anteriores NÃO sabem e NUNCA agem sobre o que foi dito ou ocorrido fora de sua presença (só passam a saber se forem expressamente informados em cena); desambiguação de posse e parentesco: siga a matriz de POV — pertences e familiares pertencem estritamente ao respectivo dono; use 'sua/seu' apenas ao falar com o dono, 'meu/minha' para si mesmo e nomes explícitos entre terceiros e na narração; sem recapitular nem parafrasear o que acabou de acontecer: avance a cena.]"
    );
    let mut pinned_ids = HashSet::new();
    let pinned = array(&data["pinned"])
        .iter()
        .filter(|m| unique_id(m, &mut pinned_ids))
        .take(12)
        .collect::<Vec<_>>();
    let (mut quota, mut secondary, mut timeline_mode, mut level, mut raw_cap) =
        (14usize, true, 0usize, 0usize, usize::MAX);
    let mut compression = Vec::<String>::new();
    loop {
        let take = ladder[level].min(available.len());
        let selected = &available[available.len() - take..];
        let summarized_history = !compact && take < minimum;
        let window = selected
            .first()
            .map(|p| n(p, "seq"))
            .unwrap_or(n(current, "seq"));
        let recent_floor_seq = available
            .get(available.len().saturating_sub(preferred.min(available.len())))
            .map(|p| n(p, "seq"))
            .unwrap_or(window);
        let cutoff_for_uncovered = window.min(recent_floor_seq);
        let all_uncovered = array(&data["unprocessed"])
            .iter()
            .filter(|p| n(p, "seq") < cutoff_for_uncovered)
            .collect::<Vec<&Value>>();
        let older_lag = data["sync"]["olderPending"]
            .as_u64()
            .map(|v| v as usize)
            .unwrap_or(all_uncovered.len())
            .max(all_uncovered.len());
        let uncovered = if older_lag <= MAX_INLINE_UNPROCESSED {
            all_uncovered
        } else {
            Vec::new()
        };
        let pending_omitted = older_lag.saturating_sub(uncovered.len());
        let mut knowledge_ids = pinned_ids.clone();
        let memories = array(&retrieval["candidates"])
            .iter()
            .filter(|m| n(m, "sourceSeq") < window)
            .filter(|m| m["type"] == "memory")
            .filter(|m| unique_id(m, &mut knowledge_ids))
            .take(quota)
            .collect::<Vec<&Value>>();
        let recalled_episodes = array(&retrieval["candidates"])
            .iter()
            .filter(|e| e["type"] == "episode" && n(e, "toSeq") < window)
            .filter(|e| e["score"].as_f64().unwrap_or(0.0) >= 0.35)
            .filter(|e| {
                !e["text"].as_str().unwrap_or_default().trim().is_empty()
                    || !e["content"].as_str().unwrap_or_default().trim().is_empty()
            })
            .take(3)
            .collect::<Vec<&Value>>();
        let recalled_ep_ids: HashSet<&str> = recalled_episodes
            .iter()
            .map(|e| id_of(e))
            .filter(|id| !id.is_empty())
            .collect();
        let mut knowledge = pinned.clone();
        // Keep user-pinned anchors first (dated pinned chronologically, then timeless world facts),
        // followed by all retrieved public+private memories sorted strictly oldest-to-newest.
        let chrono_key = |m: &&Value| {
            let seq = memory_seq(m);
            if seq > 0 { (0u8, seq) } else { (1u8, 0) }
        };
        knowledge.sort_by_key(chrono_key);
        let mut retrieved_knowledge = memories.clone();
        if secondary && !present.is_empty() {
            for m in array(&retrieval["privateMemories"])
                .iter()
                .filter(|m| n(m, "sourceSeq") < window)
                .filter(|m| unique_id(m, &mut knowledge_ids))
                .take(6)
            {
                retrieved_knowledge.push(m);
            }
        }
        retrieved_knowledge.sort_by_key(chrono_key);
        knowledge.extend(retrieved_knowledge);
        let mut live = Vec::new();
        let episodes = array(&data["episodes"])
            .iter()
            .filter(|e| n(e, "toSeq") < window)
            .collect::<Vec<&Value>>();
        let covered = episodes
            .iter()
            .flat_map(|e| array(&e["interactionIds"]).iter())
            .filter_map(Value::as_str)
            .collect::<HashSet<&str>>();
        let mut timeline = episodes
            .iter()
            .map(|e| TimelineEntry {
                id: Some(id_of(e)).filter(|id| !id.is_empty()),
                from_seq: n(e, "fromSeq"),
                to_seq: n(e, "toSeq"),
                text: e["summary"].as_str().unwrap_or_default(),
                is_episode: true,
                orig_idx: 0,
            })
            .collect::<Vec<_>>();
        timeline.extend(
            array(&data["notes"])
                .iter()
                .filter(|note| {
                    n(note, "seq") < window
                        && !covered.contains(note["interactionId"].as_str().unwrap_or_default())
                })
                .map(|note| TimelineEntry {
                    id: None,
                    from_seq: n(note, "seq"),
                    to_seq: n(note, "seq"),
                    text: note["summary"].as_str().unwrap_or_default(),
                    is_episode: false,
                    orig_idx: 0,
                }),
        );
        timeline.sort_by_key(|t| (t.from_seq, t.to_seq));
        for (idx, entry) in timeline.iter_mut().enumerate() {
            entry.orig_idx = idx;
        }
        let timeline_total = timeline.len();
        if !summarized_history {
            let max_items = match timeline_mode {
                0 => 32,
                1 => 24,
                _ => 14,
            };
            if timeline.len() > max_items {
                timeline = select_stratified_timeline(&timeline, max_items, &recalled_ep_ids);
            }
        }
        let timeline_kept_ids: HashSet<&str> = timeline.iter().filter_map(|e| e.id).collect();
        let recalled_kept_in_timeline = timeline
            .iter()
            .filter(|e| e.id.is_some_and(|id| recalled_ep_ids.contains(id)))
            .count();
        let timeline_clip = match timeline_mode {
            0 => None,
            1 => Some(380usize),
            _ => Some(260usize),
        };
        if !timeline.is_empty() {
            let mut tl_lines = Vec::with_capacity(timeline.len() + 4);
            let mut prev_entry: Option<&TimelineEntry<'_>> = None;
            for entry in &timeline {
                if let Some(prev) = prev_entry
                    && entry.orig_idx > prev.orig_idx + 1
                {
                    let omitted = entry.orig_idx - prev.orig_idx - 1;
                    if prev.to_seq > 0 && entry.from_seq > prev.to_seq + 1 {
                        tl_lines.push(format!(
                            "- [... {omitted} trechos intermediários omitidos: T{}–{} ...]",
                            prev.to_seq + 1,
                            entry.from_seq - 1
                        ));
                    } else {
                        tl_lines.push(format!(
                            "- [... {omitted} trechos intermediários omitidos ...]"
                        ));
                    }
                }
                let is_recalled = entry.id.is_some_and(|id| recalled_ep_ids.contains(id));
                let effective_clip = if summarized_history {
                    None
                } else if is_recalled {
                    match timeline_mode {
                        0 => None,
                        1 => Some(650usize),
                        _ => Some(380usize),
                    }
                } else {
                    timeline_clip
                };
                let clipped = match effective_clip {
                    Some(max_len) => clip_clean(entry.text, max_len),
                    None => entry.text,
                };
                let tag = turn_tag(entry.from_seq, entry.to_seq);
                tl_lines.push(format!("- {tag}{clipped}"));
                prev_entry = Some(entry);
            }
            live.push(format!("[LINHA DO TEMPO ANTERIOR]\n{}", tl_lines.join("\n")));
        }
        // Only surface recalled episodes in a separate block when they were genuinely omitted
        // from [LINHA DO TEMPO ANTERIOR] (never duplicate already-present middle episodes out of order).
        let mut surfaced_recalled_episodes: Vec<&Value> = recalled_episodes
            .iter()
            .copied()
            .filter(|e| {
                let eid = id_of(e);
                eid.is_empty() || !timeline_kept_ids.contains(eid)
            })
            .take(if secondary { 2 } else { 1 })
            .collect();
        surfaced_recalled_episodes.sort_by_key(|e| (n(e, "fromSeq"), n(e, "toSeq")));
        if !data["scene"].is_null() {
            if scene_resolution.transition_detected {
                let invalidation_clause = if !scene_resolution.invalidated_characters.is_empty() {
                    format!("; presença de ({}) na cena anterior foi invalidada", scene_resolution.invalidated_characters.join(", "))
                } else {
                    String::new()
                };
                live.push(format!(
                    "[CENA ATUAL — transição de cena detectada{invalidation_clause}]\n{}",
                    scene_view(&scene_resolution.effective_scene)
                ));
            } else {
                live.push(format!("[CENA ANTERIOR — referência possivelmente atrasada; transições recentes prevalecem]\n{}",scene_view(&data["scene"])));
            }
        }
        if !data["timeline"]["current"].is_null() {
            let t = &data["timeline"]["current"];
            // only what is needed (days, months, date and anchors); no boundaries/UUIDs
            live.push(format!(
                "[TEMPO NARRATIVO ANTERIOR — unidades independentes, sem converter meses em dias]\n{}",
                narrative_time(t)
            ));
        }
        if !provenance.is_empty() {
            live.push(provenance.clone());
        }
        let mut who = present
            .iter()
            .map(String::as_str)
            .collect::<Vec<&str>>();
        if !who.iter().any(|n| rules::key(n) == rules::key(persona)) {
            who.push(persona);
        }
        if !knowledge.is_empty() {
            let mut lines = vec!["[CONHECIMENTO POR PERSONAGEM — sem metagaming]".into()];
            for name in who {
                let name_key = rules::key(name);
                // Grouped by state (knows / believes / does NOT know): the label appears once per person,
                // not once per memory, without losing who knows what.
                let (mut knows, mut believes, mut unaware) = (Vec::new(), Vec::new(), Vec::new());
                for (i, m) in knowledge.iter().enumerate() {
                    let rows = m["knowledge"].as_array();
                    let k = rows
                        .into_iter()
                        .flatten()
                        .find(|k| {
                            let n = k.get("name").or_else(|| k.get("who")).and_then(Value::as_str).unwrap_or_default();
                            rules::key(n) == name_key
                        });
                    let kind = m["kind"].as_str().unwrap_or_default();
                    let subject = m["subject"].as_str().unwrap_or_default();
                    let has_source_turn = m.get("sourceSeq").and_then(Value::as_i64).is_some_and(|s| s > 0)
                        || m.get("sourceInteractionId").is_some();
                    let is_universal_world_fact = m["visibility"] == "public"
                        && !has_source_turn
                        && (kind == "WORLD_FACT" || rules::key(subject) == "mundo" || (kind == "fact" && rules::key(subject) == "mundo"));
                    let state = k.and_then(|k| k["state"].as_str()).unwrap_or(
                        if is_universal_world_fact {
                            "knows"
                        } else {
                            "unaware"
                        },
                    );
                    let item = format!(
                        "[M{}]{}",
                        i + 1,
                        k.and_then(|k| k["belief"].as_str())
                            .map(|b| format!(" ({b})"))
                            .unwrap_or_default()
                    );
                    match state {
                        "knows" => knows.push(item),
                        "believes" => believes.push(item),
                        _ => unaware.push(item),
                    }
                }
                let mut groups = Vec::new();
                for (label, items) in [
                    ("sabe", knows),
                    ("acredita (pode estar errado)", believes),
                    ("NÃO sabe e não pode agir sobre", unaware),
                ] {
                    if !items.is_empty() {
                        groups.push(format!("{label} {}", items.join(", ")));
                    }
                }
                lines.push(format!("{name}: {}", groups.join("; ")));
            }
            live.push(lines.join("\n"));
            live.push(format!(
                "[MEMÓRIAS RELEVANTES]\n{}",
                knowledge
                    .iter()
                    .enumerate()
                    .map(|(i, m)| {
                        let subject = s(m, "subject");
                        let content = disambiguate_memory_content(&subject, &s(m, "content"));
                        let mut meta = Vec::with_capacity(3);
                        if pinned_ids.contains(id_of(m)) {
                            meta.push("fixada".to_owned());
                        }
                        let kind = s(m, "kind");
                        if !kind.is_empty() {
                            meta.push(kind);
                        }
                        let seq = memory_seq(m);
                        if seq > 0 {
                            meta.push(format!("T{seq}"));
                        }
                        format!("[M{}] ({}) {}: {}", i + 1, meta.join(", "), subject, content)
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }
        let cast_entries: Vec<String> = array(&data["cast"])
            .iter()
            .filter(|c| {
                c["active"] != false
                    && c["kind"] != "user"
                    && rules::key(&s(c, "name")) != persona_key
                    && !s(c, "description").trim().is_empty()
                    && (c["source"] != "card" || c["confirmed"] == true)
            })
            .take(if secondary { 16 } else { 8 })
            .map(|c| {
                let aliases = text_list(&c["aliases"]);
                if aliases.is_empty() {
                    format!("- {}: {}", s(c, "name"), s(c, "description"))
                } else {
                    format!("- {} ({}): {}", s(c, "name"), aliases, s(c, "description"))
                }
            })
            .collect();
        if !cast_entries.is_empty() {
            live.push(format!(
                "[ELENCO CONHECIDO — identidades e papéis estabelecidos]\n{}",
                cast_entries.join("\n")
            ));
        }
        if !surfaced_recalled_episodes.is_empty() {
            live.push(format!(
                "[ARCOS ANTERIORES RELEVANTES]\n{}",
                surfaced_recalled_episodes
                    .iter()
                    .map(|e| {
                        let text = e["text"]
                            .as_str()
                            .filter(|t| !t.trim().is_empty())
                            .or_else(|| e["content"].as_str())
                            .unwrap_or_default()
                            .trim();
                        let clipped = if timeline_mode == 2 {
                            clip_clean(text, 380)
                        } else {
                            clip_clean(text, 650)
                        };
                        let tag = turn_tag(n(e, "fromSeq"), n(e, "toSeq"));
                        format!("- {tag}{clipped}")
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }
        let rels = array(&data["relationships"]);
        if !rels.is_empty() {
            let present_keys: HashSet<String> = present.iter().map(|p| rules::key(p)).collect();
            let mut active_rels = Vec::new();
            let mut other_rels = Vec::new();
            for r in rels {
                let ak = rules::key(&s(r, "a"));
                let bk = rules::key(&s(r, "b"));
                let touches_scene = present_keys.contains(&ak)
                    || present_keys.contains(&bk)
                    || ak == persona_key
                    || bk == persona_key;
                if touches_scene {
                    active_rels.push(r);
                } else if secondary {
                    other_rels.push(r);
                }
            }
            let rel_limit = if secondary { 16 } else { 8 };
            let chosen_rels: Vec<&Value> = active_rels
                .into_iter()
                .chain(other_rels)
                .take(rel_limit)
                .collect();
            if !chosen_rels.is_empty() {
                live.push(format!(
                    "[RELAÇÕES]\n{}",
                    chosen_rels
                        .iter()
                        .map(|r| {
                            let is_directed = r["directed"].as_bool().unwrap_or(false)
                                || r["direction"].as_str().is_some_and(|d| d == "a_to_b" || d == "forward" || d == "directed")
                                || r["kind"].as_str().is_some_and(|k| k == "kinship" || k == "directed");
                            let arrow = if is_directed { "→" } else { "↔" };
                            format!("{} {} {}: {}", s(r, "a"), arrow, s(r, "b"), s(r, "description"))
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                ));
            }
        }
        let threads = array(&data["threads"]);
        if !threads.is_empty() {
            let thread_limit = if secondary { 10 } else { 6 };
            let chosen_threads: Vec<&Value> = if threads.len() <= thread_limit {
                threads.iter().collect()
            } else {
                let anchor_old = 2usize.min(thread_limit / 3);
                let recent_count = thread_limit - anchor_old;
                threads[..anchor_old]
                    .iter()
                    .chain(threads[threads.len() - recent_count..].iter())
                    .collect()
            };
            live.push(format!(
                "[THREADS ABERTAS]\n{}",
                chosen_threads
                    .iter()
                    .map(|t| s(t, "text"))
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }
        let mut raw = raw_excerpts(array(&retrieval["raw"]), selected, &uncovered, window);
        if raw.len() > raw_cap {
            raw.truncate(raw_cap);
        }
        // Keep priority selection when capping, then sort chronologically (user before assistant on same turn).
        raw.sort_by_key(|r| {
            (
                memory_seq(r.source),
                if r.source["role"] == "user" { 0u8 } else { 1u8 },
                r.range.map(|(a, _)| a).unwrap_or(0),
            )
        });
        if !raw.is_empty() {
            live.push(format!(
                "[TRECHOS ORIGINAIS ANTIGOS CITADOS]\n{}",
                raw.iter()
                    .map(|r| {
                        let seq = memory_seq(r.source);
                        if seq > 0 {
                            format!("- [T{seq}] {}", r.text)
                        } else {
                            r.text.clone()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n")
            ));
        }
        let live = if live.is_empty() {
            String::new()
        } else {
            format!(
                "[CONTEXTO ATUAL DA HISTÓRIA — informação do narrador, não é fala de {persona}; use-o, não responda a ele; marcadores [T#] e T# indicam a ordem cronológica estrita dos turnos, do mais antigo ao mais recente]\n\n{}\n[FIM DO CONTEXTO]",
                live.join("\n\n")
            )
        };
        let mut messages = if plan.system_mode == "user_prefix" {
            vec![
                json!({"role":"user","content":format!("[INSTRUÇÕES DO SISTEMA — siga estritamente]\n{system}")}),
                json!({"role":"assistant","content":"Entendido. Seguirei estas instruções e o formato definido."}),
            ]
        } else {
            vec![json!({"role":"system","content":system})]
        };
        for pair in uncovered.iter().copied().chain(selected) {
            let present_val = if pair["present_entities"].is_array() {
                &pair["present_entities"]
            } else {
                &pair["present"]
            };
            let present_entities = array(present_val);
            let has_present = !present_entities.is_empty();
            let presence_tag = if has_present {
                let who = text_list(present_val);
                format!("[Presentes na cena: {who}]")
            } else {
                String::new()
            };

            if !pair["user"].is_null() {
                let user_text = s(pair, "user");
                let content = if has_present && !user_text.starts_with("[Presentes") {
                    if user_text.is_empty() {
                        presence_tag
                    } else {
                        format!("{presence_tag}\n{user_text}")
                    }
                } else {
                    user_text.to_string()
                };
                messages.push(json!({"role":"user","content":content}));
            } else if has_present {
                messages.push(json!({"role":"user","content":presence_tag}));
            }
            if pair["assistant"].as_str().is_some_and(|s| !s.is_empty()) {
                messages.push(json!({"role":"assistant","content":pair["assistant"]}));
            }
        }
        if !current_user.is_empty() {
            messages.push(json!({"role":"user","content":current_user}));
        }
        if continuation {
            let parts = array(&current["priorParts"]);
            if !parts.is_empty() {
                messages.push(json!({"role":"assistant","content":parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n")}));
            }
            messages.push(json!({"role":"user","content":CONTINUE}));
        }
        let head = if live.is_empty() {
            String::new()
        } else {
            format!("{live}\n\n")
        };
        if let Some(last) = messages.last_mut().filter(|m| m["role"] == "user") {
            last["content"] = json!(format!("{head}{}\n\n{tail}", s(last, "content")));
        } else {
            messages.push(json!({"role":"user","content":format!("{head}{tail}")}));
        }
        let mut merged = Vec::<Value>::new();
        for message in messages {
            if let Some(last) = merged
                .last_mut()
                .filter(|m| m["role"] == message["role"] && m["role"] != "system")
            {
                last["content"] = json!(format!(
                    "{}\n\n{}",
                    s(last, "content"),
                    s(&message, "content")
                ));
            } else {
                merged.push(message);
            }
        }
        let raw_estimate = rules::estimate_messages(&merged);
        let total = rules::budget_raw(raw_estimate, calibration);
        if total > target && timeline_mode == 0 {
            timeline_mode = 1;
            compression.push("linha do tempo condensada".into());
            continue;
        }
        if total > target && total <= soft && timeline_mode == 1 {
            timeline_mode = 2;
            compression.push("linha do tempo reduzida".into());
            continue;
        }
        if total > soft
            && let Some(next_level) = ((level + 1)..ladder.len())
                .find(|&idx| ladder[idx].min(available.len()) < take)
        {
            level = next_level;
            let next_take = ladder[level].min(available.len());
            if next_take < minimum {
                compression.push(format!(
                    "histórico resumido por episódios verificados; {} pares recentes",
                    next_take
                ));
            } else {
                compression.push(format!(
                    "histórico recente reduzido para {} pares",
                    next_take
                ));
            }
            continue;
        }
        if total > soft {
            if timeline_mode < 2 {
                timeline_mode = 2;
                compression.push("linha do tempo reduzida".into());
                continue;
            }
            if secondary {
                secondary = false;
                raw_cap = 2;
                compression.push("informações secundárias removidas".into());
                continue;
            }
            if quota > 10 {
                quota = 10;
                compression.push("recuperação reduzida para 10 memórias".into());
                continue;
            }
            if quota > 6 {
                quota = 6;
                compression.push("recuperação reduzida para 6 memórias".into());
                continue;
            }
            if quota > 4 {
                quota = 4;
                compression.push("recuperação reduzida para 4 memórias".into());
                continue;
            }
            if quota > 3 {
                quota = 3;
                compression.push("recuperação reduzida para 3 memórias".into());
                continue;
            }
            if raw_cap > 0 && !raw.is_empty() && total > hard {
                raw_cap = 0;
                continue;
            }
        }
        let report = json!({"tokens":{"total":total,"system":rules::budget(&system,calibration),"live":rules::budget(&live,calibration),"history":total.saturating_sub(rules::budget(&system,calibration)+rules::budget(&live,calibration)),"method":if calibration.is_some(){"calibrated_estimate"}else{"estimated"},"calibrated":calibration.is_some()},"limits":{"target":target,"soft":soft,"hard":hard},"pairsIncluded":take,"pairsAvailable":data["totalPairs"],"memoriesIncluded":memories.iter().map(|m|m["id"].clone()).collect::<Vec<_>>(),"episodesIncluded":episodes.iter().map(|e|e["id"].clone()).collect::<Vec<_>>(),"episodesRecalled":recalled_kept_in_timeline + surfaced_recalled_episodes.len(),"timelineItems":timeline_total,"timelineRendered":timeline.len(),"pinnedIncluded":pinned.len(),"rawIncluded":raw.len(),"compression":compression,"pendingTurnsPreserved":uncovered.len(),"pendingTurnsOmitted":pending_omitted,"retrievalMethod":retrieval["method"].as_str().unwrap_or("none"),"embeddingModel":retrieval["embeddingModel"],"sync":data["sync"]});
        let reserve = plan.body["max_tokens"].as_u64().unwrap_or(0) as usize;
        let capacity = plan.capacity["contextWindow"].as_u64().unwrap_or(128000) as usize;
        // Heuristic budgets describe the prompt; the provider enforces its actual window.
        let mut report = report;
        report["overHardLimit"] = json!(total > hard);
        report["overCapacity"] = json!(total.saturating_add(reserve) > capacity);
        report["exceededEstimatedBudget"] = json!(report["overHardLimit"] == true || report["overCapacity"] == true);
        report["limits"]["capacity"] = json!(capacity);
        report["limits"]["responseReserve"] = json!(reserve);
        return Ok(Context {
            messages: merged,
            report,
            raw_estimate,
            selected_history_len: take,
        });
    }
}

/// Items of a JSON array (empty when absent or not an array), borrowed.
fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

#[derive(Clone, Copy)]
struct TimelineEntry<'a> {
    id: Option<&'a str>,
    from_seq: i64,
    to_seq: i64,
    text: &'a str,
    is_episode: bool,
    orig_idx: usize,
}

fn memory_seq(m: &Value) -> i64 {
    m["sourceSeq"]
        .as_i64()
        .or_else(|| m["seq"].as_i64())
        .unwrap_or(0)
        .max(0)
}

fn turn_tag(from_seq: i64, to_seq: i64) -> String {
    if from_seq > 0 && to_seq > from_seq {
        format!("[T{from_seq}–{to_seq}] ")
    } else if from_seq > 0 {
        format!("[T{from_seq}] ")
    } else if to_seq > 0 {
        format!("[T{to_seq}] ")
    } else {
        String::new()
    }
}

/// Clips text cleanly to `max_units` UTF-16 units without cutting mid-sentence when possible.
fn clip_clean(text: &str, max_units: usize) -> &str {
    if rules::utf16_len(text) <= max_units {
        return text;
    }
    let clipped = rules::clip(text, max_units);
    rules::trim_to_sentence(clipped)
}

/// Stratified timeline selector that never drops the entire middle into a vacuum:
/// preserves the opening anchor, query-recalled middle episodes, a bounded recent tail
/// (so trailing single-turn notes cannot starve episodes), and evenly spaced middle entries.
fn select_stratified_timeline<'a>(
    timeline: &[TimelineEntry<'a>],
    max_items: usize,
    recalled_ep_ids: &HashSet<&str>,
) -> Vec<TimelineEntry<'a>> {
    if timeline.len() <= max_items || max_items == 0 {
        return timeline.to_vec();
    }
    let len = timeline.len();
    let mut keep = vec![false; len];
    let mut kept = 0usize;

    // 1. Opening anchor (first entry)
    keep[0] = true;
    kept += 1;

    // 2. Query-recalled episodes (so relevant middle arcs are never evicted)
    for (i, entry) in timeline.iter().enumerate() {
        if kept >= max_items {
            break;
        }
        if !keep[i] && entry.id.is_some_and(|id| recalled_ep_ids.contains(id)) {
            keep[i] = true;
            kept += 1;
        }
    }

    // 3. Recent tail right before the active window, bounded so trailing notes cannot swallow the middle
    let tail_budget = ((max_items * 2) / 5).max(4).min(max_items.saturating_sub(kept));
    let mut tail_taken = 0usize;
    let mut notes_in_tail = 0usize;
    let max_tail_notes = (tail_budget / 2).max(3);
    for i in (1..len).rev() {
        if tail_taken >= tail_budget || kept >= max_items {
            break;
        }
        if keep[i] {
            continue;
        }
        if !timeline[i].is_episode && notes_in_tail >= max_tail_notes {
            continue;
        }
        keep[i] = true;
        kept += 1;
        tail_taken += 1;
        if !timeline[i].is_episode {
            notes_in_tail += 1;
        }
    }

    // 4. Evenly spaced middle coverage across the entire interior (prioritizing multi-turn episodes over single notes)
    let mid_budget = max_items.saturating_sub(kept);
    if mid_budget > 0 {
        let ep_candidates: Vec<usize> = (1..len)
            .filter(|&i| !keep[i] && timeline[i].is_episode)
            .collect();
        let note_candidates: Vec<usize> = (1..len)
            .filter(|&i| !keep[i] && !timeline[i].is_episode)
            .collect();
        let mut pick_spaced = |candidates: &[usize], budget: usize| -> usize {
            if candidates.is_empty() || budget == 0 {
                return 0;
            }
            if candidates.len() <= budget {
                for &idx in candidates {
                    keep[idx] = true;
                }
                return candidates.len();
            }
            if budget == 1 {
                keep[candidates[candidates.len() / 2]] = true;
                return 1;
            }
            let mut added = 0usize;
            for k in 0..budget {
                let pos = (k * (candidates.len() - 1)) / (budget - 1);
                let idx = candidates[pos];
                if !keep[idx] {
                    keep[idx] = true;
                    added += 1;
                }
            }
            added
        };
        let used = pick_spaced(&ep_candidates, mid_budget);
        let rem = mid_budget.saturating_sub(used);
        if rem > 0 {
            pick_spaced(&note_candidates, rem);
        }
    }

    timeline
        .iter()
        .enumerate()
        .filter(|(i, _)| keep[*i])
        .map(|(_, e)| *e)
        .collect()
}
/// `id` as text (empty when absent), the way `s(m, "id")` reads it, without allocating.
fn id_of(m: &Value) -> &str {
    m["id"].as_str().unwrap_or_default()
}

fn unique_id<'a>(m: &'a Value, seen: &mut HashSet<&'a str>) -> bool {
    let id = id_of(m);
    id.is_empty() || seen.insert(id)
}

struct RawExcerpt<'a> {
    source: &'a Value,
    range: Option<(usize, usize)>,
    text: String,
}

fn raw_excerpts<'a>(
    raw: &'a [Value],
    selected: &[Value],
    pending: &[&Value],
    window: i64,
) -> Vec<RawExcerpt<'a>> {
    let mut interactions = HashSet::new();
    let mut sources = HashSet::new();
    for pair in pending.iter().copied().chain(selected) {
        if !id_of(pair).is_empty() {
            interactions.insert(id_of(pair));
            sources.insert(id_of(pair)); // The user source is the interaction itself.
        }
        sources.extend(
            array(&pair["sources"])
                .iter()
                .map(id_of)
                .filter(|id| !id.is_empty()),
        );
        sources.extend(array(&pair["versions"]).iter().filter_map(Value::as_str));
    }
    let mut out: Vec<RawExcerpt<'a>> = Vec::new();
    for r in raw {
        if r["sourceSeq"]
            .as_i64()
            .or(r["seq"].as_i64())
            .is_some_and(|seq| seq >= window)
            || ["sourceInteractionId", "interactionId"]
                .iter()
                .any(|key| r[key].as_str().is_some_and(|id| interactions.contains(id)))
            || r["sourceId"]
                .as_str()
                .is_some_and(|id| sources.contains(id))
        {
            continue;
        }
        let text = s(r, "text");
        if text.is_empty() {
            continue;
        }
        let range = r["start"]
            .as_u64()
            .zip(r["end"].as_u64())
            .and_then(|(a, b)| {
                let (a, b) = (usize::try_from(a).ok()?, usize::try_from(b).ok()?);
                (b.checked_sub(a)? == rules::utf16_len(&text)).then_some((a, b))
            });
        out.push(RawExcerpt {
            source: r,
            range,
            text,
        });
    }
    // Retrieval order is priority order. A merged interval keeps its first slot;
    // repeated passes also join a third chunk bridging two earlier intervals.
    let mut i = 0;
    while i < out.len() {
        let mut j = i + 1;
        while j < out.len() {
            if let Some((range, text)) = merge_raw(&out[i], &out[j]) {
                out[i].range = Some(range);
                out[i].text = text;
                out.remove(j);
                j = i + 1;
            } else {
                j += 1;
            }
        }
        i += 1;
    }
    out
}

fn merge_raw(a: &RawExcerpt<'_>, b: &RawExcerpt<'_>) -> Option<((usize, usize), String)> {
    let source = a.source["sourceId"].as_str().filter(|s| !s.is_empty())?;
    let role = a.source["role"].as_str().filter(|s| !s.is_empty())?;
    if b.source["sourceId"] != source
        || b.source["role"] != role
        || a.source["canonicalSpeaker"] != b.source["canonicalSpeaker"]
    {
        return None;
    }
    let (mut left, mut right) = (a, b);
    let ((mut start, mut end), (mut other_start, mut other_end)) = (a.range?, b.range?);
    if other_start < start {
        std::mem::swap(&mut left, &mut right);
        std::mem::swap(&mut start, &mut other_start);
        std::mem::swap(&mut end, &mut other_end);
    }
    let overlap_end = end.min(other_end);
    if other_start >= overlap_end {
        return None;
    }
    // suffix rejects offsets in the middle of a UTF-16 surrogate pair.
    let overlap = rules::suffix(&left.text, other_start - start)?;
    let tail = rules::suffix(&left.text, overlap_end - start)?;
    let other_tail = rules::suffix(&right.text, overlap_end - other_start)?;
    if overlap[..overlap.len() - tail.len()] != right.text[..right.text.len() - other_tail.len()] {
        return None;
    }
    let mut text = left.text.clone();
    if other_end > end {
        text.push_str(rules::suffix(&right.text, end - other_start)?);
    }
    Some(((start, end.max(other_end)), text))
}

/// A smaller window is eligible only if every omitted pair has a nonempty,
/// already consolidated episode on this branch, with no still-pending turn.
fn summarized_before(data: &Value, pairs: &[Value], take: usize) -> bool {
    if pairs.len() <= take {
        return false;
    }
    let split = pairs.len() - take;
    let window = n(&pairs[split], "seq");
    let covered = array(&data["episodes"])
        .iter()
        .filter(|e| {
            n(e, "toSeq") < window && e["summary"].as_str().is_some_and(|s| !s.trim().is_empty())
        })
        .flat_map(|e| array(&e["interactionIds"]).iter().filter_map(Value::as_str))
        .collect::<HashSet<_>>();
    let pending = array(&data["unprocessed"])
        .iter()
        .map(id_of)
        .collect::<HashSet<_>>();
    pairs[..split]
        .iter()
        .all(|p| !id_of(p).is_empty() && covered.contains(id_of(p)) && !pending.contains(id_of(p)))
}

fn text_list(v: &Value) -> String {
    array(v)
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Prompt-only view; serialized state and all internal references stay unchanged.
fn scene_view(scene: &Value) -> String {
    let mut lines = Vec::new();
    for (key, label) in [
        ("location", "Local"),
        ("time", "Momento"),
        ("mood", "Clima"),
    ] {
        if let Some(text) = scene[key].as_str().filter(|s| !s.is_empty()) {
            lines.push(format!("{label}: {text}"));
        }
    }
    for (key, label) in [("present", "Presentes"), ("objects", "Objetos")] {
        let text = text_list(&scene[key]);
        if !text.is_empty() {
            lines.push(format!("{label}: {text}"));
        }
    }
    for c in array(&scene["characters"]) {
        let mut facts = Vec::new();
        for (key, label) in [("location", "local"), ("position", "posição")] {
            if let Some(text) = c[key].as_str().filter(|s| !s.is_empty()) {
                facts.push(format!("{label}: {text}"));
            }
        }
        let holding = text_list(&c["holding"]);
        if !holding.is_empty() {
            facts.push(format!("segura: {holding}"));
        }
        let possessions = text_list(
            if c.get("possessions").is_some() {
                &c["possessions"]
            } else {
                &c["inventory"]
            },
        );
        if !possessions.is_empty() {
            facts.push(format!("pertences: {possessions}"));
        }
        if !facts.is_empty() {
            lines.push(format!("{} — {}", s(c, "name"), facts.join("; ")));
        }
    }
    lines.join("\n")
}

fn narrative_time(time: &Value) -> String {
    let mut lines = vec![format!(
        "Decorridos: {} dias e {} meses (contagens independentes).",
        n(time, "days"),
        n(time, "months")
    )];
    if let Some(date) = time["date"].as_str() {
        lines.push(format!("Data: {date}"));
    }
    for anchor in array(&time["anchors"]) {
        let evidence = s(anchor, "evidence");
        let days = anchor["elapsedDays"]
            .as_i64()
            .or(anchor["days"].as_i64())
            .unwrap_or(0);
        let months = anchor["elapsedMonths"]
            .as_i64()
            .or(anchor["months"].as_i64())
            .unwrap_or(0);
        lines.push(format!(
            "Âncora: {evidence}; intervalo atual: {days} dias e {months} meses (independentes)."
        ));
    }
    lines.join("\n")
}

/// 8000 -> "8.000" (pt-BR thousands separator).
fn thousands(n: i64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Builds the 4-level Point-of-View (POV) matrix for narrative perspective and entity possession disambiguation.
pub fn build_pov_matrix(persona: &str) -> String {
    format!(
r#"[MATRIZ DE PONTO DE VISTA (POV) E DESAMBIGUAÇÃO DE POSSE — LEI DE PERSPECTIVA]
1. NÍVEL 1 — NARRAÇÃO E AÇÕES (3ª Pessoa; dono explícito quando ambíguo):
   - Se ambíguo, nomeie o dono ("a mãe de {persona}", "o carro de Lia"). Quando óbvio pela frase, escreva com naturalidade. Não repita o nome do dono a cada menção.
2. NÍVEL 2 — PERSONAGEM FALANDO COM {persona} (2ª Pessoa Direta):
   - Bens/família de {persona}: 2ª pessoa ("você", "seu/sua"). Bens/família do próprio falante: 1ª pessoa ("meu/minha"). Terceiros: 3ª pessoa nominativa ("a irmã de Carlos").
3. NÍVEL 3 — DIÁLOGO ENTRE PERSONAGENS (NPC falando com outro NPC / Dinâmica Coral):
   - Ao mencionar {persona} ou bens/família de {persona} a outro NPC: use 3ª pessoa nominativa ("a mãe de {persona}"). É TERMINANTEMENTE PROIBIDO usar "sua mãe" com outro NPC para se referir à família de {persona}. Bens/família do NPC ouvinte: "seu/sua"; do próprio falante: "meu/minha".
4. NÍVEL 4 — AUTORREFERÊNCIA DO FALANTE (1ª Pessoa do Personagem):
   - Cada personagem usa "eu/meu/minha" exclusivamente para si; {persona} é o único dono da 1ª pessoa do jogador."#
    )
}

/// Disambiguates and normalizes 1st person possessive pronouns in memory content
/// into 3rd person nominative forms anchored to the subject entity.
pub fn disambiguate_memory_content(subject: &str, content: &str) -> String {
    let trimmed = content.trim();
    if subject.is_empty() || subject.eq_ignore_ascii_case("mundo") {
        return trimmed.to_string();
    }

    const PREFIXES: &[(&str, &str, &str)] = &[
        ("minha mãe ", "minha mae ", "A mãe de"),
        ("meu pai ", "meu pai ", "O pai de"),
        ("meu irmão ", "meu irmao ", "O irmão de"),
        ("minha irmã ", "minha irma ", "A irmã de"),
        ("minha família ", "minha familia ", "A família de"),
    ];

    for (with_acc, without_acc, prefix_out) in PREFIXES {
        if let Some(rest) = strip_prefix_ci(trimmed, with_acc)
            .or_else(|| strip_prefix_ci(trimmed, without_acc))
        {
            return format!("{prefix_out} {subject} {rest}");
        }
    }

    if let Some(rest) = strip_prefix_ci(trimmed, "meu ") {
        if let Some((first_word, after)) = rest.split_once(' ') {
            return format!("O {first_word} de {subject} {after}");
        } else {
            return format!("O {rest} de {subject}");
        }
    }

    if let Some(rest) = strip_prefix_ci(trimmed, "minha ") {
        if let Some((first_word, after)) = rest.split_once(' ') {
            return format!("A {first_word} de {subject} {after}");
        } else {
            return format!("A {rest} de {subject}");
        }
    }

    trimmed.to_string()
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let lower_text = text.to_lowercase();
    let lower_prefix = prefix.to_lowercase();
    if lower_text.starts_with(&lower_prefix) {
        let char_count = prefix.chars().count();
        let mut indices = text.char_indices();
        let split_byte = indices.nth(char_count).map(|(i, _)| i).unwrap_or(text.len());
        Some(&text[split_byte..])
    } else {
        None
    }
}

/// Resolves the non-destructive replacement for `{{char}}` in character cards.
/// If a character name is found in the conversation metadata or cast, it is used;
/// otherwise, a singular contextual descriptor ("o personagem") is used instead of
/// the destructive "o narrador e os personagens" which corrupts single-character card definitions.
pub fn resolve_char_replacement(conv: &Value, data: &Value) -> String {
    if let Some(name) = conv["characterName"].as_str().filter(|s| !s.trim().is_empty()) {
        return name.trim().to_owned();
    }
    if let Some(name) = conv["settings"]["characterName"].as_str().filter(|s| !s.trim().is_empty()) {
        return name.trim().to_owned();
    }
    if let Some(name) = conv["character"].as_str().filter(|s| !s.trim().is_empty()) {
        return name.trim().to_owned();
    }
    if let Some(cast) = data["cast"].as_array() {
        for entry in cast {
            let kind = entry["kind"].as_str().unwrap_or_default();
            if kind == "main" || kind == "character" || kind == "npc" {
                if let Some(name) = entry["name"].as_str().filter(|s| !s.trim().is_empty()) {
                    return name.trim().to_owned();
                }
            }
        }
    }
    if let Some(name) = conv["name"].as_str().filter(|s| !s.trim().is_empty()) {
        let trimmed = name.trim();
        let lower = trimmed.to_lowercase();
        if !lower.starts_with("chat") && !lower.starts_with("conversa") && !lower.starts_with("nova ") && lower != "novo chat" {
            return trimmed.to_owned();
        }
    }
    "o personagem".to_owned()
}

#[cfg(test)]
mod core_prompt_tests {
    use super::*;

    #[test]
    fn runtime_core_prompt_overrides_embedded_example_without_compiling_personal_file() {
        let dir = tempfile::tempdir().unwrap();
        // Without DATA_DIR/core-prompt.txt, falls back to compiled generic example.
        let fallback = core_prompt_template_from_dir(Some(dir.path()));
        assert_eq!(fallback, DEFAULT_CORE_PROMPT);
        assert!(fallback.contains("[REGRAS DA CENA]"));
        assert!(fallback.contains("Fato ocorrido vs. apenas dito"));

        // With DATA_DIR/core-prompt.txt, loads user override live at runtime.
        std::fs::write(
            dir.path().join("core-prompt.txt"),
            "\u{feff}[CUSTOM RUNTIME CORE]\nPersona={{persona}}\n",
        )
        .unwrap();
        let loaded = core_prompt_template_from_dir(Some(dir.path()));
        assert_eq!(loaded, "[CUSTOM RUNTIME CORE]\nPersona={{persona}}");

        // Blank override safely falls back to generic example.
        std::fs::write(dir.path().join("core-prompt.txt"), "   \n  ").unwrap();
        assert_eq!(core_prompt_template_from_dir(Some(dir.path())), DEFAULT_CORE_PROMPT);

        // Source code never embeds personal core-prompt.txt at compile time.
        let ctx_src = include_str!("context.rs");
        assert!(!ctx_src.contains("include_str!(\"core-prompt.txt\")"));
    }

    #[test]
    fn reactions_and_actions_use_asterisks_never_parentheses_or_braces() {
        let examples_raw = include_str!("style-examples.json");
        assert!(
            !examples_raw.contains("(Tom divertido)"),
            "style-examples.json must not teach parenthetical tone/reaction tags"
        );
        let examples: Value = serde_json::from_str(examples_raw).unwrap();
        let mixed = examples
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["max"] == 79)
            .unwrap()["example"]
            .as_str()
            .unwrap();
        assert!(
            mixed.contains("*Nora solta um riso curto"),
            "default mixed style example should demonstrate reactions in their own *asterisk* narration paragraph"
        );
        for line in mixed.lines().map(str::trim).filter(|l| l.starts_with("Mira:") || l.starts_with("Nora:")) {
            assert!(
                !line.contains('*'),
                "dialogue lines in style-examples.json must contain pure speech without inline *asterisks*: {line}"
            );
        }
        let assessed = style_policy::assess(mixed, 1000, 65.0);
        assert_eq!(
            assessed["ratioOk"], true,
            "mixed example must match ~65% pure dialogue ratio: {assessed}"
        );
        assert!(
            !DEFAULT_CORE_PROMPT.contains("indicações de tom"),
            "core prompt should refer to reações/ações in *asteriscos*, not parenthetical tone tags"
        );

        let data = json!({
            "conversation": {
                "id": "c-fmt",
                "name": "Observatório",
                "persona": "Clara",
                "prompt": "Cena de teste.",
                "settings": {}
            },
            "globalSettings": {
                "dialoguePct": 65,
                "botChars": 2500,
                "lengthMode": "maximum",
                "turnPacing": "interactive"
            },
            "pairs": [],
            "current": { "seq": 1, "userText": "Olá." },
            "pinned": [],
            "memories": [],
            "episodes": [],
            "scene": {},
            "cast": []
        });
        let plan = Plan {
            body: json!({ "max_tokens": 2048 }),
            controls: json!({}),
            capacity: json!({ "contextWindow": 32000 }),
            system_mode: "system".into(),
        };
        let ctx = assemble(&data, &json!({}), "send", &plan, None).unwrap();
        let sys = ctx.messages[0]["content"].as_str().unwrap_or_default();
        assert!(sys.contains("sempre entre *asteriscos* em parágrafos próprios"));
        assert!(sys.contains("NUNCA entre parênteses ()"));
        assert!(sys.contains("Evite rótulos repetitivos com a palavra \"tom\""));
        assert!(sys.contains("conta exclusivamente como narração (35%), nunca como fala (65%)"));
        assert!(sys.contains("não insira blocos de *asteriscos* dentro da fala"));
        assert!(!sys.contains("Indicação de tom é opcional, entre parênteses"));
        let last_user = ctx
            .messages
            .iter()
            .rev()
            .find(|m| m["role"] == "user")
            .and_then(|m| m["content"].as_str())
            .unwrap_or_default();
        assert!(last_user.contains("conta nos 35%"));
        assert!(last_user.contains("conta nos 65%; sem *asteriscos* dentro da fala"));
        assert!(last_user.contains("tudo entre *asteriscos*, incluindo reações e jeito da voz, conta como narração"));
    }
}
