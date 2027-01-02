use crate::{
    Error, Result,
    auth::{self, Auth},
    config::Config,
    generation::{Locks, Manager},
    jobs::Runner,
    local::LocalModels,
    presets, rules, s,
    store::{Request, Store, TurnRequest},
};
use axum::{
    Router,
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, OriginalUri, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{any, get, post},
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::sync::{Notify, broadcast};
use tower_http::services::{ServeDir, ServeFile};

/// Route ids and when they were fetched.
type ModelsCache = Arc<std::sync::Mutex<Option<(std::time::Instant, Vec<String>)>>>;

async fn bootstrap_validation(path: &std::path::Path) -> Option<Value> {
    use tokio::io::AsyncReadExt;
    const LIMIT: usize = 1024 * 1024;
    let file = tokio::fs::File::open(path).await.ok()?;
    if file.metadata().await.ok()?.len() >= LIMIT as u64 {
        return None;
    }
    // Bound the read too: the file may grow after metadata, and invalid files stay optional.
    let mut reader = file.take(LIMIT as u64);
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = reader.read(&mut chunk).await.ok()?;
        if n == 0 {
            return serde_json::from_slice(&bytes).ok();
        }
        if bytes.len() + n >= LIMIT {
            return None;
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
}

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub config: Config,
    pub local: LocalModels,
    pub generation: Manager,
    pub runner: Runner,
    pub auth: Auth,
    pub events: broadcast::Sender<Value>,
    pub locks: Locks,
    pub validation: Value,
    pub providers: crate::providers::RuntimeProviders,
    pub antigravity: crate::antigravity::AntigravityClient,
    pub image_gen: Arc<crate::image_gen::ImageGenService>,
    pub policy: crate::memory_backend::PolicySnapshot,
    mobile_providers: Arc<tokio::sync::Mutex<crate::providers::MobileProviders>>,
    remote_llm: Arc<tokio::sync::Mutex<Option<crate::providers::RemoteLlmConfig>>>,
    configuration_gate: Arc<tokio::sync::Mutex<()>>,
    pub(crate) discovery: Option<Arc<crate::local_discovery::Discovery>>,
    /// Route list as last fetched from the providers (see `models`).
    models_cache: ModelsCache,
    client: reqwest::Client,
    worker: Arc<tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>>,
}
impl AppState {
    pub async fn new(config: Config) -> Result<Self> {
        let store = Store::open_for_config(&config)?;
        store.call(Request::RecoverInterrupted).await?;
        store.call(Request::RequeueJobs).await?;
        if !config.review {
            // No automatic review: releases turns blocked by old flags and the memories that
            // were waiting for review (nothing is deleted; the flags become "dismissed").
            store.call(Request::ReleaseLegacyReview).await?;
        }
        store.call(Request::ImportLegacy).await?;
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .pool_idle_timeout(Duration::from_secs(90))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| Error::new(500, "Cliente HTTP não iniciou."))?;
        let local = LocalModels::new(&config, client.clone())?;
        let mobile_providers = if config.is_android() {
            let value = store.call(Request::LoadMobileProviders).await?;
            if value.is_null() {
                crate::providers::MobileProviders::default()
            } else {
                crate::providers::MobileProviders::parse(&value)?
            }
        } else {
            crate::providers::MobileProviders::default()
        };
        let remote_llm = if config.is_android() {
            mobile_providers
                .providers
                .iter()
                .find(|p| p.id == crate::providers::REMOTE_LLM_PROVIDER_ID)
                .and_then(crate::providers::RemoteLlmConfig::from_mobile_provider)
        } else {
            crate::providers::load_remote_llm(&config.data_dir)?
        };
        let providers = if config.is_android() {
            crate::providers::RuntimeProviders::new_for_android(mobile_providers.runtime()?)
        } else {
            let merged = match (config.providers.as_deref(), remote_llm.as_ref()) {
                (Some(p), Some(r)) => Some(Arc::new(p.with_remote_llm(Some(r)))),
                (Some(_), None) => config.providers.clone(),
                (None, Some(r)) => Some(Arc::new(crate::providers::Providers::from_remote_llm(r))),
                (None, None) => None,
            };
            crate::providers::RuntimeProviders::new(merged)
        };
        let memory_policy = if store.encrypted {
            match store.call(Request::LoadMobilePolicy).await {
                Ok(value) if !value.is_null() => {
                    crate::memory_backend::MemoryPolicy::parse(&value).unwrap_or_else(|_| {
                        crate::memory_backend::MemoryPolicy {
                            mode: crate::memory_backend::MemoryMode::Local,
                            api: None,
                        }
                    })
                }
                _ => {
                    let policy = if config.is_android() {
                        crate::memory_backend::MemoryPolicy::default()
                    } else {
                        crate::memory_backend::MemoryPolicy {
                            mode: crate::memory_backend::MemoryMode::Local,
                            api: None,
                        }
                    };
                    let _ = store.call(Request::SaveMobilePolicy(policy.clone())).await;
                    policy
                }
            }
        } else {
            crate::memory_backend::MemoryPolicy {
                mode: crate::memory_backend::MemoryMode::Local,
                api: None,
            }
        };
        let policy = Arc::new(std::sync::RwLock::new(memory_policy));
        let (events, _) = broadcast::channel(64);
        let jobs = Arc::new(Notify::new());
        let locks = Locks::default();
        let validation = bootstrap_validation(&config.data_dir.join("route-validation.json"))
            .await
            .unwrap_or(json!({"routes":{}}));
        crate::context::set_core_prompt_data_dir(config.data_dir.clone());
        if !config.is_android() {
            presets::load_antigravity_overrides(&config.data_dir);
        }
        let mut generation = Manager::new(
            store.clone(),
            local.clone(),
            client.clone(),
            config.clone(),
            events.clone(),
            jobs.clone(),
        );
        generation.locks = locks.clone();
        generation.providers = providers.clone();
        let antigravity = generation.antigravity.clone();
        let image_gen = generation.image_gen.clone();
        let mut runner = Runner::new(
            store.clone(),
            local.clone(),
            jobs,
            events.clone(),
            config.review,
        );
        runner.set_backends(providers.clone(), policy.clone(), client.clone());
        let auth = Auth::new(store.clone(), config.require_pairing || store.encrypted);
        let worker = Arc::new(tokio::sync::Mutex::new(Some(runner.start())));
        let discovery = config.is_android().then(|| Arc::new(crate::local_discovery::Discovery::new()));
        let state = Self {
            store,
            config,
            local,
            generation,
            runner,
            auth,
            events,
            locks,
            validation,
            providers,
            antigravity,
            image_gen,
            policy,
            mobile_providers: Arc::new(tokio::sync::Mutex::new(mobile_providers)),
            remote_llm: Arc::new(tokio::sync::Mutex::new(remote_llm)),
            configuration_gate: Arc::new(tokio::sync::Mutex::new(())),
            discovery,
            models_cache: Arc::default(),
            client,
            worker,
        };
        state.runner.kick();
        Ok(state)
    }
    pub async fn shutdown(&self) {
        self.generation.shutdown().await;
        self.antigravity.shutdown().await;
        self.runner.stop();
        if let Some(mut worker) = self.worker.lock().await.take()
            && tokio::time::timeout(Duration::from_secs(10), &mut worker)
                .await
                .is_err()
        {
            worker.abort();
            let _ = worker.await;
        }
        let _ = self.local.stop().await;
        let _ = self.store.call(Request::Close).await;
    }
    /// Routes for `/presets` and `/models`: the providers are asked at most once per minute.
    async fn models(&self) -> Result<Vec<String>> {
        self.refresh_discovery().await?;
        const TTL: Duration = Duration::from_secs(60);
        if let Some((at, ids)) = self.models_cache.lock().unwrap().as_ref()
            && at.elapsed() < TTL
        {
            return Ok(ids.clone());
        }
        self.fresh_models().await
    }
    /// Always asks the providers (`/status` reports whether they answer right now) and refreshes the cache.
    async fn fresh_models(&self) -> Result<Vec<String>> {
        self.refresh_discovery().await?;
        let snapshot = self.providers.snapshot();
        let has_antigravity = !self.config.is_android() && self.antigravity.is_available();
        let mut ids: Vec<String> = match snapshot {
            Some(providers) => match providers.models(&self.client).await {
                Ok(ids) => ids,
                Err(_) if self.config.is_android() || has_antigravity => Vec::new(),
                Err(e) => return Err(e),
            },
            None => Vec::new(),
        }
        .into_iter()
        .filter(|id| presets::selectable_route(id))
        .collect();
        if has_antigravity {
            for route in presets::antigravity_routes() {
                if !ids.iter().any(|id| id == &route) {
                    ids.push(route);
                }
            }
        }
        if self.config.is_android() {
            ids.push("mobile-local".into());
        }
        *self.models_cache.lock().unwrap() = Some((std::time::Instant::now(), ids.clone()));
        Ok(ids)
    }
    async fn local_status(&self) -> Result<Value> {
        let discovery = self.refresh_discovery().await?;
        let mut status = self.local.status().await;
        if let Some(discovery) = discovery {
            status["discovery"] = json!(discovery);
        }
        if !self.config.is_android() && !self.local.chat_available() {
            if let Some(model) = crate::memory_backend::MemoryBackend::desktop_upstream_model(
                &self.providers,
                &self.policy.read().unwrap(),
            ) {
                status["chat"]["ok"] = json!(true);
                status["chat"]["model"] = json!(format!("API ({})", model));
                status["chat"]["backend"] = json!("upstream");
                status["chat"]["reason"] =
                    json!("Usando modelo remoto/upstream configurado no provedor.");
            }
        }
        status["memoryPolicy"] = json!(self.policy.read().unwrap().clone());
        status["memoryConcurrency"] = json!(1);
        status["localRoute"] = json!("mobile-local");
        status["providerCount"] = json!(self.mobile_providers.lock().await.providers.len());
        Ok(status)
    }
    /// Demand-driven only. Serialize publication with saved edits so neither can overwrite the other.
    async fn refresh_discovery(&self) -> Result<Option<crate::local_discovery::Snapshot>> {
        if !self.config.is_android() {
            return Ok(None);
        }
        let Some(discovery) = &self.discovery else {
            return Ok(None);
        };
        let _gate = self.configuration_gate.lock().await;
        let (snapshot, changed) = discovery.snapshot().await;
        if changed {
            let saved = self.mobile_providers.lock().await;
            self.providers.set(saved.runtime_with_discovered(snapshot.provider())?);
            *self.models_cache.lock().unwrap() = None;
        }
        Ok(Some(snapshot))
    }
    async fn default_mobile_model(&self) -> String {
        let saved = self.mobile_providers.lock().await;
        // Discovery is never the default or consent for an old/bare route.
        saved.providers.iter()
            .find(|p| saved.default.as_ref() == Some(&p.id))
            .or_else(|| saved.providers.first())
            .and_then(|p| p.models.first().map(|m| format!("mobile-api:{}:{m}", p.id)))
            .unwrap_or_else(|| "mobile-local".into())
    }
    fn require_mobile(&self) -> Result<()> {
        if self.config.is_android() {
            Ok(())
        } else {
            Err(Error::new(
                409,
                "Configuração disponível apenas no host mobile.",
            ))
        }
    }
    async fn resolve_route(&self, body: &Value, current: Option<&Value>) -> Result<Value> {
        match presets::resolve(body, current) {
            Ok(route) => Ok(route),
            Err(original) => {
                let route = body["routeId"].as_str().or(body["model"].as_str()).unwrap_or_default();
                if presets::for_route(route)["id"] != "generic" {
                    return Err(original);
                }
                presets::resolve_available(body, current, &self.models().await?)
            }
        }
    }
    async fn update_providers(&self, body: &Value) -> Result<Value> {
        self.require_mobile()?;
        let _gate = self.configuration_gate.lock().await;
        let mut next = crate::providers::MobileProviders::parse(body)?;
        let mut old = self.mobile_providers.lock().await;
        // Omission preserves a key only for the SAME endpoint. Null explicitly removes it.
        for p in &mut next.providers {
            let key_omitted = body["providers"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|v| v["id"] == p.id)
                .is_some_and(|v| v.get("apiKey").is_none());
            if key_omitted
                && let Some(previous) = old.providers.iter().find(|v| {
                    v.id == p.id
                        && v.base_url.trim_end_matches('/') == p.base_url.trim_end_matches('/')
                })
            {
                p.api_key = previous.api_key.clone();
            }
        }
        let discovered = match &self.discovery {
            Some(discovery) => discovery.cached_provider().await,
            None => None,
        };
        let runtime = next.runtime_with_discovered(discovered)?;
        self.store
            .call(Request::SaveMobileProviders(next.clone()))
            .await?;
        self.providers.set(runtime);
        *old = next;
        *self.remote_llm.lock().await = old
            .providers
            .iter()
            .find(|p| p.id == crate::providers::REMOTE_LLM_PROVIDER_ID)
            .and_then(crate::providers::RemoteLlmConfig::from_mobile_provider);
        *self.models_cache.lock().unwrap() = None;
        self.runner.reset_cooldown();
        Ok(old.redacted())
    }
    async fn get_remote_llm(&self) -> Value {
        self.remote_llm
            .lock()
            .await
            .as_ref()
            .map_or_else(
                crate::providers::RemoteLlmConfig::redacted_empty,
                crate::providers::RemoteLlmConfig::redacted,
            )
    }
    async fn update_remote_llm(&self, body: &Value) -> Result<Value> {
        let _gate = self.configuration_gate.lock().await;
        let mut current = self.remote_llm.lock().await;
        let explicitly_disabled = body.get("enabled") == Some(&Value::Bool(false));
        let next_cfg = if explicitly_disabled {
            None
        } else {
            let raw_base = match body.get("baseUrl") {
                Some(Value::String(raw)) => (!raw.trim().is_empty()).then(|| raw.clone()),
                Some(Value::Null) => None,
                Some(_) => return Err(Error::new(400, "baseUrl inválida.")),
                None => current.as_ref().map(|prev| prev.base_url.clone()),
            };
            match raw_base {
                None => {
                    if body.get("baseUrl").is_some() {
                        None
                    } else {
                        return Err(Error::new(400, "Informe baseUrl do servidor remoto."));
                    }
                }
                Some(base_url) => {
                    let model = match body.get("model") {
                        Some(Value::String(m)) => {
                            let trimmed = m.trim();
                            if trimmed.is_empty() {
                                crate::providers::DEFAULT_REMOTE_LLM_MODEL.to_owned()
                            } else {
                                trimmed.to_owned()
                            }
                        }
                        Some(Value::Null) | None => current
                            .as_ref()
                            .map(|prev| prev.model.clone())
                            .unwrap_or_else(|| crate::providers::DEFAULT_REMOTE_LLM_MODEL.to_owned()),
                        Some(_) => return Err(Error::new(400, "Modelo remoto inválido.")),
                    };
                    let clear_key = body.get("clearKey") == Some(&Value::Bool(true));
                    let api_key = if clear_key {
                        None
                    } else {
                        match body.get("apiKey") {
                            Some(Value::String(k)) if !k.is_empty() => {
                                Some(crate::providers::Secret(k.clone()))
                            }
                            Some(Value::Null) => None,
                            Some(Value::String(_)) | None => current
                                .as_ref()
                                .filter(|prev| {
                                    crate::providers::normalize_base_url(&prev.base_url)
                                        == crate::providers::normalize_base_url(&base_url)
                                })
                                .and_then(|prev| prev.api_key.clone()),
                            Some(_) => return Err(Error::new(400, "Chave de API remota inválida.")),
                        }
                    };
                    let cfg = crate::providers::RemoteLlmConfig {
                        base_url,
                        api_key,
                        model,
                    };
                    cfg.validate()?;
                    Some(crate::providers::RemoteLlmConfig {
                        base_url: cfg.base_url.trim_end_matches('/').to_owned(),
                        ..cfg
                    })
                }
            }
        };
        if self.config.is_android() {
            let mut mobile = self.mobile_providers.lock().await;
            let mut next_mobile = mobile.clone();
            next_mobile
                .providers
                .retain(|p| p.id != crate::providers::REMOTE_LLM_PROVIDER_ID);
            if let Some(cfg) = next_cfg.as_ref() {
                next_mobile.providers.push(cfg.to_mobile_provider());
            }
            if next_mobile.default.as_deref() == Some(crate::providers::REMOTE_LLM_PROVIDER_ID)
                && next_cfg.is_none()
            {
                next_mobile.default = next_mobile.providers.first().map(|p| p.id.clone());
            }
            let discovered = match &self.discovery {
                Some(discovery) => discovery.cached_provider().await,
                None => None,
            };
            let runtime = next_mobile.runtime_with_discovered(discovered)?;
            self.store
                .call(Request::SaveMobileProviders(next_mobile.clone()))
                .await?;
            self.providers.set(runtime);
            *mobile = next_mobile;
        } else {
            crate::providers::save_remote_llm(&self.config.data_dir, next_cfg.as_ref())?;
            let next_providers = match next_cfg.as_ref() {
                Some(cfg) => {
                    let updated = self
                        .providers
                        .snapshot()
                        .map(|cur| cur.with_remote_llm(Some(cfg)))
                        .unwrap_or_else(|| crate::providers::Providers::from_remote_llm(cfg));
                    Some(Arc::new(updated))
                }
                None => self
                    .providers
                    .snapshot()
                    .map(|cur| cur.with_remote_llm(None))
                    .filter(|p| !p.is_empty())
                    .map(Arc::new),
            };
            self.providers.set(next_providers);
        }
        *current = next_cfg;
        *self.models_cache.lock().unwrap() = None;
        self.runner.reset_cooldown();
        let _ = self.events.send(json!({"type":"providers"}));
        Ok(current.as_ref().map_or_else(
            crate::providers::RemoteLlmConfig::redacted_empty,
            crate::providers::RemoteLlmConfig::redacted,
        ))
    }
    async fn update_policy(&self, body: &Value) -> Result<Value> {
        let _gate = self.configuration_gate.lock().await;
        let policy = crate::memory_backend::MemoryPolicy::parse(body)?;
        policy.check_destination(&self.providers)?;
        if self.store.encrypted {
            self.store
                .call(Request::SaveMobilePolicy(policy.clone()))
                .await?;
        }
        *self.policy.write().unwrap() = policy.clone();
        self.runner.reset_cooldown();
        Ok(json!({"memoryPolicy":policy,"concurrency":1}))
    }
    fn changed(&self, c: &str, kind: &str, value: &Value) {
        let _ = self
            .events
            .send(json!({"convId":c,"type":kind,"revision":value["revision"]}));
        self.runner.kick();
    }
}
const FAVICON_DARK_ICO: &[u8] = include_bytes!("../../assets/pierogi-dark.ico");
const FAVICON_LIGHT_ICO: &[u8] = include_bytes!("../../assets/pierogi-light.ico");

