use crate::{Error, Result, s};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{LazyLock, RwLock},
};

/// Version of the preset definitions; every generation records it.
pub const PRESET_VERSION: u32 = 16;
// Keep historical request contracts for existing chats, but do not offer these narrative models.
const HIDDEN_NARRATIVE_PRESETS: &[&str] = &[
    "minimax-m31",
    "nemotron-35",
    "muse-spark-13",
    "kimi-k3",
    "step-5-preview",
];
/// Retired presets: old conversations that use them still open and generate with the current default preset.
const RETIRED_PRESETS: &[&str] = &[
    "space-bunny",
    "gpt-6-2-sol",
    "deepseek-v41-flash",
    "claude-opus-5-5",
    "claude-sonnet-5-5",
    "gemini-4-argon-medium",
    "gemini-4-hydrogen",
    "glm-52",
];
/// Routes that must not be exposed or selected (except explicit `antigravity:` routes configured from CLI).
const RETIRED_ROUTE_MARKS: &[&str] = &[
    "space-bunny",
    "nvidia/z-ai/glm-5.2",
    "gpt-6.2-sol",
    "gpt-sol-6.2",
    "deepseek",
    "claude-opus",
    "claude-sonnet",
    "gemini-4-argon",
    "gemini-4-hydrogen",
    "glm-5",
];
fn is_retired_route(route: &str) -> bool {
    let lower = route.trim().to_ascii_lowercase();
    if lower.starts_with("antigravity:") {
        return false;
    }
    if RETIRED_ROUTE_MARKS.iter().any(|m| lower.contains(m)) {
        return true;
    }
    matches!(lower.as_str(), "deepseek" | "opus" | "sonnet" | "argon" | "hydrogen" | "glm")
        || lower.ends_with("/opus")
        || lower.ends_with("/sonnet")
        || lower.ends_with("/argon")
        || lower.ends_with("/hydrogen")
        || lower.ends_with("/glm")
        || lower.contains("/argon-")
        || lower.contains("/hydrogen-")
}
pub fn narrative_route_visible(route: &str) -> bool {
    let lower = route.to_lowercase();
    if lower.starts_with("antigravity:") {
        return true;
    }
    !["minimax", "nemotron", "muse", "kimi-k3", "step-5-preview"]
        .iter()
        .any(|mark| lower.contains(mark))
        && !is_retired_route(&lower)
}
pub fn selectable_route(route: &str) -> bool {
    !route.trim().is_empty()
        && route.len() <= 512
        && !route.chars().any(char::is_control)
        && !is_retired_route(route)
}
static BASE_PRESETS: LazyLock<Vec<Value>> =
    LazyLock::new(|| serde_json::from_str(include_str!("presets.json")).unwrap());
static RUNTIME_PRESETS: RwLock<Option<Vec<Value>>> = RwLock::new(None);

fn active_presets() -> Vec<Value> {
    if let Ok(guard) = RUNTIME_PRESETS.read()
        && let Some(custom) = guard.as_ref()
    {
        return custom.clone();
    }
    BASE_PRESETS.clone()
}

fn compile_matchers(presets: &[Value]) -> Vec<(String, Vec<regex::Regex>, Vec<regex::Regex>)> {
    let compile = |v: &Value| -> Vec<regex::Regex> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p.as_str())
            .filter_map(|p| regex::Regex::new(p).ok())
            .collect()
    };
    presets
        .iter()
        .filter(|p| p["match"].is_array())
        .map(|p| (s(p, "id"), compile(&p["match"]), compile(&p["exclude"])))
        .collect()
}

