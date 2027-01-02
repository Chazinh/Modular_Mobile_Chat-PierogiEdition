//! Antigravity CLI model discovery (`agy models`), one-click app preset sync
//! (`DATA_DIR/antigravity-models.json` + source tree `presets.json` & `default-presets.js` for compile),
//! and modular scene image generator configuration (`DATA_DIR/image-gen.json`, locked 1366x768).

use crate::accounts;
use crate::config::{atomic_write, strip_utf8_bom};
use crate::providers_io::mask_secret;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;
use tokio::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const EFFORT_ORDER: &[&str] = &["low", "medium", "high", "xhigh"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredCliModel {
    pub model_id: String,
    pub preset_id: String,
    pub route_id: String,
    pub label: String,
    pub available_efforts: Vec<String>,
    pub supports_thinking: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppCliModelEntry {
    pub id: String,
    pub model_id: String,
    pub route_id: String,
    pub label: String,
    #[serde(default)]
    pub efforts: Vec<String>,
    #[serde(default)]
    pub default_effort: Option<String>,
    #[serde(default)]
    pub thinking_can_disable: bool,
    #[serde(default)]
    pub thinking_default: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliSyncReport {
    pub models: Vec<AppCliModelEntry>,
    pub synced_source: bool,
}

fn canonical_preset_id(model_id: &str) -> String {
    match model_id.trim().to_ascii_lowercase().as_str() {
        "gemini-helium" | "gemini-4-helium" => "gemini-helium".to_owned(),
        "gemini-4-neon" | "gemini-neon" => "gemini-neon".to_owned(),
        "gemini-4-hydrogen" | "gemini-hydrogen" => "gemini-hydrogen".to_owned(),
        other => other.to_owned(),
    }
}

fn strip_effort_from_id(raw_id: &str) -> (String, Option<&'static str>) {
    let trimmed = raw_id.trim();
    let lower = trimmed.to_ascii_lowercase();
    for &effort in EFFORT_ORDER {
        let suffix = format!("-{effort}");
        if lower.ends_with(&suffix) && trimmed.len() > suffix.len() {
            return (trimmed[..trimmed.len() - suffix.len()].to_owned(), Some(effort));
        }
    }
    (trimmed.to_owned(), None)
}

fn strip_effort_from_label(raw_label: &str) -> String {
    let mut s = raw_label.trim().to_owned();
    for suffix in ["(Low)", "(Medium)", "(High)", "(XHigh)", "(low)", "(medium)", "(high)", "(xhigh)"] {
        if let Some(base) = s.strip_suffix(suffix) {
            s = base.trim().to_owned();
            break;
        }
    }
    s
}

fn sort_efforts(efforts: &mut Vec<String>) {
    efforts.retain(|e| EFFORT_ORDER.contains(&e.as_str()));
    efforts.sort_by_key(|e| EFFORT_ORDER.iter().position(|&x| x == e).unwrap_or(99));
    efforts.dedup();
}

/// Parses `agy models` stdout lines (`<model-id>\t<Display Name>`), grouping effort variants
/// into clean base models with their supported efforts and deep-thinking capability.
pub fn parse_agy_models_output(raw: &str) -> Vec<DiscoveredCliModel> {
    let mut order: Vec<String> = Vec::new();
    let mut map: BTreeMap<String, DiscoveredCliModel> = BTreeMap::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("Fetching ")
            || trimmed.starts_with("Usage:")
            || trimmed.starts_with("error:")
            || trimmed.starts_with("Warning:")
        {
            continue;
        }
        let (raw_id, raw_label) = if let Some((id, label)) = trimmed.split_once('\t') {
            (id.trim(), label.trim())
        } else {
            let mut parts = trimmed.splitn(2, char::is_whitespace);
            let id = parts.next().unwrap_or_default().trim();
            let label = parts.next().unwrap_or(id).trim();
            (id, label)
        };
        if raw_id.is_empty()
            || raw_id.contains(' ')
            || !raw_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '/'))
        {
            continue;
        }
        let (base_id, effort) = strip_effort_from_id(raw_id);
        let base_key = base_id.to_ascii_lowercase();
        let clean_label = {
            let l = strip_effort_from_label(raw_label);
            if l.is_empty() { base_id.clone() } else { l }
        };

        let entry = map.entry(base_key.clone()).or_insert_with(|| {
            order.push(base_key.clone());
            DiscoveredCliModel {
                preset_id: canonical_preset_id(&base_id),
                route_id: format!("antigravity:{base_id}"),
                model_id: base_id.clone(),
                label: clean_label.clone(),
                available_efforts: Vec::new(),
                supports_thinking: false,
            }
        });
        if let Some(eff) = effort {
            entry.available_efforts.push(eff.to_owned());
            entry.supports_thinking = true;
        }
    }

    order
        .into_iter()
        .filter_map(|k| {
            let mut m = map.remove(&k)?;
            sort_efforts(&mut m.available_efforts);
            m.supports_thinking = !m.available_efforts.is_empty();
            Some(m)
        })
        .collect()
}