fn read_pc_app_icon(data_dir: &std::path::Path) -> &'static str {
    if let Ok(raw) = std::fs::read_to_string(data_dir.join("app-icon.txt"))
        && raw.trim().eq_ignore_ascii_case("light")
    {
        return "light";
    }
    "dark"
}

async fn serve_favicon(State(state): State<AppState>) -> Response {
    let icon = if state.config.is_android() {
        "dark"
    } else {
        read_pc_app_icon(&state.config.data_dir)
    };
    let bytes = if icon == "light" {
        FAVICON_LIGHT_ICO
    } else {
        FAVICON_DARK_ICO
    };
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("image/x-icon")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        bytes,
    )
        .into_response()
}

pub fn router(state: AppState) -> Router {
    let static_service = ServeDir::new(&state.config.dist)
        .not_found_service(ServeFile::new(state.config.dist.join("index.html")));
    Router::new()
        .route("/favicon.ico", get(serve_favicon))
        .route(
            "/api/import",
            post(dispatch).layer(DefaultBodyLimit::max(crate::store::IMPORT_LIMIT)),
        )
        .route(
            "/api/sync/delta",
            any(dispatch).layer(DefaultBodyLimit::max(crate::store::sync::MAX_BYTES)),
        )
        .route("/api/{*path}", any(dispatch))
        .fallback_service(static_service)
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}
fn is_builtin_local_device_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "android local"
            | "local android"
            | "host android"
            | "host local"
            | "aparelho android"
            | "android host"
            | "local"
    )
}

fn detect_pc_hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ModularChat-PC".to_owned())
}

fn detect_primary_lan_ipv4() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("1.1.1.1:80").ok()?;
    let std::net::IpAddr::V4(ip) = socket.local_addr().ok()?.ip() else {
        return None;
    };
    if ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() || ip.is_broadcast() || ip.is_multicast() {
        return None;
    }
    let [a, b, _, _] = ip.octets();
    if a == 100 && (64..=127).contains(&b) {
        return None;
    }
    Some(ip.to_string())
}

