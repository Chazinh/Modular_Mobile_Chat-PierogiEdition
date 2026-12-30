//! Safe atomic read/merge/save for `DATA_DIR/providers.json` and `DATA_DIR/remote-llm.json`
//! plus live OpenAI-compatible `/models` and Colab `/health` probes.
//!
//! CRITICAL INVARIANT: Never clobbers unrelated providers, `aliases`, `fallbacks`, unknown JSON fields,
//! or untouched API keys, and never touches vault/database/backup files.

use crate::config::{atomic_write, strip_utf8_bom};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderView {
    pub id: String,
    pub base_url: String,
    pub has_api_key: bool,
    pub api_key_preview: String,
    pub api_key_env: Option<String>,
    pub models: Vec<String>,
    pub max_concurrent: Option<usize>,
    pub is_default: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersOverview {
    pub file_exists: bool,
    pub default_id: Option<String>,
    pub providers: Vec<ProviderView>,
    pub alias_count: usize,
    pub fallback_count: usize,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderUpsertInput {
    pub id: String,
    pub base_url: String,
    /// `None` or empty string preserves existing `apiKey` unless `clear_api_key` is true.
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub clear_api_key: bool,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub max_concurrent: Option<usize>,
    #[serde(default)]
    pub make_default: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteLlmView {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
    pub api_key_preview: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteLlmUpsertInput {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub clear_api_key: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestResult {
    pub ok: bool,
    pub http_status: Option<u16>,
    pub latency_ms: u64,
    pub url: String,
    pub models: Vec<String>,
    pub error: Option<String>,
}

pub fn mask_secret(secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 8 {
        return "••••••••".to_owned();
    }
    let prefix: String = chars[..3].iter().collect();
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    format!("{prefix}••••{suffix}")
}

/// Validates desktop OpenAI-compatible `baseUrl` matching `server-rust/src/providers.rs::desktop_url`.
pub fn validate_desktop_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Base URL cannot be empty.".into());
    }
    if trimmed.contains('\\') || trimmed.chars().any(char::is_control) {
        return Err("Base URL contains invalid characters.".into());
    }
    let url = reqwest::Url::parse(trimmed).map_err(|_| "Invalid URL format.".to_owned())?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Base URL must not contain credentials, query strings, or fragments.".into());
    }
    let host = url
        .host_str()
        .ok_or_else(|| "Base URL is missing a hostname.".to_owned())?;
    let is_loopback = host.eq_ignore_ascii_case("localhost")
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| match ip {
                std::net::IpAddr::V4(v4) => v4.is_loopback(),
                std::net::IpAddr::V6(v6) => {
                    v6.is_loopback()
                        || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
                }
            });
    if !(url.scheme() == "https" || (url.scheme() == "http" && is_loopback)) {
        return Err(
            "Use HTTPS for remote hosts, or HTTP only on localhost / 127.0.0.1 (required by ModularChat server security)."
                .into(),
        );
    }
    Ok(trimmed.trim_end_matches('/').to_owned())
}

pub fn read_providers_overview(data_dir: &Path) -> ProvidersOverview {
    let path = data_dir.join("providers.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return ProvidersOverview {
            file_exists: false,
            default_id: Some("9router".into()),
            providers: vec![ProviderView {
                id: "9router".into(),
                base_url: "http://127.0.0.1:20128/v1".into(),
                has_api_key: false,
                api_key_preview: String::new(),
                api_key_env: Some("NINEROUTER_API_KEY".into()),
                models: Vec::new(),
                max_concurrent: Some(1),
                is_default: true,
            }],
            alias_count: 0,
            fallback_count: 0,
        };
    };

    let Ok(root) = serde_json::from_str::<Value>(strip_utf8_bom(&text)) else {
        return ProvidersOverview {
            file_exists: true,
            default_id: None,
            providers: Vec::new(),
            alias_count: 0,
            fallback_count: 0,
        };
    };

    let default_id = root["default"].as_str().map(str::to_owned);
    let mut providers = Vec::new();
    for (idx, p) in root["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let id = p["id"].as_str().unwrap_or_default().to_owned();
        if id.is_empty() {
            continue;
        }
        let raw_key = p["apiKey"].as_str().unwrap_or_default();
        let api_key_env = p["apiKeyEnv"].as_str().map(str::to_owned);
        let is_default = default_id
            .as_deref()
            .map_or(idx == 0, |def| def == id.as_str());
        providers.push(ProviderView {
            id,
            base_url: p["baseUrl"].as_str().unwrap_or_default().to_owned(),
            has_api_key: !raw_key.is_empty(),
            api_key_preview: mask_secret(raw_key),
            api_key_env,
            models: p["models"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m.as_str().map(str::to_owned))
                .collect(),
            max_concurrent: p["maxConcurrent"].as_u64().map(|n| n as usize),
            is_default,
        });
    }
    let alias_count = root["aliases"].as_object().map_or(0, Map::len);
    let fallback_count = root["fallbacks"].as_object().map_or(0, Map::len);
    ProvidersOverview {
        file_exists: true,
        default_id,
        providers,
        alias_count,
        fallback_count,
    }
}