/// Converts a user-configured Antigravity CLI entry from `DATA_DIR/antigravity-models.json`
/// into a full preset object compatible with `presets.json`.
pub fn build_antigravity_preset_value(entry: &Value) -> Option<Value> {
    let model_id = entry["modelId"]
        .as_str()
        .or_else(|| entry["routeId"].as_str().and_then(|r| r.strip_prefix("antigravity:")))
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let id = entry["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(model_id);
    let route_id = format!("antigravity:{model_id}");
    let label = entry["label"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(model_id);
    let efforts: Vec<String> = entry["efforts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(|s| s.trim().to_ascii_lowercase()))
        .filter(|e| matches!(e.as_str(), "low" | "medium" | "high" | "xhigh"))
        .collect();
    let default_effort = if efforts.is_empty() {
        Value::Null
    } else {
        entry["defaultEffort"]
            .as_str()
            .map(|e| e.trim().to_ascii_lowercase())
            .filter(|e| efforts.iter().any(|x| x == e))
            .map(|e| json!(e))
            .unwrap_or_else(|| json!(efforts[0]))
    };
    let thinking_can_disable = entry["thinkingCanDisable"]
        .as_bool()
        .unwrap_or(!efforts.is_empty());
    let thinking_default = entry["thinkingDefault"]
        .as_bool()
        .unwrap_or(!efforts.is_empty());
    let thinking = if efforts.is_empty() && !thinking_can_disable {
        "none"
    } else {
        "level"
    };
    let family = if model_id.to_ascii_lowercase().contains("claude") {
        "claude"
    } else {
        "gemini"
    };
    let escaped_model = regex::escape(&model_id.to_ascii_lowercase());
    let escaped_route = regex::escape(&route_id.to_ascii_lowercase());
    let mut patterns = vec![format!("^{escaped_route}$"), format!("^{escaped_model}$")];
    if id == "gemini-helium" {
        patterns = vec![
            "^antigravity:gemini-?(?:4-)?helium(?:[^0-9]|$)".into(),
            "gemini-?(?:4-)?helium(?:[^0-9]|$)".into(),
            "(^|[/:])helium($|-)".into(),
        ];
    } else if id == "gemini-neon" {
        patterns = vec![
            "^antigravity:gemini-?(?:4-)?neon(?:[^0-9]|$)".into(),
            "gemini-?(?:4-)?neon(?:[^0-9]|$)".into(),
            "(^|[/:])neon($|-)".into(),
        ];
    } else if id == "gemini-hydrogen" {
        patterns = vec![
            "^antigravity:gemini-?(?:4-)?hydrogen(?:[^0-9]|$)".into(),
            "gemini-?(?:4-)?hydrogen(?:[^0-9]|$)".into(),
            "(^|[/:])hydrogen($|-)".into(),
        ];
    }
    let mut out = json!({
        "id": id,
        "groupRoute": route_id,
        "thinkingCanDisable": thinking_can_disable,
        "thinkingDefault": thinking_default,
        "selectable": true,
        "label": label,
        "family": family,
        "match": patterns,
        "preferredRoutes": [route_id],
        "efforts": efforts,
        "defaultEffort": default_effort,
        "thinking": thinking,
        "sampling": "default",
        "providerReserve": 16384,
        "contextWindow": 1000000,
        "maxOutput": 65536,
        "capacitySource": "documented",
        "systemMode": "system"
    });
    if id == "gemini-neon" || model_id.to_ascii_lowercase().contains("carbon") {
        out["exclude"] = json!(["orchestrator"]);
    }
    Some(out)
}

/// Loads optional runtime Antigravity CLI model overrides from `DATA_DIR/antigravity-models.json`.
/// Non-Antigravity built-in presets (`gemma-4`, `mobile-local`, `mobile-api`, `generic`) are always preserved.
pub fn load_antigravity_overrides(data_dir: &Path) {
    let path = data_dir.join("antigravity-models.json");
    let parsed: Option<Vec<Value>> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')).ok())
        .and_then(|val| {
            let list = val["models"]
                .as_array()
                .or_else(|| val.as_array())?
                .iter()
                .filter_map(build_antigravity_preset_value)
                .collect::<Vec<_>>();
            (!list.is_empty()).then_some(list)
        });
    let mut guard = RUNTIME_PRESETS.write().unwrap_or_else(|e| e.into_inner());
    if let Some(mut custom) = parsed {
        for base in BASE_PRESETS.iter() {
            let is_ag = base["groupRoute"]
                .as_str()
                .is_some_and(|r| r.starts_with("antigravity:"));
            if !is_ag && !custom.iter().any(|c| c["id"] == base["id"]) {
                custom.push(base.clone());
            }
        }
        *guard = Some(custom);
    } else {
        *guard = None;
    }
}

/// Returns all configured Antigravity CLI routes (from runtime overrides or built-in defaults).
pub fn antigravity_routes() -> Vec<String> {
    let routes: Vec<String> = active_presets()
        .into_iter()
        .filter_map(|p| {
            p["groupRoute"]
                .as_str()
                .filter(|r| r.starts_with("antigravity:"))
                .map(str::to_owned)
        })
        .collect();
    if routes.is_empty() {
        crate::antigravity::ANTIGRAVITY_ROUTES
            .iter()
            .map(|r| (*r).to_owned())
            .collect()
    } else {
        routes
    }
}

pub fn by_id(id: &str) -> Value {
    let presets = active_presets();
    presets
        .iter()
        .find(|p| p["id"] == id)
        .unwrap_or_else(|| presets.last().unwrap())
        .clone()
}
/// Preset of a route, matched on the lowercase route (the provider prefix, if any, is just part of the text).
pub fn for_route(route: &str) -> Value {
    if route.starts_with("mobile-api:") {
        return by_id("mobile-api");
    }
    let r = route.to_lowercase();
    let presets = active_presets();
    let matchers = compile_matchers(&presets);
    let id = matchers
        .iter()
        .find(|(_, m, x)| m.iter().any(|re| re.is_match(&r)) && !x.iter().any(|re| re.is_match(&r)))
        .map_or("generic", |(id, _, _)| id.as_str());
    by_id(id)
}
/// Effective preset route: old routes listed in `routeAliases` (e.g. Gemini medium/high) map to the current route.
pub fn alias_route(preset: &Value, route: &str) -> String {
    preset["routeAliases"][route]
        .as_str()
        .unwrap_or(route)
        .to_string()
}
/// Resolves `"generic"` or an unknown preset ID to a specific preset when `route_id` matches one.
fn effective_preset(preset_id: &str, route_id: &str) -> Value {
    let presets = active_presets();
    let known = presets.iter().any(|p| p["id"] == preset_id);
    if !known || preset_id == "generic" {
        let inferred = for_route(route_id);
        if inferred["id"] != "generic" {
            return inferred;
        }
    }
    by_id(preset_id)
}
/// Normalizes the (route, preset, effort) stored in a conversation to what the app accepts today.
/// A retired preset or route falls back to the default preset (first in the list, with its default route and effort);
/// replaced routes become the current route and presets without effort drop an old effort. Read-only:
/// the stored record is not changed.
pub fn migrate(preset_id: &str, route_id: &str, effort: &Value) -> (String, String, Value) {
    let presets = active_presets();
    let lower = route_id.to_lowercase();
    let is_custom_active = presets
        .iter()
        .any(|p| p["id"] == preset_id || p["groupRoute"].as_str().is_some_and(|r| r.eq_ignore_ascii_case(route_id)));
    if !is_custom_active && (RETIRED_PRESETS.contains(&preset_id) || is_retired_route(&lower)) {
        let d = &presets[0];
        let default_route = d["preferredRoutes"][0].as_str().unwrap_or_default();
        return (
            default_route.into(),
            d["id"].as_str().unwrap_or_default().into(),
            effort_for(d, default_route, effort),
        );
    }
    let known = presets.iter().any(|p| p["id"] == preset_id);
    let preset = effective_preset(preset_id, route_id);
    let effective_id = if !known || preset["id"] != preset_id {
        s(&preset, "id")
    } else {
        preset_id.to_string()
    };
    let route = alias_route(&preset, route_id);
    let no_effort = preset["efforts"].as_array().is_some_and(Vec::is_empty);
    let effective_effort = if no_effort {
        Value::Null
    } else if !known || preset["id"] != preset_id {
        effort_for(&preset, &route, effort)
    } else {
        effort.clone()
    };
    (route, effective_id, effective_effort)
}
/// Effective effort: when the route already sets the level (one route per level, e.g. Gemini), the route wins; otherwise the
/// valid request or the preset default.
pub fn effort_for(preset: &Value, route: &str, requested: &Value) -> Value {
    if let Some(e) = preset["effortByRoute"][route].as_str() {
        return json!(e);
    }
    let valid = requested.as_str().is_some_and(|r| {
        preset["efforts"]
            .as_array()
            .is_some_and(|all| all.iter().any(|e| e == r))
    });
    if valid {
        requested.clone()
    } else {
        preset["defaultEffort"].clone()
    }
}
pub fn resolve_available_route(preset_id: &str, route: &str, available_ids: &[String]) -> Option<String> {
    if available_ids.is_empty() || available_ids.iter().any(|id| id == route) {
        return None;
    }
    let preset = by_id(preset_id);
    if preset["groupRoute"].as_str() != Some(route) {
        return None;
    }
    preset["preferredRoutes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .find(|r| available_ids.iter().any(|id| id == r))
        .map(str::to_string)
}

pub fn public(ids: &[String], validation: &Value) -> Vec<Value> {
    let ids: Vec<String> = ids.iter().filter(|id| narrative_route_visible(id)).cloned().collect();
    let has_server_routes = ids.iter().any(|id| id != "mobile-local" && !id.starts_with("mobile-api:"));
    let presets = active_presets();
    presets
        .iter()
        .filter(|p| !HIDDEN_NARRATIVE_PRESETS.contains(&s(p, "id").as_str()))
        .map(|p| {
            let mut out = p.clone();
            // routes listed by the providers + known direct routes served without being listed in /models
            let mut route_ids: Vec<String> = ids
                .iter()
                .filter(|id| {
                    for_route(id)["id"] == p["id"]
                        && p["routeAliases"][id.as_str()].is_null()
                        && selectable_route(id)
                })
                .cloned()
                .collect();
            if has_server_routes && !s(p, "id").starts_with("mobile-") {
                for u in p["unlistedRoutes"].as_array().into_iter().flatten() {
                    if let Some(u) = u.as_str().filter(|u| !route_ids.iter().any(|r| r == u)) {
                        route_ids.push(u.to_string());
                    }
                }
            }
            if let Some(grp) = p["groupRoute"].as_str() {
                if let Some(pos) = route_ids.iter().position(|r| r == grp) {
                    let item = route_ids.remove(pos);
                    route_ids.insert(0, item);
                }
            }
            let routes: Vec<_> = route_ids
                .iter()
                .map(|id| json!({"id":id,"validation":validation["routes"][id]}))
                .collect();
            out["available"] = if ids.is_empty() {
                Value::Null
            } else {
                json!(!routes.is_empty())
            };
            out["routes"] = json!(routes);
            if p["id"] == "generic" {
                out["label"] = json!("Outros modelos do servidor");
                out["selectable"] = json!(!route_ids.is_empty());
            }
            out
        })
        .filter(|p| p["id"] != "generic" || p["selectable"] == true)
        .collect()
}
pub fn resolve(body: &Value, current: Option<&Value>) -> Result<Value> {
    resolve_available(body, current, &[])
}
/// Unknown model families remain selectable only when advertised by a configured provider.
/// They use the generic request contract, without invented effort/thinking controls.
pub fn resolve_available(body: &Value, current: Option<&Value>, available: &[String]) -> Result<Value> {
    let default = std::env::var("DEFAULT_MODEL")
        .unwrap_or_else(|_| crate::antigravity::DEFAULT_ANTIGRAVITY_ROUTE.into());
    let route = body["routeId"]
        .as_str()
        .or(body["model"].as_str())
        .or(current.and_then(|c| c["routeId"].as_str()))
        .unwrap_or(&default)
        .trim();
    if !selectable_route(route) {
        return Err(Error::new(400, "Rota indisponível ou desativada."));
    }
    let presets = active_presets();
    let preset = if let Some(id) = body["presetId"].as_str() {
        if !presets.iter().any(|p| p["id"] == id) {
            return Err(Error::new(400, "Preset desconhecido."));
        }
        let inferred = for_route(route);
        if id == "generic" && inferred["id"] != "generic" {
            inferred
        } else if id != "generic" && inferred["id"] != id {
            return Err(Error::new(400, "Rota não pertence ao preset."));
        } else {
            by_id(id)
        }
    } else {
        for_route(route)
    };
    if preset["id"] == "generic"
        && !current.is_some_and(|c| c["routeId"] == route && c["presetId"] == "generic")
        && !(selectable_route(route) && available.iter().any(|id| id == route))
    {
        return Err(Error::new(
            400,
            "Escolha um modelo publicado pelos provedores configurados.",
        ));
    }
    let route = alias_route(&preset, route);
    let route = route.as_str();
    let requested = body.get("effort").unwrap_or(&Value::Null);
    let requested = if requested.is_null() {
        current
            .filter(|c| c["presetId"] == preset["id"])
            .map(|c| c["effort"].clone())
            .unwrap_or(Value::Null)
    } else {
        requested.clone()
    };
    Ok(
        json!({"routeId":route,"presetId":preset["id"],"effort":effort_for(&preset, route, &requested)}),
    )
}

pub struct Plan {
    pub body: Value,
    pub controls: Value,
    pub capacity: Value,
    pub system_mode: String,
}
/// Inference-only plan; the stored route, preset and effort stay unchanged.
pub fn mobile_local_plan(conv: &Value, settings: &Value) -> Plan {
    let mut local = conv.clone();
    local["routeId"] = json!("mobile-local");
    local["presetId"] = json!("mobile-local");
    local["effort"] = Value::Null;
    let mut plan = request(&local, vec![], &json!({}));
    plan.controls["mobileCompact"] = json!(true);
    apply_length(&mut plan, settings);
    plan
}
/// Without a choice stored in the conversation, the preset default applies (`thinkingDefault`; GLM 5.2 starts
/// without thinking). Only a stored boolean changes the default.
pub fn thinking_enabled(preset: &Value, settings: &Value) -> bool {
    if preset["thinkingCanDisable"] != true {
        return true;
    }
    settings["thinkingEnabled"]
        .as_bool()
        .unwrap_or(preset["thinkingDefault"] != false)
}
/// The API cap includes text and, on some routes, thinking. The reserve is a planning
/// margin, not a separate reasoning control at the provider.
pub fn apply_length(plan: &mut Plan, settings: &Value) -> Value {
    let chars = crate::rules::reply_size(settings) as u64;
    // In "target" mode the API budget covers the hard cut (135%), so the provider never stops a reply that is
    // still inside the acceptable range.
    let (minimum, stretch, hard) = crate::rules::reply_bounds(settings);
    let visible = (hard as u64).div_ceil(3);
    let effort = plan.controls["requestedEffort"].as_str();
    let thinking = if plan.controls["thinkingEnabled"] == false {
        0
    } else {
        match effort {
            // no effort chosen: only the minimum margin the preset declares (Gemini cannot turn thinking off)
            None | Some("none" | "off") => plan.controls["reasoningFloor"].as_u64().unwrap_or(0),
            Some("low") => 2048,
            Some("medium") => 4096,
            _ => 8192,
        }
    };
    let text_budget = if hard <= 1200 || thinking > 0 {
        (visible * 6).div_ceil(5)
    } else {
        // When thinking is disabled for larger targets and multilingual text (e.g. Portuguese, accents, dialogue),
        // ensure adequate token budget so the provider never stops before the hard cut.
        480 + ((hard as u64 - 1200) * 4).div_ceil(5)
    };
    let max_output = plan.capacity["maxOutput"].as_u64().unwrap_or(8192);
    let total = (text_budget + thinking).min(max_output);
    plan.body["max_tokens"] = json!(total);
    plan.controls["sentParams"]["max_tokens"] = json!(total);
    let length = json!({"maxCharacters":chars,"minCharacters":minimum,"rangeMaxCharacters":stretch,"hardCharacters":hard,"mode":if settings["lengthMode"]=="target"{"target"}else{"maximum"},"visibleTokens":visible,"textTokenBudget":text_budget.min(total),"reasoningReserve":total.saturating_sub(text_budget),"apiMaxTokens":total,"thinkingEnabled":plan.controls["thinkingEnabled"],"method":"estimated","monologueChars":settings["monologueChars"].as_u64().unwrap_or(300),"turnPacing":settings["turnPacing"].as_str().unwrap_or("interactive")});
    plan.controls["length"] = length.clone();
    length
}
pub fn default_safety_settings() -> Value {
    json!([
        {
            "category": "HARM_CATEGORY_HARASSMENT",
            "threshold": "BLOCK_NONE"
        },
        {
            "category": "HARM_CATEGORY_HATE_SPEECH",
            "threshold": "BLOCK_NONE"
        },
        {
            "category": "HARM_CATEGORY_SEXUALLY_EXPLICIT",
            "threshold": "BLOCK_NONE"
        },
        {
            "category": "HARM_CATEGORY_DANGEROUS_CONTENT",
            "threshold": "BLOCK_NONE"
        }
    ])
}
pub fn unrestricted_safety_enabled(conv: &Value) -> bool {
    if std::env::var("MC_UNRESTRICTED_SAFETY").as_deref() == Ok("0") {
        return false;
    }
    conv["settings"]["unrestrictedSafety"]
        .as_bool()
        .unwrap_or(true)
}
pub fn request(conv: &Value, messages: Vec<Value>, validation: &Value) -> Plan {
    let route_raw = s(conv, "routeId");
    let preset = effective_preset(&s(conv, "presetId"), &route_raw);
    let route = alias_route(&preset, &route_raw);
    let rv = &validation["routes"][&route];
    let effort = &effort_for(&preset, &route, &conv["effort"]);
    let thinking_enabled = thinking_enabled(&preset, &conv["settings"]);
    let shape = rv["shape"].as_str().unwrap_or("reasoning_effort");
    let mut body = json!({"model":route,"messages":messages,"stream":true,"stream_options":{"include_usage":true}});
    let unrestricted = unrestricted_safety_enabled(conv);
    if !thinking_enabled {
        // 9Router converts none into the native control: disabled on DeepSeek
        // and between_tools on Sonnet 5.5. The chosen effort is kept.
        // GLM 5.2 (cbai) is the opposite: any reasoning_effort, including none, turns thinking ON;
        // with no control at all it answers directly (measured through 9Router on 2026-10-12). Hence "omit".
        if preset["thinkingOffShape"] != "omit" {
            body["reasoning_effort"] = json!("none");
        }
    } else if !effort.is_null() {
        match shape {
            "reasoning_object" => body["reasoning"] = json!({"effort":effort}),
            "output_config" => body["output_config"] = json!({"effort":effort}),
            "claude_adaptive" => {
                body["output_config"] = json!({"effort":effort});
                body["thinking"] = json!({"type":"adaptive"});
            }
            "deepseek_thinking" => {
                body["thinking"] = json!({"type":"enabled"});
                body["reasoning_effort"] = effort.clone();
            }
            _ => body["reasoning_effort"] = effort.clone(),
        }
    }
    let temperature_sent = preset["sampling"] == "temperature" && conv["temperature"].is_number();
    if temperature_sent {
        body["temperature"] = conv["temperature"].clone();
        let top_p = conv["settings"]["top_p"].as_f64().unwrap_or(0.95);
        body["top_p"] = json!(top_p);
    }
    let max_output = rv["maxOutput"]
        .as_u64()
        .unwrap_or(preset["maxOutput"].as_u64().unwrap_or(8192));
    body["max_tokens"] = json!(
        preset["providerReserve"]
            .as_u64()
            .unwrap_or(8192)
            .min(max_output)
    );
    let sent: serde_json::Map<String, Value> = body
        .as_object()
        .unwrap()
        .iter()
        .filter(|(k, _)| {
            matches!(
                k.as_str(),
                "reasoning_effort" | "reasoning" | "output_config" | "thinking" | "max_tokens"
            )
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let confirmation = if effort.is_null() {
        "not_applicable"
    } else {
        rv["efforts"][effort.as_str().unwrap_or_default()]["verdict"]
            .as_str()
            .or(rv["control"].as_str())
            .unwrap_or("not_validated")
    };
    let mut controls = json!({"family":preset["family"],"requestedEffort":effort,"shape":if effort.is_null(){Value::Null}else{json!(shape)},"sentParams":sent,"temperatureSent":temperature_sent,"confirmation":confirmation});
    controls["thinkingEnabled"] = json!(thinking_enabled);
    controls["thinkingCanDisable"] = json!(preset["thinkingCanDisable"] == true);
    controls["thinkingOffType"] = preset["thinkingOffType"].clone();
    controls["sampling"] = preset["sampling"].clone();
    controls["usesTemperature"] = json!(preset["sampling"] == "temperature");
    if let Some(floor) = preset["reasoningFloor"].as_u64() {
        controls["reasoningFloor"] = json!(floor);
    }
    controls["unrestrictedSafety"] = json!(unrestricted);
    Plan {
        body,
        controls,
        capacity: json!({"contextWindow":rv["contextWindow"].as_u64().unwrap_or(preset["contextWindow"].as_u64().unwrap_or(128000)),"maxOutput":max_output,"source":if rv["maxOutput"].is_number(){json!("validated")}else{preset["capacitySource"].clone()}}),
        system_mode: {
            let r = route.to_lowercase();
            let is_cbai_or_deepseek = r.starts_with("cbai/")
                || r.contains("cbai")
                || r.contains("codebuddy")
                || r.contains("deepseek")
                || preset["family"] == "deepseek"
                || (preset["family"] == "glm" && r.contains("cbai"));
            if conv["settings"]["rulesPlacement"] == "first_turn"
                || rv["systemRole"] == "dropped"
                || preset["systemMode"] == "user_prefix"
                || is_cbai_or_deepseek
            {
                "user_prefix"
            } else {
                "system"
            }
            .into()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_route_not_injected_when_absent_from_models() {
        let ids = vec!["gemma-4-31b".to_string()];
        let out = public(&ids, &json!({}));
        let gemma = out.iter().find(|p| p["id"] == "gemma-4").unwrap();
        let routes: Vec<&str> = gemma["routes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect();
        assert_eq!(routes, vec!["gemma-4-31b"]);
    }

    #[test]
    fn resolve_available_route_falls_back_from_missing_group_route() {
        let ids = vec!["gemma-4-31b".to_string()];
        assert_eq!(
            resolve_available_route("gemma-4", "colab:gemma-4-31b", &ids).as_deref(),
            Some("gemma-4-31b")
        );
        let with_group = vec!["colab:gemma-4-31b".to_string(), "gemma-4-31b".to_string()];
        assert_eq!(
            resolve_available_route("gemma-4", "colab:gemma-4-31b", &with_group),
            None
        );
    }

    #[test]
    fn gpt_sol_62_is_retired_and_migrates_to_default() {
        for route in ["Gpt-sol-6.2", "cx/gpt-6.2-sol", "cx/gpt-6.2-sol(high)"] {
            assert!(!selectable_route(route), "route {route} must be unselectable");
            assert!(resolve(&json!({"routeId": route}), None).is_err());
            let (migrated_route, migrated_preset, migrated_effort) =
                migrate("gpt-6-2-sol", route, &json!("high"));
            assert_eq!(migrated_preset, "gemini-helium");
            assert_eq!(migrated_route, "antigravity:gemini-helium");
            assert_eq!(migrated_effort, "high");
        }
        let catalog = public(
            &[
                "antigravity:gemini-helium".into(),
                "Gpt-sol-6.2".into(),
                "cx/gpt-6.2-sol".into(),
            ],
            &json!({}),
        );
        assert!(catalog.iter().all(|p| p["id"] != "gpt-6-2-sol"));
        assert!(catalog.iter().all(|p| {
            p["routes"]
                .as_array()
                .into_iter()
                .flatten()
                .all(|r| !r["id"].as_str().unwrap_or_default().to_lowercase().contains("gpt"))
        }));
    }

    #[test]
    fn retired_conversation_preserves_valid_effort_override_on_default_preset() {
        let (route, preset, medium) =
            migrate("deepseek-v41-flash", "cbai/deepseek-v4.1-flash", &json!("medium"));
        assert_eq!(route, "antigravity:gemini-helium");
        assert_eq!(preset, "gemini-helium");
        assert_eq!(medium, "medium");

        let (_, _, valid_low) =
            migrate("gemini-4-argon-medium", "ag/gemini-4-argon-medium", &json!("low"));
        assert_eq!(valid_low, "low");

        let (_, _, empty) = migrate("claude-opus-5-5", "cc/claude-opus-5-5", &json!(null));
        assert_eq!(empty, "low");
    }

    #[test]
    fn v510_neon_supports_medium_and_cli_override_allows_hydrogen_while_legacy_stays_retired() {
        assert!(!selectable_route("ag/gemini-4-hydrogen-high"));
        assert!(!narrative_route_visible("ag/gemini-4-hydrogen-high"));
        assert!(selectable_route("antigravity:gemini-4-hydrogen"));
        assert!(narrative_route_visible("antigravity:gemini-4-hydrogen"));

        let neon = by_id("gemini-neon");
        assert_eq!(neon["efforts"], json!(["low", "medium"]));
        assert_eq!(effort_for(&neon, "antigravity:gemini-4-neon", &json!("medium")), json!("medium"));
        assert_eq!(effort_for(&neon, "antigravity:gemini-4-neon", &json!("high")), json!("low"));

        let hydrogen = build_antigravity_preset_value(&json!({
            "id": "gemini-hydrogen",
            "modelId": "gemini-4-hydrogen",
            "label": "Gemini Hydrogen",
            "efforts": ["low", "medium", "high"],
            "defaultEffort": "low",
            "thinkingCanDisable": true,
            "thinkingDefault": true
        }))
        .expect("hydrogen preset");
        assert_eq!(hydrogen["groupRoute"], "antigravity:gemini-4-hydrogen");
        assert_eq!(hydrogen["efforts"], json!(["low", "medium", "high"]));
        assert_eq!(hydrogen["thinkingCanDisable"], true);

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("antigravity-models.json"),
            serde_json::to_vec(&json!({
                "models": [
                    {
                        "id": "gemini-helium",
                        "modelId": "gemini-helium",
                        "label": "Gemini Helium",
                        "efforts": ["low", "medium", "high"],
                        "defaultEffort": "low",
                        "thinkingCanDisable": true,
                        "thinkingDefault": true
                    },
                    {
                        "id": "gemini-hydrogen",
                        "modelId": "gemini-4-hydrogen",
                        "label": "Gemini Hydrogen",
                        "efforts": ["low", "medium", "high"],
                        "defaultEffort": "low",
                        "thinkingCanDisable": true,
                        "thinkingDefault": true
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        load_antigravity_overrides(dir.path());
        let routes = antigravity_routes();
        assert!(routes.contains(&"antigravity:gemini-helium".to_string()));
        assert!(routes.contains(&"antigravity:gemini-4-hydrogen".to_string()));
        assert_eq!(by_id("gemini-hydrogen")["label"], "Gemini Hydrogen");
        assert_eq!(by_id("gemma-4")["id"], "gemma-4");

        let empty_dir = tempfile::tempdir().unwrap();
        load_antigravity_overrides(empty_dir.path());
        assert!(antigravity_routes().contains(&"antigravity:gemini-4-neon".to_string()));
    }
}