#[cfg(windows)]
fn lookup_mac_for_ipv4(target_ip: &str) -> Option<String> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersInfo, IP_ADAPTER_INFO, IP_ADDR_STRING,
    };

    let mut buf_len: u32 = 0;
    let rc = unsafe { GetAdaptersInfo(std::ptr::null_mut(), &mut buf_len) };
    if (rc != ERROR_BUFFER_OVERFLOW && rc != ERROR_SUCCESS) || buf_len == 0 {
        return None;
    }
    let mut buffer = vec![0u8; buf_len as usize];
    let rc = unsafe { GetAdaptersInfo(buffer.as_mut_ptr().cast::<IP_ADAPTER_INFO>(), &mut buf_len) };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let mut ptr = buffer.as_ptr().cast::<IP_ADAPTER_INFO>();
    while !ptr.is_null() {
        let adapter = unsafe { &*ptr };
        let mut ip_ptr: *const IP_ADDR_STRING = &adapter.IpAddressList;
        let mut matched = false;
        while !ip_ptr.is_null() {
            let ip_node = unsafe { &*ip_ptr };
            let raw = &ip_node.IpAddress.String;
            let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
            let ip_bytes: Vec<u8> = raw[..end].iter().map(|&b| b as u8).collect();
            if String::from_utf8_lossy(&ip_bytes).trim() == target_ip {
                matched = true;
                break;
            }
            ip_ptr = ip_node.Next;
        }
        if matched {
            let len = (adapter.AddressLength as usize).min(adapter.Address.len());
            if len >= 6 && !adapter.Address[..6].iter().all(|&b| b == 0) {
                let a = &adapter.Address[..6];
                return Some(format!(
                    "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                    a[0], a[1], a[2], a[3], a[4], a[5]
                ));
            }
            return None;
        }
        ptr = adapter.Next;
    }
    None
}

#[cfg(not(windows))]
fn lookup_mac_for_ipv4(_target_ip: &str) -> Option<String> {
    None
}

const PC_HOST_IDENTITY_TTL: Duration = Duration::from_secs(30);
pub const TCP_KEEPALIVE_TIME: Duration = Duration::from_secs(45);
pub const TCP_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
pub const EVENTS_SSE_KEEPALIVE: Duration = Duration::from_secs(45);

#[derive(Clone, Debug, PartialEq, Eq)]
struct PcHostIdentity {
    host_name: String,
    lan_ip: Option<String>,
    mac_address: Option<String>,
}

static PC_HOST_IDENTITY_CACHE: std::sync::OnceLock<
    std::sync::RwLock<Option<(std::time::Instant, PcHostIdentity)>>,
> = std::sync::OnceLock::new();

fn pc_host_identity_cache() -> &'static std::sync::RwLock<Option<(std::time::Instant, PcHostIdentity)>> {
    PC_HOST_IDENTITY_CACHE.get_or_init(|| std::sync::RwLock::new(None))
}

fn detect_pc_host_identity() -> PcHostIdentity {
    let host_name = detect_pc_hostname();
    let lan_ip = detect_primary_lan_ipv4();
    let mac_address = lan_ip.as_deref().and_then(lookup_mac_for_ipv4);
    PcHostIdentity {
        host_name,
        lan_ip,
        mac_address,
    }
}

fn get_or_refresh_identity(
    cache: &std::sync::RwLock<Option<(std::time::Instant, PcHostIdentity)>>,
    ttl: Duration,
    detect: impl FnOnce() -> PcHostIdentity,
) -> PcHostIdentity {
    if let Ok(guard) = cache.read()
        && let Some((at, ref identity)) = *guard
        && at.elapsed() < ttl
    {
        return identity.clone();
    }
    if let Ok(mut guard) = cache.write() {
        if let Some((at, ref identity)) = *guard
            && at.elapsed() < ttl
        {
            return identity.clone();
        }
        let identity = detect();
        *guard = Some((std::time::Instant::now(), identity.clone()));
        return identity;
    }
    detect()
}

fn cached_pc_host_identity() -> PcHostIdentity {
    get_or_refresh_identity(
        pc_host_identity_cache(),
        PC_HOST_IDENTITY_TTL,
        detect_pc_host_identity,
    )
}

fn attach_pc_host_identity(target: &mut Value) {
    let identity = cached_pc_host_identity();
    target["hostName"] = json!(identity.host_name);
    if let Some(ip) = identity.lan_ip {
        if let Some(mac) = identity.mac_address {
            target["macAddress"] = json!(mac);
        }
        target["lanIp"] = json!(ip);
    }
}

pub fn configure_accepted_tcp(stream: &tokio::net::TcpStream) {
    let _ = stream.set_nodelay(true);
    let keepalive = socket2::TcpKeepalive::new()
        .with_time(TCP_KEEPALIVE_TIME)
        .with_interval(TCP_KEEPALIVE_INTERVAL);
    let _ = socket2::SockRef::from(stream).set_tcp_keepalive(&keepalive);
}

fn configure_accepted_tcp_mut(stream: &mut tokio::net::TcpStream) {
    configure_accepted_tcp(stream);
}

/// Wraps a Tokio `TcpListener` using Axum's `TapIo` so `ConnectInfo<SocketAddr>` keeps working
/// while every accepted socket gets `TCP_NODELAY` and OS-level TCP keepalive.
pub fn keepalive_listener(
    listener: tokio::net::TcpListener,
) -> axum::serve::TapIo<tokio::net::TcpListener, fn(&mut tokio::net::TcpStream)> {
    use axum::serve::ListenerExt as _;
    listener.tap_io(configure_accepted_tcp_mut as fn(&mut tokio::net::TcpStream))
}