/// Atomically updates or inserts one provider inside `DATA_DIR/providers.json`,
/// preserving all other providers, `aliases`, `fallbacks`, `requestLog`, `apiKeyEnv`, and unknown JSON fields.
pub fn upsert_provider(data_dir: &Path, input: &ProviderUpsertInput) -> Result<ProvidersOverview, String> {
    let id = input.id.trim();
    if id.is_empty() || id.contains(':') || id.len() > 64 {
        return Err("Provider ID must be 1..64 characters and cannot contain ':'.".into());
    }
    let base_url = validate_desktop_base_url(&input.base_url)?;
    let path = data_dir.join("providers.json");

    let mut root: Map<String, Value> = if path.is_file() {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("Failed to read existing providers.json: {e}"))?;
        let val: Value = serde_json::from_str(strip_utf8_bom(&text))
            .map_err(|e| format!("Existing providers.json is not valid JSON: {e}"))?;
        val.as_object()
            .cloned()
            .ok_or_else(|| "Existing providers.json root must be a JSON object.".to_owned())?
    } else {
        Map::new()
    };

    let mut list = root
        .get("providers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let clean_models: Vec<String> = input
        .models
        .iter()
        .map(|m| m.trim())
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
        .collect();

    if let Some(existing) = list
        .iter_mut()
        .find(|item| item.get("id").and_then(Value::as_str) == Some(id))
    {
        let obj = existing
            .as_object_mut()
            .ok_or_else(|| "Provider entry must be a JSON object.".to_owned())?;
        obj.insert("baseUrl".into(), Value::String(base_url));
        if input.clear_api_key {
            obj.remove("apiKey");
        } else if let Some(new_key) = input.api_key.as_deref().map(str::trim)
            && !new_key.is_empty()
        {
            obj.insert("apiKey".into(), Value::String(new_key.to_owned()));
        }
        if clean_models.is_empty() {
            obj.remove("models");
        } else {
            obj.insert("models".into(), json!(clean_models));
        }
        if let Some(mc) = input.max_concurrent {
            obj.insert("maxConcurrent".into(), json!(mc.min(32)));
        }
    } else {
        let mut obj = Map::new();
        obj.insert("id".into(), Value::String(id.to_owned()));
        obj.insert("baseUrl".into(), Value::String(base_url));
        if !input.clear_api_key
            && let Some(new_key) = input.api_key.as_deref().map(str::trim)
            && !new_key.is_empty()
        {
            obj.insert("apiKey".into(), Value::String(new_key.to_owned()));
        }
        if !clean_models.is_empty() {
            obj.insert("models".into(), json!(clean_models));
        }
        if let Some(mc) = input.max_concurrent {
            obj.insert("maxConcurrent".into(), json!(mc.min(32)));
        }
        list.push(Value::Object(obj));
    }

    root.insert("providers".into(), Value::Array(list));
    if input.make_default || !root.contains_key("default") {
        root.insert("default".into(), Value::String(id.to_owned()));
    }

    let payload = serde_json::to_vec_pretty(&Value::Object(root))
        .map_err(|e| format!("Failed to serialize providers.json: {e}"))?;
    atomic_write(&path, &payload)
        .map_err(|e| format!("Failed to atomically save providers.json: {e}"))?;
    Ok(read_providers_overview(data_dir))
}

/// Reads stored raw API key for a single provider (only used server-side for live connection tests).
pub fn read_provider_raw_key(data_dir: &Path, provider_id: &str) -> Option<String> {
    let text = std::fs::read_to_string(data_dir.join("providers.json")).ok()?;
    let root: Value = serde_json::from_str(strip_utf8_bom(&text)).ok()?;
    for p in root["providers"].as_array()? {
        if p["id"].as_str() == Some(provider_id) {
            if let Some(k) = p["apiKey"].as_str().filter(|s| !s.trim().is_empty()) {
                return Some(k.to_owned());
            }
            if let Some(env_name) = p["apiKeyEnv"].as_str()
                && let Ok(val) = std::env::var(env_name)
                && !val.trim().is_empty()
            {
                return Some(val);
            }
        }
    }
    None
}