pub async fn discover_antigravity_models(explicit_bin: &str) -> Result<Vec<DiscoveredCliModel>, String> {
    let exe = accounts::resolve_antigravity_binary(explicit_bin)
        .ok_or_else(|| "Antigravity CLI (agy.exe) not found on this PC.".to_owned())?;
    let mut cmd = Command::new(&exe);
    cmd.arg("models")
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = tokio::time::timeout(std::time::Duration::from_secs(20), cmd.output())
        .await
        .map_err(|_| "Timed out running `agy models`.".to_owned())?
        .map_err(|e| format!("Failed to run `agy models`: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}\n{stderr}");
    let models = parse_agy_models_output(&combined);
    if models.is_empty() && !output.status.success() {
        return Err(format!(
            "`agy models` failed ({}): {}",
            output.status,
            stderr.trim()
        ));
    }
    Ok(models)
}

pub fn default_app_cli_models() -> Vec<AppCliModelEntry> {
    vec![
        AppCliModelEntry {
            id: "gemini-helium".into(),
            model_id: "gemini-helium".into(),
            route_id: "antigravity:gemini-helium".into(),
            label: "Gemini Helium".into(),
            efforts: vec!["low".into(), "medium".into(), "high".into()],
            default_effort: Some("low".into()),
            thinking_can_disable: true,
            thinking_default: true,
        },
        AppCliModelEntry {
            id: "gemini-neon".into(),
            model_id: "gemini-4-neon".into(),
            route_id: "antigravity:gemini-4-neon".into(),
            label: "Gemini Neon".into(),
            efforts: vec!["low".into(), "medium".into()],
            default_effort: Some("low".into()),
            thinking_can_disable: true,
            thinking_default: true,
        },
    ]
}

fn sanitize_model_entries(raw: &[AppCliModelEntry]) -> Result<Vec<AppCliModelEntry>, String> {
    let mut out = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    for item in raw {
        let model_id = item
            .model_id
            .trim()
            .strip_prefix("antigravity:")
            .unwrap_or(item.model_id.trim())
            .trim()
            .to_owned();
        if model_id.is_empty()
            || model_id.len() > 128
            || !model_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
        {
            return Err(format!("Invalid CLI model id: '{}'", item.model_id));
        }
        let id = if item.id.trim().is_empty() {
            canonical_preset_id(&model_id)
        } else {
            item.id.trim().to_owned()
        };
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        let label = if item.label.trim().is_empty() {
            model_id.clone()
        } else {
            item.label.trim().to_owned()
        };
        let mut efforts: Vec<String> = item
            .efforts
            .iter()
            .map(|e| e.trim().to_ascii_lowercase())
            .collect();
        sort_efforts(&mut efforts);
        let default_effort = if efforts.is_empty() {
            None
        } else {
            item.default_effort
                .as_deref()
                .map(|e| e.trim().to_ascii_lowercase())
                .filter(|e| efforts.iter().any(|x| x == e))
                .or_else(|| efforts.first().cloned())
        };
        out.push(AppCliModelEntry {
            id,
            route_id: format!("antigravity:{model_id}"),
            model_id,
            label,
            efforts,
            default_effort,
            thinking_can_disable: item.thinking_can_disable,
            thinking_default: item.thinking_default,
        });
    }
    if out.is_empty() {
        return Err("Keep at least one Antigravity CLI model enabled.".into());
    }
    Ok(out)
}

fn entry_from_preset_json(v: &Value) -> Option<AppCliModelEntry> {
    let route = v["groupRoute"].as_str()?;
    let model_id = route.strip_prefix("antigravity:")?.trim();
    if model_id.is_empty() {
        return None;
    }
    let efforts: Vec<String> = v["efforts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e.as_str().map(|s| s.to_ascii_lowercase()))
        .collect();
    Some(AppCliModelEntry {
        id: v["id"].as_str().unwrap_or(model_id).to_owned(),
        model_id: model_id.to_owned(),
        route_id: route.to_owned(),
        label: v["label"].as_str().unwrap_or(model_id).to_owned(),
        default_effort: v["defaultEffort"].as_str().map(str::to_owned),
        efforts,
        thinking_can_disable: v["thinkingCanDisable"].as_bool().unwrap_or(false),
        thinking_default: v["thinkingDefault"].as_bool().unwrap_or(false),
    })
}

pub fn load_app_cli_models(data_dir: &Path, repo_root: Option<&Path>) -> Vec<AppCliModelEntry> {
    let override_path = data_dir.join("antigravity-models.json");
    if let Ok(raw) = std::fs::read_to_string(&override_path)
        && let Ok(val) = serde_json::from_str::<Value>(strip_utf8_bom(&raw))
    {
        let arr = val["models"].as_array().or_else(|| val.as_array());
        if let Some(items) = arr {
            let parsed: Vec<AppCliModelEntry> = items
                .iter()
                .filter_map(|v| serde_json::from_value(v.clone()).ok())
                .collect();
            if !parsed.is_empty() {
                return parsed;
            }
        }
    }
    if let Some(root) = repo_root {
        let presets_path = root.join("server-rust").join("src").join("presets.json");
        if let Ok(raw) = std::fs::read_to_string(presets_path)
            && let Ok(arr) = serde_json::from_str::<Vec<Value>>(strip_utf8_bom(&raw))
        {
            let parsed: Vec<AppCliModelEntry> = arr
                .iter()
                .filter_map(entry_from_preset_json)
                .collect();
            if !parsed.is_empty() {
                return parsed;
            }
        }
    }
    default_app_cli_models()
}

fn build_server_preset_json(m: &AppCliModelEntry) -> Value {
    let family = if m.model_id.to_ascii_lowercase().contains("claude") {
        "claude"
    } else {
        "gemini"
    };
    let thinking = if m.efforts.is_empty() && !m.thinking_can_disable {
        "none"
    } else {
        "level"
    };
    let patterns: Vec<String> = match m.id.as_str() {
        "gemini-helium" => vec![
            "^antigravity:gemini-?(?:4-)?helium(?:[^0-9]|$)".into(),
            "gemini-?(?:4-)?helium(?:[^0-9]|$)".into(),
            "(^|[/:])helium($|-)".into(),
        ],
        "gemini-neon" => vec![
            "^antigravity:gemini-?(?:4-)?neon(?:[^0-9]|$)".into(),
            "gemini-?(?:4-)?neon(?:[^0-9]|$)".into(),
            "(^|[/:])neon($|-)".into(),
        ],
        "gemini-hydrogen" => vec![
            "^antigravity:gemini-?(?:4-)?hydrogen(?:[^0-9]|$)".into(),
            "gemini-?(?:4-)?hydrogen(?:[^0-9]|$)".into(),
            "(^|[/:])hydrogen($|-)".into(),
        ],
        _ => {
            let low_model = m.model_id.to_ascii_lowercase();
            let low_route = m.route_id.to_ascii_lowercase();
            vec![format!("^{low_route}$"), format!("^{low_model}$")]
        }
    };
    let mut obj = json!({
        "id": m.id,
        "groupRoute": m.route_id,
        "thinkingCanDisable": m.thinking_can_disable,
        "thinkingDefault": m.thinking_default,
        "selectable": true,
        "label": m.label,
        "family": family,
        "match": patterns,
        "preferredRoutes": [m.route_id],
        "efforts": m.efforts,
        "defaultEffort": m.default_effort,
        "thinking": thinking,
        "sampling": "default",
        "providerReserve": 16384,
        "contextWindow": 1000000,
        "maxOutput": 65536,
        "capacitySource": "documented",
        "systemMode": "system"
    });
    if m.id == "gemini-neon" || m.model_id.to_ascii_lowercase().contains("carbon") {
        obj["exclude"] = json!(["orchestrator"]);
    }
    obj
}

fn build_client_preset_json(m: &AppCliModelEntry) -> Value {
    let family = if m.model_id.to_ascii_lowercase().contains("claude") {
        "claude"
    } else {
        "gemini"
    };
    let thinking = if m.efforts.is_empty() && !m.thinking_can_disable {
        "none"
    } else {
        "level"
    };
    json!({
        "id": m.id,
        "groupRoute": m.route_id,
        "thinkingCanDisable": m.thinking_can_disable,
        "thinkingDefault": m.thinking_default,
        "selectable": true,
        "label": m.label,
        "family": family,
        "preferredRoutes": [m.route_id],
        "routes": [{ "id": m.route_id }],
        "efforts": m.efforts,
        "defaultEffort": m.default_effort,
        "thinking": thinking,
        "sampling": "default",
        "available": true
    })
}

/// Syncs `models` into `server-rust/src/presets.json` and `client/src/default-presets.js`
/// so clicking Compile / Update App compiles the exact selected CLI models into both binaries.
pub fn sync_repo_presets(repo_root: &Path, models: &[AppCliModelEntry]) -> Result<(), String> {
    let presets_path = repo_root.join("server-rust").join("src").join("presets.json");
    if presets_path.is_file() {
        let raw = std::fs::read_to_string(&presets_path)
            .map_err(|e| format!("Failed reading presets.json: {e}"))?;
        let existing: Vec<Value> = serde_json::from_str(strip_utf8_bom(&raw))
            .map_err(|e| format!("Invalid presets.json: {e}"))?;
        let mut next: Vec<Value> = models.iter().map(build_server_preset_json).collect();
        for item in existing {
            let is_ag = item["groupRoute"]
                .as_str()
                .is_some_and(|r| r.starts_with("antigravity:"));
            if !is_ag && !next.iter().any(|n| n["id"] == item["id"]) {
                next.push(item);
            }
        }
        let bytes = serde_json::to_vec_pretty(&next)
            .map_err(|e| format!("Failed serializing presets.json: {e}"))?;
        atomic_write(&presets_path, &bytes)
            .map_err(|e| format!("Failed writing presets.json: {e}"))?;
    }

    let client_presets_path = repo_root.join("client").join("src").join("default-presets.js");
    if client_presets_path.is_file() {
        let raw = std::fs::read_to_string(&client_presets_path)
            .map_err(|e| format!("Failed reading default-presets.js: {e}"))?;
        const START: &str = "// __MC_ANTIGRAVITY_PRESETS_START__";
        const END: &str = "// __MC_ANTIGRAVITY_PRESETS_END__";
        if let (Some(s_idx), Some(e_idx)) = (raw.find(START), raw.find(END))
            && s_idx < e_idx
        {
            let mut rendered = String::new();
            rendered.push_str(START);
            rendered.push('\n');
            for m in models {
                let pretty = serde_json::to_string_pretty(&build_client_preset_json(m))
                    .map_err(|e| format!("Failed serializing client preset: {e}"))?;
                for line in pretty.lines() {
                    rendered.push_str("    ");
                    rendered.push_str(line);
                    rendered.push('\n');
                }
                if rendered.ends_with('\n') {
                    rendered.pop();
                    rendered.push_str(",\n");
                }
            }
            rendered.push_str("    ");
            let updated = format!("{}{}{}", &raw[..s_idx], rendered, &raw[e_idx..]);
            atomic_write(&client_presets_path, updated.as_bytes())
                .map_err(|e| format!("Failed writing default-presets.js: {e}"))?;
        }
    }
    Ok(())
}

pub fn save_and_sync_app_cli_models(
    data_dir: &Path,
    repo_root: Option<&Path>,
    raw_models: &[AppCliModelEntry],
) -> Result<CliSyncReport, String> {
    let models = sanitize_model_entries(raw_models)?;
    let payload = json!({ "models": models });
    let bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("Failed to serialize antigravity-models.json: {e}"))?;
    atomic_write(&data_dir.join("antigravity-models.json"), &bytes)
        .map_err(|e| format!("Failed to write antigravity-models.json: {e}"))?;

    let mut synced_source = false;
    if let Some(root) = repo_root {
        sync_repo_presets(root, &models)?;
        synced_source = true;
    }
    Ok(CliSyncReport {
        models,
        synced_source,
    })
}

pub fn sync_repo_presets_from_data_dir(data_dir: &Path, repo_root: &Path) -> Result<bool, String> {
    let override_path = data_dir.join("antigravity-models.json");
    if !override_path.is_file() {
        return Ok(false);
    }
    let models = load_app_cli_models(data_dir, Some(repo_root));
    sync_repo_presets(repo_root, &models)?;
    Ok(true)
}

// ---------- Modular Scene Image Generator Config (`DATA_DIR/image-gen.json`) ----------

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageGenView {
    pub enabled: bool,
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub has_api_key: bool,
    pub api_key_preview: String,
    pub style_prompt: String,
    pub resolution: String,
    pub trigger: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageGenUpsertInput {
    pub enabled: bool,
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub clear_api_key: bool,
    #[serde(default)]
    pub style_prompt: String,
}

pub fn read_image_gen_view(data_dir: &Path) -> ImageGenView {
    let path = data_dir.join("image-gen.json");
    let raw_val: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(strip_utf8_bom(&s)).ok())
        .unwrap_or_else(|| json!({}));
    let api_key = raw_val["apiKey"].as_str().unwrap_or_default().trim();
    let provider = raw_val["provider"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("antigravity-cli")
        .to_owned();
    let model = raw_val["model"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("nano-banana-3")
        .to_owned();
    ImageGenView {
        enabled: raw_val["enabled"].as_bool().unwrap_or(true),
        provider,
        model,
        base_url: raw_val["baseUrl"].as_str().unwrap_or_default().trim().to_owned(),
        has_api_key: !api_key.is_empty(),
        api_key_preview: mask_secret(api_key),
        style_prompt: raw_val["stylePrompt"].as_str().unwrap_or_default().to_owned(),
        resolution: "1366x768".into(),
        trigger: "{IMG}".into(),
    }
}

pub fn save_image_gen_config(
    data_dir: &Path,
    input: &ImageGenUpsertInput,
) -> Result<ImageGenView, String> {
    let provider = match input.provider.trim().to_ascii_lowercase().as_str() {
        "antigravity-cli" | "" => "antigravity-cli".to_owned(),
        "openai-compatible" => "openai-compatible".to_owned(),
        "custom-http" => "custom-http".to_owned(),
        other => return Err(format!("Unsupported image provider: {other}")),
    };
    let base_url = input.base_url.trim().to_owned();
    if matches!(provider.as_str(), "openai-compatible" | "custom-http") && input.enabled {
        if base_url.is_empty() {
            return Err("Base URL is required for OpenAI-compatible or Custom HTTP image providers.".into());
        }
        let lower = base_url.to_ascii_lowercase();
        let is_loopback = lower.starts_with("http://127.0.0.1")
            || lower.starts_with("http://localhost")
            || lower.starts_with("http://[::1]");
        if !lower.starts_with("https://") && !is_loopback {
            return Err("Image provider URL must use HTTPS (or HTTP on localhost / 127.0.0.1).".into());
        }
    }
    let path = data_dir.join("image-gen.json");
    let existing_key = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(strip_utf8_bom(&s)).ok())
        .and_then(|v| v["apiKey"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let final_key = if input.clear_api_key {
        String::new()
    } else if let Some(k) = input.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        k.to_owned()
    } else {
        existing_key
    };
    let model = if input.model.trim().is_empty() {
        if provider == "antigravity-cli" {
            "nano-banana-3".to_owned()
        } else {
            "gpt-image-1".to_owned()
        }
    } else {
        input.model.trim().to_owned()
    };
    let payload = json!({
        "enabled": input.enabled,
        "provider": provider,
        "model": model,
        "baseUrl": base_url,
        "apiKey": final_key,
        "stylePrompt": input.style_prompt.trim(),
    });
    let bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("Failed serializing image-gen.json: {e}"))?;
    atomic_write(&path, &bytes).map_err(|e| format!("Failed writing image-gen.json: {e}"))?;
    Ok(read_image_gen_view(data_dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agy_models_output_into_grouped_models_with_efforts_and_thinking() {
        let sample = "\
Fetching available models...
gemini-4-neon-high\tGemini Neon (High)
gemini-4-neon-xhigh\tGemini Neon (XHigh)
gemini-4-neon-medium\tGemini Neon (Medium)
gemini-4-neon-low\tGemini Neon (Low)
gemini-helium-high\tGemini Helium (High)
gemini-helium-medium\tGemini Helium (Medium)
gemini-helium-low\tGemini Helium (Low)
gemini-4-carbon-low\tGemini Carbon (Low)
gemini-4-carbon-medium\tGemini Carbon (Medium)
gemini-pro-orchestrator-neon\tOrchestrator (Neon)
claude-sonnet-5-5-low\tClaude Sonnet 5.5 (Low)
claude-sonnet-5-5-high\tClaude Sonnet 5.5 (High)
";
        let list = parse_agy_models_output(sample);
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].model_id, "gemini-4-neon");
        assert_eq!(list[0].preset_id, "gemini-neon");
        assert_eq!(list[0].label, "Gemini Neon");
        assert_eq!(list[0].available_efforts, vec!["low", "medium", "high", "xhigh"]);
        assert!(list[0].supports_thinking);

        assert_eq!(list[3].model_id, "gemini-pro-orchestrator-neon");
        assert!(list[3].available_efforts.is_empty());
        assert!(!list[3].supports_thinking);

        assert_eq!(list[4].model_id, "claude-sonnet-5-5");
        assert_eq!(list[4].available_efforts, vec!["low", "high"]);
        assert!(list[4].supports_thinking);
    }

    #[test]
    fn save_and_sync_writes_data_dir_and_updates_source_presets_safely() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(repo.join("server-rust").join("src")).unwrap();
        std::fs::create_dir_all(repo.join("client").join("src")).unwrap();

        std::fs::write(
            repo.join("server-rust").join("src").join("presets.json"),
            serde_json::to_string_pretty(&json!([
                {"id": "gemini-helium", "groupRoute": "antigravity:gemini-helium", "efforts": ["low"]},
                {"id": "gemma-4", "groupRoute": "colab:gemma-4-31b", "efforts": []},
                {"id": "generic", "selectable": false}
            ]))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            repo.join("client").join("src").join("default-presets.js"),
            "export const DEFAULT_PRESETS = {\n  presets: [\n    // __MC_ANTIGRAVITY_PRESETS_START__\n    { id: \"old\" },\n    // __MC_ANTIGRAVITY_PRESETS_END__\n    { id: \"gemma-4\" }\n  ]\n};\n",
        )
        .unwrap();

        let models = vec![
            AppCliModelEntry {
                id: "gemini-helium".into(),
                model_id: "gemini-helium".into(),
                route_id: "antigravity:gemini-helium".into(),
                label: "Gemini Helium".into(),
                efforts: vec!["low".into(), "medium".into(), "high".into()],
                default_effort: Some("low".into()),
                thinking_can_disable: true,
                thinking_default: true,
            },
            AppCliModelEntry {
                id: "gemini-neon".into(),
                model_id: "gemini-4-neon".into(),
                route_id: "antigravity:gemini-4-neon".into(),
                label: "Gemini Neon".into(),
                efforts: vec!["low".into(), "medium".into()],
                default_effort: Some("low".into()),
                thinking_can_disable: true,
                thinking_default: true,
            },
        ];

        let rep = save_and_sync_app_cli_models(&data_dir, Some(&repo), &models).unwrap();
        assert!(rep.synced_source);
        assert!(data_dir.join("antigravity-models.json").is_file());

        let synced_server: Vec<Value> = serde_json::from_str(
            &std::fs::read_to_string(repo.join("server-rust").join("src").join("presets.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(synced_server[0]["id"], "gemini-helium");
        assert_eq!(synced_server[1]["id"], "gemini-neon");
        assert_eq!(synced_server[1]["efforts"], json!(["low", "medium"]));
        assert_eq!(synced_server[2]["id"], "gemma-4");
        assert_eq!(synced_server[3]["id"], "generic");

        let synced_client =
            std::fs::read_to_string(repo.join("client").join("src").join("default-presets.js")).unwrap();
        assert!(synced_client.contains("\"gemini-neon\""));
        assert!(synced_client.contains("\"medium\""));
        assert!(synced_client.contains("gemma-4"));
    }

    #[test]
    fn image_gen_config_preserves_masked_key_and_enforces_https_on_remote() {
        let dir = tempfile::tempdir().unwrap();
        let initial = read_image_gen_view(dir.path());
        assert_eq!(initial.provider, "antigravity-cli");
        assert_eq!(initial.resolution, "1366x768");
        assert_eq!(initial.trigger, "{IMG}");

        assert!(save_image_gen_config(
            dir.path(),
            &ImageGenUpsertInput {
                enabled: true,
                provider: "openai-compatible".into(),
                model: "gpt-image-1".into(),
                base_url: "http://remote.example.com/v1".into(),
                api_key: Some("sk-secret-123456".into()),
                clear_api_key: false,
                style_prompt: String::new(),
            }
        )
        .is_err());

        let saved = save_image_gen_config(
            dir.path(),
            &ImageGenUpsertInput {
                enabled: true,
                provider: "openai-compatible".into(),
                model: "gpt-image-1".into(),
                base_url: "https://api.example.com/v1".into(),
                api_key: Some("sk-secret-123456".into()),
                clear_api_key: false,
                style_prompt: "painterly anime".into(),
            },
        )
        .unwrap();
        assert!(saved.has_api_key);
        assert!(!saved.api_key_preview.contains("sk-secret-123456"));

        // Blank api_key preserves saved key
        let saved2 = save_image_gen_config(
            dir.path(),
            &ImageGenUpsertInput {
                enabled: true,
                provider: "openai-compatible".into(),
                model: "gpt-image-1".into(),
                base_url: "https://api.example.com/v1".into(),
                api_key: None,
                clear_api_key: false,
                style_prompt: "cinematic".into(),
            },
        )
        .unwrap();
        assert!(saved2.has_api_key);
        assert_eq!(saved2.style_prompt, "cinematic");
    }
}