/// True when `event` revokes the device `me` (the authenticated caller of an open event stream).
fn revokes(event: Option<&Value>, me: &Value) -> bool {
    !me.is_null()
        && event.is_some_and(|e| {
            e["type"] == "devices"
                && (e["revoked"] == *me
                    || e["revokedIds"]
                        .as_array()
                        .is_some_and(|ids| ids.iter().any(|id| id == me)))
        })
}
/// Routes served without a credential. `pair/start` hands out the pairing code to this machine only;
/// on Android every installed app is loopback, so there it would let any app pair and read the chats.
fn public_path(path: &str, loopback: bool, android: bool) -> bool {
    matches!(path, "/api/health" | "/api/pair" | "/api/pair/info")
        || (path == "/api/pair/start" && loopback && !android)
        || !path.starts_with("/api/")
}
async fn guard(
    State(state): State<AppState>,
    mut request: axum::extract::Request,
    next: Next,
) -> Response {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|v| v.0);
    let Some(peer) = peer else {
        return Error::new(403, "Endereço do cliente indisponível.").into_response();
    };
    if !auth::private(peer.ip()) {
        return Error::new(403, "Acesso permitido apenas pela rede local.").into_response();
    }
    // DNS rebinding: a page on an attacker's name re-resolved to this machine would pass the
    // Origin==Host check below, so the Host name itself must be one this server answers to.
    let host_ok = request.headers().get("host")
        .map_or(true, |h| h.to_str().is_ok_and(auth::host_allowed));
    if !host_ok {
        return Error::new(403, "Host não permitido.").into_response();
    }
    let origin = request
        .headers()
        .get("origin")
        .and_then(|h| h.to_str().ok())
        .map(str::to_owned);
    if let Some(origin) = &origin {
        let host = request
            .headers()
            .get("host")
            .and_then(|h| h.to_str().ok())
            .unwrap_or_default();
        let parsed = reqwest::Url::parse(origin);
        let allowed = matches!(
            origin.as_str(),
            "capacitor://localhost" | "http://localhost" | "https://localhost"
        ) || parsed.is_ok_and(|u| {
            u.host_str().is_some_and(|h| {
                format!(
                    "{h}{}",
                    u.port().map(|p| format!(":{p}")).unwrap_or_default()
                ) == host
                    || auth::loopback(peer.ip()) && matches!(h, "localhost" | "127.0.0.1" | "[::1]")
            })
        });
        if !allowed {
            return Error::new(403, "Origem não permitida.").into_response();
        }
        if request.method() == Method::OPTIONS {
            return cors(StatusCode::NO_CONTENT.into_response(), origin);
        }
    }
    let path = request.uri().path();
    let public = public_path(path, auth::loopback(peer.ip()), state.config.is_android());
    let local_control = path.starts_with("/api/local/");
    let sync_control = path.starts_with("/api/sync/");
    if !public
        && (local_control || sync_control
            || state.auth.required && (state.store.encrypted || !auth::loopback(peer.ip())))
    {
        let token = request
            .headers()
            .get("authorization")
            .and_then(|h| h.to_str().ok())
            .and_then(|t| t.strip_prefix("Bearer "))
            .or_else(|| {
                request
                    .headers()
                    .get("cookie")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| {
                        v.split(';')
                            .find_map(|item| item.trim().strip_prefix("mc_session="))
                    })
            })
            .unwrap_or_default();
        match state.auth.verify(token).await {
            Ok(device) if !device.is_null() => {
                request.extensions_mut().insert(device);
            }
            Ok(_) => {
                let r = Error::new(401, "Aparelho não pareado.")
                    .extra("code", "UNPAIRED")
                    .into_response();
                return if let Some(origin) = origin {
                    cors(r, &origin)
                } else {
                    r
                };
            }
            Err(e) => return e.into_response(),
        }
    }
    let response = next.run(request).await;
    if let Some(origin) = origin {
        cors(response, &origin)
    } else {
        response
    }
}
fn cors(mut r: Response, origin: &str) -> Response {
    let h = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(origin) {
        h.insert("access-control-allow-origin", v);
    }
    for (k, v) in [
        ("vary", "Origin"),
        (
            "access-control-allow-headers",
            "Authorization, Content-Type",
        ),
        (
            "access-control-allow-methods",
            "GET,POST,PUT,PATCH,DELETE,OPTIONS",
        ),
        ("access-control-max-age", "600"),
        ("access-control-allow-credentials", "true"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    r
}
fn response(value: Value, status: u16) -> Response {
    let mut result = (StatusCode::from_u16(status).unwrap(), axum::Json(value)).into_response();
    result
        .headers_mut()
        .insert("cache-control", HeaderValue::from_static("no-store"));
    result
}
fn checked_id(id: &str) -> Result<String> {
    if id.len() < 20 || id.len() > 40 || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err(Error::new(400, "ID de chat inválido."));
    }
    Ok(id.into())
}
pub async fn write_character(store: &Store, config: &Config, c: &str, text: &str) -> Result<()> {
    checked_id(c)?;
    if store.encrypted {
        store
            .call(Request::WritePrivateCharacter {
                conv_id: c.into(),
                text: text.into(),
            })
            .await?;
        return Ok(());
    }
    let dir = config.data_dir.join("chats").join(c);
    tokio::fs::create_dir_all(&dir).await?;
    let resolved = dir.canonicalize()?;
    if !resolved.starts_with(config.data_dir.canonicalize()?) {
        return Err(Error::new(400, "Pasta da ficha fora do DATA_DIR."));
    }
    let file = dir.join("character.txt");
    if file.exists()
        && (file.symlink_metadata()?.file_type().is_symlink()
            || crate::config::hard_links(&file)? > 1)
    {
        return Err(Error::new(400, "Ficha não pode ser um link."));
    }
    let tmp = dir.join(format!(".character-{}.tmp", crate::id()));
    tokio::fs::write(&tmp, text).await?;
    if let Err(e) = tokio::fs::rename(&tmp, &file).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(e.into());
    }
    Ok(())
}
pub async fn sync_character(store: &Store, config: &Config, c: &str) -> Result<bool> {
    checked_id(c)?;
    // Mirrored cards are canonical in the transactional Store. An older protected/plain
    // sidecar must never restore the pre-sync revision on the next generation.
    if !store.call(Request::SyncCharacterSource(c.into())).await?.is_null() {
        return Ok(false);
    }
    let conv = store.call(Request::GetMeta(c.to_owned())).await?;
    if store.encrypted {
        let value = store.call(Request::ReadPrivateCharacter(c.into())).await?;
        if value.is_null() {
            write_character(store, config, c, &s(&conv, "prompt")).await?;
            return Ok(false);
        }
        let text = value
            .as_str()
            .ok_or_else(|| Error::new(409, "Ficha protegida inválida."))?;
        if text == s(&conv, "prompt") {
            return Ok(false);
        }
        store
            .call(Request::SetCharacter {
                conv_id: c.into(),
                text: text.into(),
                source: "external".into(),
            })
            .await?;
        return Ok(true);
    }
    let file = config.data_dir.join("chats").join(c).join("character.txt");
    if !file.exists() {
        write_character(store, config, c, &s(&conv, "prompt")).await?;
        return Ok(false);
    }
    if file.symlink_metadata()?.file_type().is_symlink()
        || crate::config::hard_links(&file)? > 1
    {
        return Err(Error::new(400, "Ficha não pode ser um link."));
    }
    if file.metadata()?.len() > 800000 {
        return Err(Error::new(422, "Personalização grande demais."));
    }
    let text = tokio::fs::read_to_string(file).await?;
    if text == s(&conv, "prompt") {
        return Ok(false);
    }
    store
        .call(Request::SetCharacter {
            conv_id: c.to_owned(),
            text,
            source: "file".into(),
        })
        .await?;
    store
        .call(Request::EnqueueJob(json!({"convId":c,"kind":"cast"})))
        .await?;
    Ok(true)
}
async fn persona(state: &AppState, body: &Value) -> Result<Value> {
    let list = state.store.call(Request::Personas).await?;
    if let Some(id) = body["personaId"].as_str().filter(|s| !s.is_empty()) {
        return list
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["id"] == id)
            .cloned()
            .ok_or_else(|| Error::new(404, "Perfil de persona não encontrado."));
    }
    if let Some(name) = body["persona"].as_str().filter(|s| !s.trim().is_empty()) {
        return Ok(json!({"name":rules::clip(name.trim(),60),"description":""}));
    }
    Ok(list
        .as_array()
        .and_then(|a| a.first())
        .cloned()
        .unwrap_or(json!({"name":"Alex","description":""})))
}
async fn dispatch(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    device: Option<axum::Extension<Value>>,
    body: Bytes,
) -> Result<Response> {
    let path = uri.path().trim_start_matches("/api/");
    let seg = path.split('/').collect::<Vec<_>>();
    let mut b = if body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice::<Value>(&body).map_err(|_| Error::new(400, "JSON inválido."))?
    };
    if !b.is_object() {
        return Err(Error::new(400, "Objeto JSON esperado."));
    }
    let mut query = uri
        .query()
        .map(|q| {
            reqwest::Url::parse(&format!("http://f/?{q}"))
                .map(|u| {
                    u.query_pairs()
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .collect::<std::collections::HashMap<_, _>>()
                })
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let get = method == Method::GET;
    let post = method == Method::POST;
    let put = method == Method::PUT;
    let delete = method == Method::DELETE;
    let mut status = 200;
    let out = match seg.as_slice() {
        ["sync", "status"] if get => {
            // Only an explicit connection handshake preempts memory; periodic polling remains passive.
            let pause_memory = query.remove("pauseMemory").is_some_and(|value| value == "1");
            query.remove("observe"); // Compatibility with clients that already request passive observation.
            let _memory_pause = if pause_memory { Some(state.runner.pause_for_sync().await) } else { None };
            let mut out=state.store.call(Request::SyncStatus(crate::store::sync::query(&query, false)?)).await?;
            out["embeddingFingerprint"]=json!(state.local.fingerprint().await);
            out
        }
        ["sync", "delta"] if get || post => {
            let _memory_pause = state.runner.pause_for_sync().await;
            let value = if get { crate::store::sync::query(&query, true)? } else { b };
            let out = state.store.call(Request::SyncDelta {
                value,
                embedding_model: state.local.fingerprint().await,
            }).await?;
            if out["code"] == "CONFLICT" {
                status = 409;
            }
            for c in out["accepted"].as_array().into_iter().flatten().filter_map(|v| v["convId"].as_str()) {
                state.changed(c, "synced", &json!({"id":c}));
            }
            out
        }
        ["health"] if get => {
            let mut out = json!({"ok":true,"name":"modularchat","version":2,"release":"2.7.2","runtime":"rust","encrypted":state.store.encrypted});
            if !state.config.is_android() {
                attach_pc_host_identity(&mut out);
                out["appIcon"] = json!(read_pc_app_icon(&state.config.data_dir));
            }
            out
        }
        ["status"] if get => {
            let models = state.fresh_models().await;
            json!({"db":state.store.call(Request::Status).await?,"local":state.local_status().await?,"jobs":state.runner.state().await,"router":match models{Ok(m)=>json!({"ok":true,"models":m.len()}),Err(e)=>json!({"ok":false,"error":e.message})},"generating":state.generation.busy_ids().await,"time":crate::now()})
        }
        ["local", "status"] if get => state.local_status().await?,
        ["local", "discovery"] if get => {
            state.require_mobile()?;
            json!(state.refresh_discovery().await?)
        }
        ["local", "providers"] if get => {
            state.require_mobile()?;
            let discovery = state.refresh_discovery().await?;
            let mut out = state.mobile_providers.lock().await.redacted();
            out["discovery"] = json!(discovery);
            out
        }
        ["local", "providers"] if put => state.update_providers(&b).await?,
        ["remote-llm"] if get => state.get_remote_llm().await,
        ["remote-llm"] if put => state.update_remote_llm(&b).await?,
        ["antigravity", "status"] if get => state.antigravity.status().await,
        ["antigravity", "login"] if post => {
            let out = state.antigravity.start_login().await?;
            *state.models_cache.lock().unwrap() = None;
            let _ = state.events.send(json!({"type":"providers"}));
            out
        }
        ["remote-llm", "health"] if get => {
            let cfg = state.remote_llm.lock().await.clone();
            match cfg {
                Some(cfg) => {
                    let health = crate::providers::check_remote_health(
                        &state.client,
                        &cfg.base_url,
                        cfg.api_key.as_ref().map(|k| k.0.as_str()),
                    )
                    .await;
                    if health["ok"] != true {
                        status = 503;
                    }
                    health
                }
                None => {
                    status = 503;
                    json!({
                        "ok": false,
                        "httpStatus": Value::Null,
                        "latencyMs": 0,
                        "url": Value::Null,
                        "error": "URL do Colab não configurada."
                    })
                }
            }
        }
        ["local", "policy"] if get => {
            json!({"memoryPolicy":state.policy.read().unwrap().clone(),"concurrency":1})
        }
        ["local", "policy"] if put || post => state.update_policy(&b).await?,
        ["local", "activate"] if post => {
            status = 202;
            let out = state.local.activate().await?;
            state.runner.reset_cooldown();
            out
        }
        ["local", "standby"] if post => state.local.standby().await?,
        ["local", "models", "download"] if post => {
            state.require_mobile()?;
            let kind = b["model"]
                .as_str()
                .or_else(|| query.get("model").map(|s| s.as_str()))
                .unwrap_or("all");
            status = 202;
            if kind == "all" {
                let out = state.local.activate().await?;
                state.runner.reset_cooldown();
                out
            } else {
                state.local.download_model(kind).await?
            }
        }
        ["local", "models", "delete"] if post || delete => {
            state.require_mobile()?;
            let kind = b["model"].as_str().or_else(|| query.get("model").map(|s| s.as_str())).unwrap_or("");
            state.local.delete_model(kind).await?
        }
        ["local", "models", kind] if delete => {
            state.require_mobile()?;
            state.local.delete_model(kind).await?
        }
        ["pair", "info"] if get => {
            json!({"required":state.auth.required,"loopback":auth::loopback(peer.ip())})
        }
        ["pair", "start"] if post => state.auth.start().await,
        ["pair"] if post => {
            status = 201;
            let mut paired = state.auth.pair(&b, peer.ip()).await?;
            if !state.config.is_android() {
                attach_pc_host_identity(&mut paired);
            }
            let _ = state.events.send(json!({"type":"devices"}));
            paired
        }
        ["privacy", "cache-key"] if get => state.store.call(Request::PrivacyKey).await?,
        ["devices"] if get => {
            let current_id = device
                .as_ref()
                .map(|d| d.0["id"].clone())
                .unwrap_or(Value::Null);
            json!({
                "devices": state.store.call(Request::Devices).await?,
                "currentDeviceId": current_id,
            })
        }
        ["devices", "prune"] if post => {
            if state.config.is_android() {
                return Err(Error::new(
                    403,
                    "O host Android embutido não pode ser removido.",
                )
                .extra("code", "PROTECTED_LOCAL_HOST"));
            }
            let keep_id = device
                .as_ref()
                .and_then(|d| d.0["id"].as_str())
                .map(str::to_owned);
            let pruned = state
                .store
                .call(Request::RevokeOtherDevices {
                    keep_id: keep_id.clone(),
                })
                .await?;
            state.auth.invalidate_cache();
            let devices = state.store.call(Request::Devices).await?;
            let _ = state.events.send(json!({
                "type": "devices",
                "revokedIds": pruned["revokedIds"],
            }));
            json!({
                "ok": true,
                "revoked": pruned["revoked"],
                "devices": devices,
                "currentDeviceId": keep_id,
            })
        }
        ["devices", id] if delete => {
            if id.eq_ignore_ascii_case("local") {
                return Err(Error::new(
                    403,
                    "O host Android embutido não pode ser removido.",
                )
                .extra("code", "PROTECTED_LOCAL_HOST"));
            }
            if state.config.is_android() {
                let existing = state.store.call(Request::Devices).await?;
                let protected = existing
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|d| d["id"].as_str() == Some(*id))
                    .is_some_and(|d| {
                        is_builtin_local_device_name(d["name"].as_str().unwrap_or_default())
                    });
                if protected {
                    return Err(Error::new(
                        403,
                        "O host Android embutido não pode ser removido.",
                    )
                    .extra("code", "PROTECTED_LOCAL_HOST"));
                }
            }
            state
                .store
                .call(Request::RevokeDevice((*id).into()))
                .await?;
            state.auth.invalidate_device(id);
            let devices = state.store.call(Request::Devices).await?;
            let current_id = device
                .as_ref()
                .map(|d| d.0["id"].clone())
                .unwrap_or(Value::Null);
            // `revoked` ends that device's open event stream (auth only runs when a request starts).
            let _ = state.events.send(json!({"type":"devices","revoked":id}));
            json!({"ok":true,"devices":devices,"currentDeviceId":current_id})
        }
        ["presets"] if get => {
            let ids = state.models().await.unwrap_or_default();
            json!({"presets":presets::public(&ids,&state.validation),"validation":state.validation})
        }
        ["models"] if get => {
            let ids = state.models().await?;
            let default = if state.config.is_android() {
                state.default_mobile_model().await
            } else {
                crate::antigravity::DEFAULT_ANTIGRAVITY_ROUTE.into()
            };
            json!({"models":ids,"default":default,"presets":presets::public(&ids,&state.validation),"routes":ids.iter().map(|id|json!({"id":id,"presetId":presets::for_route(id)["id"]})).collect::<Vec<_>>()})
        }
        ["validation"] if get => state.validation.clone(),
        ["image-gen", "status"] if get => state.image_gen.status_json(),
        ["events"] if get => {
            let me = device.map(|d| d.0["id"].clone()).unwrap_or(Value::Null);
            let stream = tokio_stream::wrappers::BroadcastStream::new(state.events.subscribe())
                .take_while(move |event| std::future::ready(!revokes(event.as_ref().ok(), &me)))
                .map(|event| {
                    Ok::<_, std::convert::Infallible>(
                        Event::default().data(
                            event
                                .unwrap_or_else(|_| json!({"type":"resync"}))
                                .to_string(),
                        ),
                    )
                });
            return Ok(Sse::new(stream)
                .keep_alive(KeepAlive::new().interval(EVENTS_SSE_KEEPALIVE))
                .into_response());
        }
        ["personas"] if get => json!({"personas":state.store.call(Request::Personas).await?}),
        ["personas"] if post => {
            b.as_object_mut()
                .ok_or_else(|| Error::new(400, "Objeto esperado."))?
                .remove("id");
            status = 201;
            state.store.call(Request::SavePersona(b)).await?
        }
        ["personas", id] if put => {
            b["id"] = json!(id);
            state.store.call(Request::SavePersona(b)).await?
        }
        ["personas", id] if delete => {
            state
                .store
                .call(Request::DeletePersona((*id).into()))
                .await?
        }
        ["chats"] if get => {
            json!({"chats":state.store.call(Request::ListConversations{archived:query.get("archived").is_some_and(|v|v=="1"),query:query.get("q").cloned().unwrap_or_default()}).await?})
        }
        ["chats"] if post => {
            if state.config.is_android()
                && ["routeId", "model", "presetId"]
                    .iter()
                    .all(|k| b.get(*k).is_none())
            {
                b["routeId"] = json!("mobile-local");
                b["presetId"] = json!("mobile-local");
            }
            let route = state.resolve_route(&b, None).await?;
            let persona = persona(&state, &b).await?;
            b["persona"] = persona["name"].clone();
            if !b["settings"].is_object() {
                b["settings"] = json!({});
            }
            if persona["id"].is_string() {
                b["settings"]["personaId"] = persona["id"].clone();
            }
            for k in ["routeId", "presetId", "effort"] {
                b[k] = route[k].clone();
            }
            b.as_object_mut().unwrap().remove("id");
            b["prompt"] = json!(rules::clip(
                b["prompt"].as_str().unwrap_or_default(),
                200000
            ));
            let mut chat = state.store.call(Request::CreateConversation(b)).await?;
            let c = s(&chat, "id");
            write_character(&state.store, &state.config, &c, &s(&chat, "prompt")).await?;
            state.store.call(Request::SaveCast{conv_id:c.clone(),value:json!({"name":chat["persona"],"kind":"user","source":"manual","description":persona["description"]})}).await?;
            state.store.call(Request::ReanalyzeCast(c.clone())).await?;
            state
                .store
                .call(Request::EnqueueJob(json!({"convId":c,"kind":"cast"})))
                .await?;
            state.changed(&c, "created", &chat);
            chat["history"] = json!([]);
            status = 201;
            chat
        }
        ["history"] if delete => {
            let mut busy = Vec::new();
            for c in state.generation.busy_ids().await {
                let conv = state.store.call(Request::GetMeta(c.clone())).await?;
                busy.push(json!({"id":c,"name":conv["name"]}));
            }
            if !busy.is_empty() {
                return Err(Error::new(
                    409,
                    format!(
                        "Aguarde terminar: {}",
                        busy.iter()
                            .map(|v| s(v, "name"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                )
                .extra("busy", json!(busy)));
            }
            let out = state.store.call(Request::ClearAll).await?;
            let _ = state.events.send(json!({"type":"cleared"}));
            out
        }
        ["trash"] if get => json!({"items":state.store.call(Request::Trash).await?,"days":30}),
        ["settings", "global"] if get => {
            json!({"settings":state.store.call(Request::GlobalSettings).await?,"limits":{"botCharsMin":500,"botCharsMax":8000,"monologueCharsMin":100,"monologueCharsMax":2000,"contentMax":1500,"tempMin":0.2,"tempMax":1.4}})
        }
        ["settings", "global"] if put => {
            let settings = state
                .store
                .call(Request::SetGlobalSettings(b.clone()))
                .await?;
            let _ = state.events.send(json!({"type":"settings"}));
            json!({"settings":settings})
        }
        ["trash", "purge"] if post => {
            let busy = state.generation.busy().await;
            if b["all"] == true && !busy.is_empty() {
                return Err(Error::new(
                    409,
                    "Há resposta em andamento; tente de novo quando terminar.",
                ));
            }
            let out = state.store.call(Request::PurgeTrash(b.clone())).await?;
            let mut done = out.clone();
            done["ok"] = json!(true);
            done
        }
        ["trash", "restore"] if post => {
            let c = checked_id(&s(
                &b,
                if b["type"] == "conversation" {
                    "id"
                } else {
                    "convId"
                },
            ))?;
            let out = if b["type"] == "conversation" {
                state
                    .store
                    .call(Request::RestoreConversation(c.clone()))
                    .await?
            } else {
                state
                    .store
                    .call(Request::RestoreBatch {
                        conv_id: c.clone(),
                        batch: s(&b, "batch"),
                    })
                    .await?
            };
            state.changed(&c, "restored", &out);
            out
        }
        ["search"] if get => {
            state
                .store
                .call(Request::Search {
                    query: query.get("q").cloned().unwrap_or_default(),
                    conv_id: query.get("chat").cloned(),
                    limit: 40,
                })
                .await?
        }
        ["export"] if get => {
            let data = state.store.call(Request::Export(None)).await?;
            if state.store.encrypted {
                state.store.call(Request::ProtectExport(data)).await?
            } else {
                data
            }
        }
        ["import"] if post => {
            if b["format"] == "modularchat-encrypted-export" {
                b = state.store.call(Request::DecryptImport(b)).await?;
            }
            let out = state.store.call(Request::Import(b)).await?;
            for c in out["imported"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let chat = state.store.call(Request::GetConversation(c.into())).await?;
                write_character(&state.store, &state.config, c, &s(&chat, "prompt")).await?;
                state.changed(c, "created", &chat);
            }
            status = 201;
            out
        }
        ["backup"] if post => state.store.call(Request::Backup).await?,
        ["chats", id, rest @ ..] => {
            let c = checked_id(id)?;
            if rest == ["message"] && post {
                b["convId"] = json!(c);
                if b["mode"] == "edit" && b["targetId"].is_null() {
                    b["targetId"] = b["messageId"].clone();
                }
                let req: TurnRequest =
                    serde_json::from_value(b).map_err(|_| Error::new(400, "Modo inválido."))?;
                let (generation, replay) = state.generation.start(req).await?;
                return Ok(state
                    .generation
                    .stream(generation, 0, replay)
                    .await?
                    .into_response());
            }
            if let ["generations", gid, "stream"] = rest
                && get
            {
                let generation = if let Some(g) = state.generation.get(&c, Some(gid)).await {
                    g
                } else {
                    state.generation.persisted(&c, gid).await?
                };
                let from = query
                    .get("from")
                    .map(|s| s.parse::<usize>())
                    .transpose()
                    .map_err(|_| Error::new(400, "Offset inválido."))?
                    .unwrap_or(0);
                return Ok(state
                    .generation
                    .stream(generation, from, false)
                    .await?
                    .into_response());
            }
            if let ["generations", gid, "stop"] = rest
                && post
            {
                return Ok(response(
                    state
                        .generation
                        .stop(&c, gid, b["opId"].as_str())
                        .await?,
                    200,
                ));
            }
            if let ["images", img_id] = rest
                && get
            {
                let (bytes, mime) = state.image_gen.read_image(&c, img_id)?;
                let mut resp = (StatusCode::OK, bytes).into_response();
                if let Ok(ct) = HeaderValue::from_str(&mime) {
                    resp.headers_mut().insert(axum::http::header::CONTENT_TYPE, ct);
                }
                resp.headers_mut().insert(
                    axum::http::header::CACHE_CONTROL,
                    HeaderValue::from_static("private, max-age=31536000, immutable"),
                );
                return Ok(resp);
            }
            if let ["images", img_id] = rest
                && delete
            {
                if let Some((message_id, remaining)) = state.image_gen.delete_image(&c, img_id)? {
                    let _ = state.events.send(json!({
                        "type": "message_image",
                        "convId": c,
                        "messageId": message_id,
                        "removedId": img_id,
                        "images": remaining,
                    }));
                    return Ok(response(
                        json!({"ok": true, "removed": true, "messageId": message_id, "images": remaining}),
                        200,
                    ));
                }
                return Ok(response(json!({"ok": true, "removed": false}), 200));
            }
            if let ["messages", mid, "image"] = rest
                && post
            {
                let chat = state
                    .store
                    .call(Request::GetConversation(c.clone()))
                    .await?;
                let msg = chat["history"]
                    .as_array()
                    .and_then(|arr| arr.iter().find(|m| m["id"].as_str() == Some(*mid)))
                    .ok_or_else(|| Error::new(404, "Mensagem não encontrada."))?;
                let text = s(msg, "content");
                let chat_name = s(&chat, "name");
                let (image, images) = state
                    .image_gen
                    .generate_for_message(&c, mid, &text, &chat_name, &state.events)
                    .await?;
                return Ok(response(
                    json!({"ok": true, "image": image, "images": images}),
                    201,
                ));
            }
            if let ["operations", op_id] = rest
                && get
            {
                let old = state
                    .store
                    .call(Request::GenerationByOp {
                        conv_id: c.clone(),
                        op_id: op_id.to_string(),
                    })
                    .await?;
                if !old.is_null() {
                    let gid = s(&old, "generationId");
                    if !gid.is_empty() {
                        if let Some(g) = state.generation.get(&c, Some(&gid)).await {
                            return Ok(response(g.info(), 200));
                        }
                    }
                    return Ok(response(old, 200));
                }
                return Err(Error::new(404, "Operação não encontrada.")
                    .extra("code", "OPERATION_NOT_FOUND"));
            }
            // Pre-warm provider models outside the per-chat lock when a generic route update
            // might trigger an upstream `/models` refresh (up to 10 s per provider).
            if rest.is_empty()
                && put
                && ["routeId", "model", "presetId", "effort"]
                    .iter()
                    .any(|k| b.get(*k).is_some())
            {
                let route = b["routeId"]
                    .as_str()
                    .or(b["model"].as_str())
                    .unwrap_or_default();
                if !route.is_empty() && presets::for_route(route)["id"] == "generic" {
                    let _ = state.models().await;
                }
            }
            let lock = state.locks.get(&c).await;
            let _guard = lock.lock().await;
            let out = match rest {
                [] if get => {
                    sync_character(&state.store, &state.config, &c).await?;
                    let mut chat = state
                        .store
                        .call(Request::GetConversation(c.clone()))
                        .await?;
                    chat["memorySummary"] =
                        state.store.call(Request::Memories(c.clone())).await?["sync"].clone();
                    chat["generation"] = if let Some(g) = state.generation.get(&c, None).await {
                        g.info()
                    } else {
                        Value::Null
                    };
                    let img_map = state.image_gen.images_for_conv(&c);
                    if !img_map.is_empty()
                        && let Some(hist) = chat["history"].as_array_mut()
                    {
                        for msg in hist.iter_mut() {
                            if let Some(mid) = msg["id"].as_str()
                                && let Some(imgs) = img_map.get(mid)
                            {
                                msg["images"] = json!(imgs);
                            }
                        }
                    }
                    chat
                }
                [] if put => {
                    let current = state
                        .store
                        .call(Request::GetConversation(c.clone()))
                        .await?;
                    if ["routeId", "model", "presetId", "effort"]
                        .iter()
                        .any(|k| b.get(*k).is_some())
                    {
                        let route = state.resolve_route(&b, Some(&current)).await?;
                        for k in ["routeId", "presetId", "effort"] {
                            b[k] = route[k].clone();
                        }
                    }
                    if b["personaId"].is_string() {
                        let persona = persona(&state, &b).await?;
                        b["persona"] = persona["name"].clone();
                        if !b["settings"].is_object() {
                            b["settings"] = json!({});
                        }
                        b["settings"]["personaId"] = persona["id"].clone();
                    }
                    let out = state
                        .store
                        .call(Request::PatchConversation {
                            conv_id: c.clone(),
                            base_character_rev: b["baseCharacterRev"].as_i64(),
                            patch: b,
                        })
                        .await?;
                    if out["characterChanged"] == true {
                        write_character(&state.store, &state.config, &c, &s(&out, "prompt"))
                            .await?;
                        state
                            .store
                            .call(Request::EnqueueJob(json!({"convId":c,"kind":"cast"})))
                            .await?;
                    }
                    out
                }
                [] if delete => {
                    state
                        .store
                        .call(Request::DeleteConversation(c.clone()))
                        .await?
                }
                ["restore"] if post => {
                    state
                        .store
                        .call(Request::RestoreConversation(c.clone()))
                        .await?
                }
                ["duplicate"] if post => {
                    let chat = state
                        .store
                        .call(Request::DuplicateConversation(c.clone()))
                        .await?;
                    write_character(
                        &state.store,
                        &state.config,
                        &s(&chat, "id"),
                        &s(&chat, "prompt"),
                    )
                    .await?;
                    status = 201;
                    chat
                }
                ["history"] if delete => state.store.call(Request::ClearHistory(c.clone())).await?,
                ["messages", mid] if put => {
                    let out = state
                        .store
                        .call(Request::EditMessage {
                            conv_id: c.clone(),
                            part_id: (*mid).into(),
                            content: s(&b, "content"),
                            op_id: b["opId"].as_str().map(str::to_owned),
                        })
                        .await?;
                    message_result(out)
                }
                ["messages", mid] if delete => {
                    state
                        .store
                        .call(Request::DeleteMessage {
                            conv_id: c.clone(),
                            message_id: (*mid).into(),
                        })
                        .await?
                }
                ["messages", mid, "versions"] if get => {
                    json!({"versions":state.store.call(Request::Versions{conv_id:c.clone(),part_id:(*mid).into()}).await?})
                }
                ["messages", mid, "versions", vid, "select"] if post => message_result(
                    state
                        .store
                        .call(Request::SelectVersion {
                            conv_id: c.clone(),
                            part_id: (*mid).into(),
                            version_id: (*vid).into(),
                        })
                        .await?,
                ),
                ["branches"] if get => {
                    json!({"branches":state.store.call(Request::Branches(c.clone())).await?})
                }
                ["branches", "activate"] if post => {
                    state
                        .store
                        .call(Request::ActivateBranch {
                            conv_id: c.clone(),
                            interaction_id: s(&b, "interactionId"),
                        })
                        .await?;
                    state
                        .store
                        .call(Request::GetConversation(c.clone()))
                        .await?
                }
                ["cast"] if get => {
                    json!({"cast":state.store.call(Request::Cast(c.clone())).await?})
                }
                ["cast"] if post => {
                    status = 201;
                    b["source"] = json!("manual");
                    b["confirmed"] = json!(true);
                    state
                        .store
                        .call(Request::SaveCast {
                            conv_id: c.clone(),
                            value: b,
                        })
                        .await?;
                    json!({"cast":state.store.call(Request::Cast(c.clone())).await?})
                }
                ["cast", "reanalyze"] if post => {
                    sync_character(&state.store, &state.config, &c).await?;
                    state.store.call(Request::ReanalyzeCast(c.clone())).await?;
                    state
                        .store
                        .call(Request::EnqueueJob(json!({"convId":c,"kind":"cast"})))
                        .await?;
                    json!({"ok":true})
                }
                ["cast", cid] if put => {
                    b["id"] = json!(cid);
                    state
                        .store
                        .call(Request::SaveCast {
                            conv_id: c.clone(),
                            value: b,
                        })
                        .await?
                }
                ["cast", cid] if delete => {
                    state
                        .store
                        .call(Request::DeleteCast {
                            conv_id: c.clone(),
                            cast_id: (*cid).into(),
                        })
                        .await?
                }
                ["cast", cid, "merge"] if post => {
                    state
                        .store
                        .call(Request::MergeCast {
                            conv_id: c.clone(),
                            from_id: (*cid).into(),
                            into_id: s(&b, "intoId"),
                        })
                        .await?
                }
                ["interactions", iid, "source"] if get => {
                    state
                        .store
                        .call(Request::Source {
                            conv_id: c.clone(),
                            interaction_id: (*iid).into(),
                        })
                        .await?
                }
                ["memory"] if get => state.store.call(Request::Memories(c.clone())).await?,
                ["memory"] if post => {
                    status = 201;
                    state
                        .store
                        .call(Request::AddMemory {
                            conv_id: c.clone(),
                            value: b,
                        })
                        .await?
                }
                ["memory", mid] if put => {
                    state
                        .store
                        .call(Request::PatchMemory {
                            conv_id: c.clone(),
                            memory_id: (*mid).into(),
                            value: b,
                        })
                        .await?
                }
                ["memory", mid] if delete => {
                    state
                        .store
                        .call(Request::DeleteMemory {
                            conv_id: c.clone(),
                            memory_id: (*mid).into(),
                        })
                        .await?
                }
                ["flags", fid, "resolve"] if post => {
                    state
                        .store
                        .call(Request::ResolveFlag {
                            conv_id: c.clone(),
                            flag_id: (*fid).into(),
                            action: s(&b, "action"),
                        })
                        .await?
                }
                ["jobs", "retry"] if post => {
                    let out = state.store.call(Request::RetryJobs(c.clone())).await?;
                    state.runner.reset_cooldown();
                    out
                }
                ["export"] if get => {
                    let data = state.store.call(Request::Export(Some(c.clone()))).await?;
                    if state.store.encrypted {
                        state.store.call(Request::ProtectExport(data)).await?
                    } else {
                        data
                    }
                }
                _ => return Err(Error::new(404, "Endpoint não encontrado.")),
            };
            if !get {
                state.changed(&c, "updated", &out);
            }
            out
        }
        _ => return Err(Error::new(404, "Endpoint não encontrado.")),
    };
    let cookie = if seg == ["pair"] && state.store.encrypted && auth::loopback(peer.ip()) {
        Some(format!(
            "mc_session={}; HttpOnly; SameSite=Strict; Path=/; Max-Age=2592000",
            s(&out, "token")
        ))
    } else {
        None
    };
    let mut result = response(out, status);
    if let Some(cookie) = cookie {
        result.headers_mut().insert(
            "set-cookie",
            HeaderValue::from_str(&cookie).map_err(|_| Error::new(500, "Cookie inválido."))?,
        );
    }
    Ok(result)
}
fn message_result(mut out: Value) -> Value {
    if out["message"].is_object() {
        let revision = out["revision"].clone();
        out = out["message"].clone();
        out["revision"] = revision;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request as HttpRequest};
    use http_body_util::BodyExt;
    use std::{io::Write, path::Path};
    use tower::ServiceExt;

    // Regression: on Android any installed app is loopback and could fetch the pairing code.
    #[test]
    fn pair_start_is_public_only_for_desktop_loopback() {
        assert!(public_path("/api/pair/start", true, false));
        assert!(!public_path("/api/pair/start", true, true));
        assert!(!public_path("/api/pair/start", false, false));
        assert!(public_path("/api/pair", true, true));
        assert!(!public_path("/api/chats", true, false));
    }

    // Regression: a revoked device kept receiving events on a stream opened before the revocation.
    #[test]
    fn revocation_event_ends_only_the_revoked_devices_stream() {
        let event = json!({"type":"devices","revoked":"dev-1"});
        assert!(revokes(Some(&event), &json!("dev-1")));
        assert!(!revokes(Some(&event), &json!("dev-2")));
        assert!(!revokes(Some(&json!({"type":"devices"})), &json!("dev-1")));
        assert!(!revokes(Some(&event), &Value::Null));
    }

    fn isolated_config(dir: &Path) -> Config {
        Config {
            data_dir: dir.into(),
            dist: dir.join("absent"),
            address: "127.0.0.1:0".parse().unwrap(),
            require_pairing: false,
            providers: None,
            max_generations: 1,
            production: false,
            native_lib_dir: None,
            review: false,
        }
    }

    async fn boot_validation(dir: &Path) -> Value {
        let state = AppState::new(isolated_config(dir)).await.unwrap();
        let validation = state.validation.clone();
        state.shutdown().await;
        validation
    }

    fn sparse_fixture(path: &Path, len: u64) {
        let file = std::fs::File::create(path).unwrap();
        #[cfg(windows)]
        {
            use std::{ffi::c_void, os::windows::io::AsRawHandle};
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn DeviceIoControl(
                    file: *mut c_void,
                    code: u32,
                    input: *mut c_void,
                    input_len: u32,
                    output: *mut c_void,
                    output_len: u32,
                    returned: *mut u32,
                    overlapped: *mut c_void,
                ) -> i32;
            }
            let mut returned = 0;
            // SAFETY: the file owns the live handle, FSCTL_SET_SPARSE needs no buffers,
            // and this synchronous call only writes the live DWORD `returned`.
            let ok = unsafe {
                DeviceIoControl(
                    file.as_raw_handle(),
                    0x0009_00c4,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
        }
        file.set_len(len).unwrap();
    }

    #[tokio::test]
    async fn bootstrap_route_validation_preserves_the_strict_limit_and_ignores_sparse_files() {
        const LIMIT: usize = 1024 * 1024;
        let routes = json!({"routes":{"fixture":{"maxOutput":8192}}});
        for len in [64, LIMIT - 1, LIMIT] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("route-validation.json");
            let mut file = std::fs::File::create(path).unwrap();
            let content = routes.to_string();
            file.write_all(content.as_bytes()).unwrap();
            file.write_all(&vec![b' '; len - content.len()]).unwrap();
            drop(file);
            assert_eq!(
                boot_validation(dir.path()).await,
                if len < LIMIT {
                    routes.clone()
                } else {
                    json!({"routes":{}})
                },
                "file length: {len}"
            );
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("route-validation.json");
        sparse_fixture(&path, 128 * 1024 * 1024);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 128 * 1024 * 1024);
        assert_eq!(boot_validation(dir.path()).await, json!({"routes":{}}));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(boot_validation(dir.path()).await, json!({"routes":{}}));
        std::fs::write(&path, b"{invalid JSON").unwrap();
        assert_eq!(boot_validation(dir.path()).await, json!({"routes":{}}));
    }

    const TOKEN: &str = "lote7_fixture_0123456789abcdef0123456789abcdef0123456789abcdef";
    #[tokio::test]
    async fn device_pair_and_revocation_publish_updates_and_return_the_updated_list() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(isolated_config(dir.path())).await.unwrap();
        state.runner.stop();
        let mut events = state.events.subscribe();
        let code = state.auth.start().await;
        let request = HttpRequest::builder().method("POST").uri("/api/pair")
            .extension(ConnectInfo("127.0.0.1:0".parse::<SocketAddr>().unwrap()))
            .header("content-type", "application/json")
            .body(Body::from(json!({"code":code["code"],"deviceName":"Pairing fixture"}).to_string())).unwrap();
        let response = router(state.clone()).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let auth: Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
        let event = tokio::time::timeout(std::time::Duration::from_secs(1), events.recv()).await.unwrap().unwrap();
        assert_eq!(event, json!({"type":"devices"}), "the update contains no credentials");
        let request = HttpRequest::builder().method("DELETE").uri(format!("/api/devices/{}", s(&auth,"deviceId")))
            .extension(ConnectInfo("127.0.0.1:0".parse::<SocketAddr>().unwrap()))
            .header("authorization", format!("Bearer {}", s(&auth,"token")))
            .body(Body::empty()).unwrap();
        let response = router(state.clone()).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let result: Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(result["ok"], true);
        let device = result["devices"].as_array().unwrap().iter().find(|row| row["id"] == auth["deviceId"]).unwrap();
        assert!(!device["revoked_at"].is_null());
        assert!(state.auth.verify(&s(&auth,"token")).await.unwrap().is_null());
        let event = tokio::time::timeout(std::time::Duration::from_secs(1), events.recv()).await.unwrap().unwrap();
        // The revoked device id (not a credential) lets that device's open event stream end.
        assert_eq!(event, json!({"type":"devices","revoked":auth["deviceId"]}));
        state.shutdown().await;
    }

    fn mobile_input(raw: &str, flag: Value) -> Value {
        json!({"default":"fixture","providers":[{
            "id":"fixture", "baseUrl":raw, "apiKey":"KEY_SECRET",
            "models":["org/model"], "allowLoopback":flag
        }]})
    }
    async fn put_providers(state: &AppState, body: Value) -> (u16, Value) {
        let request = HttpRequest::builder()
            .method("PUT")
            .uri("/api/local/providers")
            .extension(ConnectInfo("127.0.0.1:0".parse::<SocketAddr>().unwrap()))
            .header("authorization", format!("Bearer {TOKEN}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = router(state.clone()).oneshot(request).await.unwrap();
        let code = response.status().as_u16();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (code, serde_json::from_slice(&bytes).unwrap())
    }

    #[tokio::test]
    async fn mobile_provider_put_validates_raw_urls_and_boolean_flags_before_persistence() {
        let dir = tempfile::tempdir().unwrap();
        let native = tempfile::tempdir().unwrap();
        let mut config = Config::for_android(dir.path(), native.path()).unwrap();
        config.address = "127.0.0.1:0".parse().unwrap();
        let mut state = AppState::new(config).await.unwrap();
        state.runner.stop();
        // This test sends only PUTs. Disable discovery even if a later handler starts refreshing it.
        state.discovery = None;
        state
            .store
            .call(Request::AddDevice {
                name: "Lote7 isolated fixture".into(),
                token_hash: rules::hash(TOKEN),
            })
            .await
            .unwrap();
        let (code, public) = put_providers(
            &state,
            mobile_input("https://openrouter.ai/api/v1", json!(false)),
        )
        .await;
        assert_eq!(code, 200);
        assert_eq!(public["providers"][0]["hasApiKey"], true);
        assert!(!public.to_string().contains("SECRET"));
        let saved = state
            .store
            .call(Request::LoadMobileProviders)
            .await
            .unwrap();
        for raw in [
            " https://provider.example/v1",
            "https://provider.example/v1 ",
            "https://provider.\texample/v1",
            "https://provider.example/\nSECRET",
            "https:provider.example/v1",
            "https://@provider.example/v1",
            "https://user:SECRET@provider.example/v1",
            "https://provider.example\\@evil/v1",
            "https://provider.example/v1?",
            "https://provider.example/v1#",
            "http://localhost.evil/v1",
            "http://127.0.0.1.evil/v1",
            "http://[::ffff:8.8.8.8]/v1",
            "http://192.168.1.2/v1",
            "https://provider.example/chat/completions/v1/",
            "https://provider.example/v1/messages/v1/",
            "https://api.anthropic.com/v1",
        ] {
            let (code, error) = put_providers(&state, mobile_input(raw, json!(true))).await;
            assert_eq!(code, 400, "{raw:?}");
            assert!(!error.to_string().contains("SECRET"));
        }
        for raw in [
            "http://localhost/v1",
            "https://127.0.0.1/v1",
            "http://[::ffff:127.0.0.1]/v1",
        ] {
            for flag in [
                json!(false),
                json!("true"),
                json!("false"),
                json!(1),
                json!(0),
                Value::Null,
            ] {
                let (code, _) = put_providers(&state, mobile_input(raw, flag)).await;
                assert_eq!(code, 400, "{raw}");
            }
            let mut omitted = mobile_input(raw, json!(true));
            omitted["providers"][0]
                .as_object_mut()
                .unwrap()
                .remove("allowLoopback");
            assert_eq!(put_providers(&state, omitted).await.0, 400);
        }
        assert_eq!(
            state
                .store
                .call(Request::LoadMobileProviders)
                .await
                .unwrap(),
            saved
        );
        assert_eq!(state.mobile_providers.lock().await.redacted(), public);
        for raw in [
            "http://localhost/v1",
            "http://[::1]/v1",
            "http://[::ffff:127.0.0.1]/v1",
        ] {
            assert_eq!(
                put_providers(&state, mobile_input(raw, json!(true)))
                    .await
                    .0,
                200
            );
        }
        state.shutdown().await;
    }

    #[tokio::test]
    async fn android_builtin_local_host_cannot_be_revoked_via_devices_delete() {
        let dir = tempfile::tempdir().unwrap();
        let native = tempfile::tempdir().unwrap();
        let mut config = Config::for_android(dir.path(), native.path()).unwrap();
        config.address = "127.0.0.1:0".parse().unwrap();
        let state = AppState::new(config).await.unwrap();
        state.runner.stop();
        state.auth.register_android_host(TOKEN).await.unwrap();

        let list_req = HttpRequest::builder()
            .method("GET")
            .uri("/api/devices")
            .extension(ConnectInfo("127.0.0.1:0".parse::<SocketAddr>().unwrap()))
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap();
        let list_res = router(state.clone()).oneshot(list_req).await.unwrap();
        assert_eq!(list_res.status(), 200);
        let list_body: Value =
            serde_json::from_slice(&list_res.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        let local_id = list_body["devices"][0]["id"].as_str().unwrap().to_owned();
        assert_eq!(list_body["devices"][0]["name"], "Android local");

        // Attempting to revoke the built-in Android local device must be rejected with 403.
        let del_req = HttpRequest::builder()
            .method("DELETE")
            .uri(format!("/api/devices/{local_id}"))
            .extension(ConnectInfo("127.0.0.1:0".parse::<SocketAddr>().unwrap()))
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap();
        let del_res = router(state.clone()).oneshot(del_req).await.unwrap();
        assert_eq!(del_res.status(), 403);
        let del_body: Value =
            serde_json::from_slice(&del_res.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(del_body["code"], "PROTECTED_LOCAL_HOST");

        // Credential must remain active and usable after the blocked delete attempt.
        let verify_req = HttpRequest::builder()
            .method("GET")
            .uri("/api/devices")
            .extension(ConnectInfo("127.0.0.1:0".parse::<SocketAddr>().unwrap()))
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            router(state.clone()).oneshot(verify_req).await.unwrap().status(),
            200
        );

        // Android /api/health must not advertise PC host identity fields.
        let health_req = HttpRequest::builder()
            .method("GET")
            .uri("/api/health")
            .extension(ConnectInfo("127.0.0.1:0".parse::<SocketAddr>().unwrap()))
            .body(Body::empty())
            .unwrap();
        let health_res = router(state.clone()).oneshot(health_req).await.unwrap();
        let health_body: Value =
            serde_json::from_slice(&health_res.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert!(health_body.get("hostName").is_none());

        state.shutdown().await;
    }

    #[tokio::test]
    async fn pc_health_and_pair_include_pc_host_identity() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            data_dir: dir.path().into(),
            dist: dir.path().join("absent"),
            address: "127.0.0.1:0".parse().unwrap(),
            require_pairing: true,
            providers: None,
            max_generations: 1,
            production: false,
            native_lib_dir: None,
            review: false,
        };
        let state = AppState::new(config).await.unwrap();
        state.runner.stop();

        let health_req = HttpRequest::builder()
            .method("GET")
            .uri("/api/health")
            .extension(ConnectInfo("192.168.1.25:54321".parse::<SocketAddr>().unwrap()))
            .body(Body::empty())
            .unwrap();
        let health_res = router(state.clone()).oneshot(health_req).await.unwrap();
        assert_eq!(health_res.status(), 200);
        let health_body: Value =
            serde_json::from_slice(&health_res.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(health_body["ok"], true);
        assert_eq!(health_body["name"], "modularchat");
        assert!(
            health_body["hostName"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty()),
            "PC /api/health must expose non-empty hostName"
        );

        let started = state.auth.start().await;
        let pair_req = HttpRequest::builder()
            .method("POST")
            .uri("/api/pair")
            .extension(ConnectInfo("192.168.1.25:54321".parse::<SocketAddr>().unwrap()))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"code": started["code"], "deviceName": "QR Phone"}).to_string(),
            ))
            .unwrap();
        let pair_res = router(state.clone()).oneshot(pair_req).await.unwrap();
        assert_eq!(pair_res.status(), 201);
        let pair_body: Value =
            serde_json::from_slice(&pair_res.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(pair_body["hostName"], health_body["hostName"]);

        state.shutdown().await;
    }

    #[test]
    fn pc_host_identity_cache_reuses_value_and_refreshes_after_ttl() {
        let cache = std::sync::RwLock::new(None);
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let detect = || {
            let n = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            PcHostIdentity {
                host_name: format!("HOST-{n}"),
                lan_ip: Some(format!("192.168.1.{n}")),
                mac_address: Some("AA:BB:CC:DD:EE:FF".into()),
            }
        };

        let first = get_or_refresh_identity(&cache, Duration::from_secs(30), &detect);
        let second = get_or_refresh_identity(&cache, Duration::from_secs(30), &detect);
        assert_eq!(first, second);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);

        // Simulate TTL expiry and confirm a refresh happens.
        if let Some((ref mut at, _)) = *cache.write().unwrap() {
            *at = std::time::Instant::now() - Duration::from_secs(31);
        }
        let refreshed = get_or_refresh_identity(&cache, Duration::from_secs(30), &detect);
        assert_eq!(refreshed.host_name, "HOST-2");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);

        // Repeated calls through attach_pc_host_identity must stay consistent.
        let mut a = json!({});
        let mut b = json!({});
        attach_pc_host_identity(&mut a);
        attach_pc_host_identity(&mut b);
        assert_eq!(a, b);
        assert!(a["hostName"].as_str().is_some_and(|s| !s.trim().is_empty()));
    }

    #[tokio::test]
    async fn keepalive_listener_enables_nodelay_and_tcp_keepalive() {
        use axum::serve::Listener as _;

        let raw = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = raw.local_addr().unwrap();
        let mut listener = keepalive_listener(raw);

        let client = tokio::spawn(async move {
            tokio::net::TcpStream::connect(addr).await.unwrap()
        });
        let (server_stream, _peer) = listener.accept().await;
        let _client_stream = client.await.unwrap();

        assert_eq!(server_stream.nodelay().unwrap(), true);
        let keepalive = socket2::SockRef::from(&server_stream).keepalive().unwrap();
        assert!(keepalive, "accepted TCP socket must have SO_KEEPALIVE enabled");
    }

    #[test]
    fn battery_friendly_keepalive_intervals_avoid_aggressive_radio_wakeups() {
        assert!(TCP_KEEPALIVE_TIME >= Duration::from_secs(45));
        assert!(TCP_KEEPALIVE_INTERVAL >= Duration::from_secs(15));
        assert!(EVENTS_SSE_KEEPALIVE >= Duration::from_secs(45));
    }

    #[tokio::test]
    async fn v511_devices_list_returns_current_device_id_and_prune_revokes_only_old_devices() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            data_dir: dir.path().into(),
            dist: dir.path().join("absent"),
            address: "127.0.0.1:0".parse().unwrap(),
            require_pairing: true,
            providers: None,
            max_generations: 1,
            production: false,
            native_lib_dir: None,
            review: false,
        };
        let state = AppState::new(config).await.unwrap();
        state.runner.stop();

        let pair = |name: &str| {
            let state = state.clone();
            let name = name.to_owned();
            async move {
                let code = state.auth.start().await;
                let res = state
                    .auth
                    .pair(
                        &json!({"code": code["code"], "deviceName": name}),
                        "192.168.1.30".parse().unwrap(),
                    )
                    .await
                    .unwrap();
                (
                    res["token"].as_str().unwrap().to_owned(),
                    res["deviceId"].as_str().unwrap().to_owned(),
                )
            }
        };
        let (tok_old1, _id_old1) = pair("Android Nov 2026").await;
        let (tok_old2, _id_old2) = pair("Android Dez 2026").await;
        let (tok_cur, id_cur) = pair("Android Atual").await;

        // GET /api/devices returns currentDeviceId matching caller token.
        let req_list = HttpRequest::builder()
            .method("GET")
            .uri("/api/devices")
            .extension(ConnectInfo("192.168.1.30:40000".parse::<SocketAddr>().unwrap()))
            .header("authorization", format!("Bearer {tok_cur}"))
            .body(Body::empty())
            .unwrap();
        let res_list = router(state.clone()).oneshot(req_list).await.unwrap();
        assert_eq!(res_list.status(), 200);
        let body_list: Value = serde_json::from_slice(
            &res_list.into_body().collect().await.unwrap().to_bytes(),
        )
        .unwrap();
        assert_eq!(body_list["currentDeviceId"], id_cur);
        assert_eq!(body_list["devices"].as_array().unwrap().len(), 3);

        // Prime auth cache for old token before pruning.
        assert!(!state.auth.verify(&tok_old1).await.unwrap().is_null());

        // POST /api/devices/prune revokes only the 2 old devices and preserves current device.
        let req_prune = HttpRequest::builder()
            .method("POST")
            .uri("/api/devices/prune")
            .extension(ConnectInfo("192.168.1.30:40001".parse::<SocketAddr>().unwrap()))
            .header("authorization", format!("Bearer {tok_cur}"))
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .unwrap();
        let res_prune = router(state.clone()).oneshot(req_prune).await.unwrap();
        assert_eq!(res_prune.status(), 200);
        let body_prune: Value = serde_json::from_slice(
            &res_prune.into_body().collect().await.unwrap().to_bytes(),
        )
        .unwrap();
        assert_eq!(body_prune["revoked"], 2);
        assert_eq!(body_prune["currentDeviceId"], id_cur);

        // Old tokens are rejected immediately; current token remains valid.
        assert!(state.auth.verify(&tok_old1).await.unwrap().is_null());
        assert!(state.auth.verify(&tok_old2).await.unwrap().is_null());
        assert_eq!(state.auth.verify(&tok_cur).await.unwrap()["id"], id_cur);

        state.shutdown().await;
    }

    #[tokio::test]
    async fn pc_health_and_favicon_follow_app_icon_marker() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            data_dir: dir.path().into(),
            dist: dir.path().join("absent"),
            address: "127.0.0.1:0".parse().unwrap(),
            require_pairing: true,
            providers: None,
            max_generations: 1,
            production: false,
            native_lib_dir: None,
            review: false,
        };
        let state = AppState::new(config).await.unwrap();
        state.runner.stop();

        let peer = ConnectInfo("127.0.0.1:42000".parse::<SocketAddr>().unwrap());

        // Default (no marker file yet) -> dark
        let res = router(state.clone())
            .oneshot(
                HttpRequest::builder()
                    .method("GET")
                    .uri("/api/health")
                    .extension(peer)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
        let body: Value =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(body["appIcon"], "dark");

        let fav = router(state.clone())
            .oneshot(
                HttpRequest::builder()
                    .method("GET")
                    .uri("/favicon.ico")
                    .extension(peer)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(fav.status(), 200);
        assert_eq!(
            fav.headers().get(header::CONTENT_TYPE).unwrap(),
            "image/x-icon"
        );
        assert_eq!(
            fav.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
        let fav_dark = fav.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(fav_dark.as_ref(), FAVICON_DARK_ICO);

        // Switch marker to light -> health & /favicon.ico reflect immediately without restart
        std::fs::write(dir.path().join("app-icon.txt"), "light\n").unwrap();

        let res2 = router(state.clone())
            .oneshot(
                HttpRequest::builder()
                    .method("GET")
                    .uri("/api/health")
                    .extension(peer)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body2: Value =
            serde_json::from_slice(&res2.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(body2["appIcon"], "light");

        let fav2 = router(state.clone())
            .oneshot(
                HttpRequest::builder()
                    .method("GET")
                    .uri("/favicon.ico")
                    .extension(peer)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(fav2.status(), 200);
        let fav_light = fav2.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(fav_light.as_ref(), FAVICON_LIGHT_ICO);
        assert_ne!(fav_dark.as_ref(), fav_light.as_ref());

        state.shutdown().await;
    }
}