pub fn read_remote_llm_view(data_dir: &Path) -> RemoteLlmView {
    let path = data_dir.join("remote-llm.json");
    if let Ok(text) = std::fs::read_to_string(&path)
        && let Ok(val) = serde_json::from_str::<Value>(strip_utf8_bom(&text))
    {
        let enabled = val.get("enabled") != Some(&Value::Bool(false))
            && val["baseUrl"].as_str().is_some_and(|s| !s.trim().is_empty());
        let raw_key = val["apiKey"].as_str().unwrap_or_default();
        return RemoteLlmView {
            enabled,
            base_url: val["baseUrl"].as_str().unwrap_or_default().to_owned(),
            model: val["model"]
                .as_str()
                .filter(|m| !m.trim().is_empty())
                .unwrap_or("gemma-4-31b")
                .to_owned(),
            has_api_key: !raw_key.is_empty(),
            api_key_preview: mask_secret(raw_key),
        };
    }
    RemoteLlmView {
        enabled: false,
        base_url: String::new(),
        model: "gemma-4-31b".into(),
        has_api_key: false,
        api_key_preview: String::new(),
    }
}

pub fn read_remote_llm_raw_key(data_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(data_dir.join("remote-llm.json")).ok()?;
    let val: Value = serde_json::from_str(strip_utf8_bom(&text)).ok()?;
    val["apiKey"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

/// Atomically persists `DATA_DIR/remote-llm.json`, preserving unknown fields and untouched keys.
pub fn save_remote_llm(
    data_dir: &Path,
    input: &RemoteLlmUpsertInput,
) -> Result<RemoteLlmView, String> {
    let path = data_dir.join("remote-llm.json");
    let mut obj: Map<String, Value> = if path.is_file() {
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(strip_utf8_bom(&t)).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
    } else {
        Map::new()
    };

    if !input.enabled {
        obj.insert("enabled".into(), Value::Bool(false));
        if !input.base_url.trim().is_empty() {
            obj.insert(
                "baseUrl".into(),
                Value::String(input.base_url.trim().trim_end_matches('/').to_owned()),
            );
        }
        let model = input.model.trim();
        if !model.is_empty() {
            obj.insert("model".into(), Value::String(model.to_owned()));
        }
        let payload = serde_json::to_vec_pretty(&Value::Object(obj))
            .map_err(|e| format!("Failed to serialize remote-llm.json: {e}"))?;
        atomic_write(&path, &payload)
            .map_err(|e| format!("Failed to write remote-llm.json: {e}"))?;
        return Ok(read_remote_llm_view(data_dir));
    }

    let base_url = validate_desktop_base_url(&input.base_url)?;
    let model = input.model.trim();
    if model.is_empty() || model.len() > 256 || model.chars().any(char::is_control) {
        return Err("Remote model ID is invalid.".into());
    }
    obj.remove("enabled");
    obj.insert("baseUrl".into(), Value::String(base_url));
    obj.insert("model".into(), Value::String(model.to_owned()));
    if input.clear_api_key {
        obj.remove("apiKey");
    } else if let Some(new_key) = input.api_key.as_deref().map(str::trim)
        && !new_key.is_empty()
    {
        obj.insert("apiKey".into(), Value::String(new_key.to_owned()));
    }

    let payload = serde_json::to_vec_pretty(&Value::Object(obj))
        .map_err(|e| format!("Failed to serialize remote-llm.json: {e}"))?;
    atomic_write(&path, &payload)
        .map_err(|e| format!("Failed to atomically save remote-llm.json: {e}"))?;
    Ok(read_remote_llm_view(data_dir))
}

pub fn compute_health_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    let root = if trimmed.len() >= 3 && trimmed[trimmed.len() - 3..].eq_ignore_ascii_case("/v1") {
        &trimmed[..trimmed.len() - 3]
    } else {
        trimmed
    };
    format!("{}/health", root.trim_end_matches('/'))
}

/// Probes `<baseUrl>/models` to verify connectivity and discover available model IDs.
pub async fn test_openai_models(
    client: &reqwest::Client,
    base_url: &str,
    api_key: Option<&str>,
) -> ConnectionTestResult {
    let clean_base = match validate_desktop_base_url(base_url) {
        Ok(b) => b,
        Err(msg) => {
            return ConnectionTestResult {
                ok: false,
                http_status: None,
                latency_ms: 0,
                url: base_url.to_owned(),
                models: Vec::new(),
                error: Some(msg),
            };
        }
    };
    let url = format!("{clean_base}/models");
    let started = Instant::now();
    let mut req = client.get(&url).timeout(Duration::from_secs(6));
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        req = req.bearer_auth(key);
    }
    match req.send().await {
        Ok(resp) => {
            let latency_ms = started.elapsed().as_millis() as u64;
            let status = resp.status();
            let code = status.as_u16();
            if !status.is_success() {
                return ConnectionTestResult {
                    ok: false,
                    http_status: Some(code),
                    latency_ms,
                    url,
                    models: Vec::new(),
                    error: Some(format!("HTTP {code}")),
                };
            }
            let body: Value = resp.json().await.unwrap_or(Value::Null);
            let mut models: Vec<String> = body["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m["id"].as_str().map(str::to_owned))
                .collect();
            models.sort();
            models.dedup();
            ConnectionTestResult {
                ok: true,
                http_status: Some(code),
                latency_ms,
                url,
                models,
                error: None,
            }
        }
        Err(err) => ConnectionTestResult {
            ok: false,
            http_status: None,
            latency_ms: started.elapsed().as_millis() as u64,
            url,
            models: Vec::new(),
            error: Some(if err.is_timeout() {
                "Connection timed out (6s)".into()
            } else {
                format!("Connection failed: {err}")
            }),
        },
    }
}

/// Probes Colab gateway `/health` (and optionally `/v1/models`).
pub async fn test_remote_llm_health(
    client: &reqwest::Client,
    base_url: &str,
    api_key: Option<&str>,
) -> ConnectionTestResult {
    let clean_base = match validate_desktop_base_url(base_url) {
        Ok(b) => b,
        Err(msg) => {
            return ConnectionTestResult {
                ok: false,
                http_status: None,
                latency_ms: 0,
                url: base_url.to_owned(),
                models: Vec::new(),
                error: Some(msg),
            };
        }
    };
    let health_url = compute_health_url(&clean_base);
    let started = Instant::now();
    let mut req = client.get(&health_url).timeout(Duration::from_secs(6));
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        req = req.bearer_auth(key);
    }
    match req.send().await {
        Ok(resp) => {
            let latency_ms = started.elapsed().as_millis() as u64;
            let status = resp.status();
            let code = status.as_u16();
            let body: Value = resp.json().await.unwrap_or(Value::Null);
            let body_ok = body.get("ok").and_then(Value::as_bool);
            let ok = status.is_success() && body_ok != Some(false);
            let models = if ok {
                let probe = test_openai_models(client, &clean_base, api_key).await;
                probe.models
            } else {
                Vec::new()
            };
            ConnectionTestResult {
                ok,
                http_status: Some(code),
                latency_ms,
                url: health_url,
                models,
                error: if ok {
                    None
                } else {
                    Some(
                        body["error"]
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("HTTP {code}")),
                    )
                },
            }
        }
        Err(err) => ConnectionTestResult {
            ok: false,
            http_status: None,
            latency_ms: started.elapsed().as_millis() as u64,
            url: health_url,
            models: Vec::new(),
            error: Some(if err.is_timeout() {
                "Timed out checking /health (6s)".into()
            } else {
                format!("Could not reach Colab gateway: {err}")
            }),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_upsert_preserves_other_providers_aliases_fallbacks_keys_and_vault() {
        let dir = tempfile::tempdir().unwrap();
        let vault_path = dir.path().join("modularchat.db.vault");
        let vault_bytes = b"ENCRYPTED_VAULT_SENTINEL_DO_NOT_TOUCH";
        std::fs::write(&vault_path, vault_bytes).unwrap();

        let providers_path = dir.path().join("providers.json");
        std::fs::write(
            &providers_path,
            serde_json::to_string_pretty(&json!({
                "default": "9router",
                "providers": [
                    {
                        "id": "9router",
                        "baseUrl": "http://127.0.0.1:20128/v1",
                        "apiKey": "sk-original-secret-9999",
                        "requestLog": "C:/AppData/9router/data.sqlite",
                        "maxConcurrent": 1
                    },
                    {
                        "id": "openrouter",
                        "baseUrl": "https://openrouter.ai/api/v1",
                        "apiKeyEnv": "OPENROUTER_API_KEY",
                        "models": ["deepseek/deepseek-v4.1-flash"]
                    }
                ],
                "aliases": {
                    "story": { "provider": "openrouter", "model": "deepseek/deepseek-v4.1-flash" }
                },
                "fallbacks": {
                    "cbai/main": { "provider": "openrouter", "model": "deepseek/deepseek-v4.1-flash" }
                },
                "customMetadata": { "owner": "preserved" }
            }))
            .unwrap(),
        )
        .unwrap();

        // Update 9router URL without supplying api_key -> original key & requestLog MUST be preserved!
        let view = upsert_provider(
            dir.path(),
            &ProviderUpsertInput {
                id: "9router".into(),
                base_url: "http://127.0.0.1:20199/v1/".into(),
                api_key: None,
                clear_api_key: false,
                models: vec!["cbai/deepseek-v4.1-flash".into()],
                max_concurrent: Some(2),
                make_default: true,
            },
        )
        .unwrap();

        assert_eq!(view.providers.len(), 2);
        assert_eq!(view.alias_count, 1);
        assert_eq!(view.fallback_count, 1);

        let raw: Value =
            serde_json::from_str(&std::fs::read_to_string(&providers_path).unwrap()).unwrap();
        assert_eq!(raw["providers"][0]["baseUrl"], "http://127.0.0.1:20199/v1");
        assert_eq!(raw["providers"][0]["apiKey"], "sk-original-secret-9999");
        assert_eq!(
            raw["providers"][0]["requestLog"],
            "C:/AppData/9router/data.sqlite"
        );
        assert_eq!(raw["providers"][1]["id"], "openrouter");
        assert_eq!(raw["providers"][1]["apiKeyEnv"], "OPENROUTER_API_KEY");
        assert_eq!(raw["aliases"]["story"]["provider"], "openrouter");
        assert_eq!(raw["fallbacks"]["cbai/main"]["provider"], "openrouter");
        assert_eq!(raw["customMetadata"]["owner"], "preserved");

        // Vault file must remain byte-for-byte identical.
        assert_eq!(std::fs::read(&vault_path).unwrap(), vault_bytes);
    }

    #[test]
    fn remote_llm_save_preserves_existing_key_and_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("remote-llm.json");
        std::fs::write(
            &path,
            json!({
                "baseUrl": "https://old.workers.dev/v1",
                "apiKey": "colab-secret-1234",
                "model": "gemma-4-31b",
                "note": "keep"
            })
            .to_string(),
        )
        .unwrap();

        let view = save_remote_llm(
            dir.path(),
            &RemoteLlmUpsertInput {
                enabled: true,
                base_url: "https://new-gemma.workers.dev/v1/".into(),
                model: "gemma-4-31b-it".into(),
                api_key: None,
                clear_api_key: false,
            },
        )
        .unwrap();
        assert!(view.enabled);
        assert!(view.has_api_key);
        assert_eq!(view.base_url, "https://new-gemma.workers.dev/v1");

        let raw: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["apiKey"], "colab-secret-1234");
        assert_eq!(raw["note"], "keep");
        assert_eq!(raw["model"], "gemma-4-31b-it");
    }

    #[test]
    fn base_url_validator_matches_server_desktop_security_rules() {
        assert!(validate_desktop_base_url("http://127.0.0.1:20128/v1").is_ok());
        assert!(validate_desktop_base_url("http://localhost:8080/v1").is_ok());
        assert!(validate_desktop_base_url("https://openrouter.ai/api/v1").is_ok());
        assert!(validate_desktop_base_url("http://192.168.1.50:20128/v1").is_err());
        assert!(validate_desktop_base_url("https://user:pass@example.com/v1").is_err());
        assert!(validate_desktop_base_url("https://example.com/v1?x=1").is_err());
    }

    #[test]
    fn providers_and_remote_llm_readers_handle_utf8_bom() {
        let dir = tempfile::tempdir().unwrap();
        let providers_raw = format!(
            "\u{feff}{}",
            json!({
                "default": "9router",
                "providers": [{
                    "id": "9router",
                    "baseUrl": "http://127.0.0.1:20128/v1",
                    "apiKey": "sk-bom-test-1234"
                }]
            })
        );
        std::fs::write(dir.path().join("providers.json"), providers_raw.as_bytes()).unwrap();
        let overview = read_providers_overview(dir.path());
        assert!(overview.file_exists);
        assert_eq!(overview.providers.len(), 1);
        assert_eq!(read_provider_raw_key(dir.path(), "9router").as_deref(), Some("sk-bom-test-1234"));

        let remote_raw = format!(
            "\u{feff}{}",
            json!({
                "baseUrl": "https://colab-bom.example.workers.dev/v1",
                "apiKey": "key-bom-5678",
                "model": "gemma-4-31b"
            })
        );
        std::fs::write(dir.path().join("remote-llm.json"), remote_raw.as_bytes()).unwrap();
        let remote = read_remote_llm_view(dir.path());
        assert!(remote.enabled);
        assert_eq!(remote.base_url, "https://colab-bom.example.workers.dev/v1");
        assert_eq!(read_remote_llm_raw_key(dir.path()).as_deref(), Some("key-bom-5678"));
    }
}
