//! Loopback HTTP control API (`127.0.0.1:<ephemeral>`) for the native `wry` WebView2 UI.
//! Protected by a per-session 256-bit random `X-MC-Token` header and strict loopback/origin validation.

use crate::accounts::{self, AntigravityInfo, ColabCliInfo, LanSelection};
use crate::cli_models::{
    self, AppCliModelEntry, ImageGenUpsertInput, ImageGenView,
};
use crate::config::{self, LauncherConfig, RuntimePaths};
use crate::i18n::{self, Lang};
use crate::logs::LogBuffer;
use crate::providers_io::{
    self, ProviderUpsertInput, ProvidersOverview, RemoteLlmUpsertInput, RemoteLlmView,
};
use crate::server_proc::{ServerManager, ServerStatusSnapshot};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

pub const LOGO_DARK_PNG: &[u8] = include_bytes!("../../client/public/icons/pierogi-dark-tile-192.png");
pub const LOGO_LIGHT_PNG: &[u8] = include_bytes!("../../client/public/icons/pierogi-light-tile-192.png");
pub const LOGO_PNG: &[u8] = LOGO_DARK_PNG;
pub const WINDOW_ICON_DARK_PNG: &[u8] = include_bytes!("../../client/public/icons/pierogi-dark-512.png");
pub const WINDOW_ICON_LIGHT_PNG: &[u8] = include_bytes!("../../client/public/icons/pierogi-light-512.png");
pub const ICO_DARK: &[u8] = include_bytes!("../../assets/pierogi-dark.ico");
pub const ICO_LIGHT: &[u8] = include_bytes!("../../assets/pierogi-light.ico");
pub const DEFAULT_CORE_PROMPT: &str = include_str!("../../server-rust/src/core-prompt.example.txt");
pub const UI_HTML: &str = include_str!("ui/index.html");

pub fn logo_png_for(variant: &str) -> &'static [u8] {
    if variant.trim().eq_ignore_ascii_case("light") {
        LOGO_LIGHT_PNG
    } else {
        LOGO_DARK_PNG
    }
}

pub fn window_icon_png_for(variant: &str) -> &'static [u8] {
    if variant.trim().eq_ignore_ascii_case("light") {
        WINDOW_ICON_LIGHT_PNG
    } else {
        WINDOW_ICON_DARK_PNG
    }
}

pub fn ico_for(variant: &str) -> &'static [u8] {
    if variant.trim().eq_ignore_ascii_case("light") {
        ICO_LIGHT
    } else {
        ICO_DARK
    }
}

pub fn sync_app_icon_marker(data_dir: &std::path::Path, variant: &str) {
    let norm = config::normalize_variant(variant);
    let _ = config::atomic_write(&data_dir.join("app-icon.txt"), format!("{norm}\n").as_bytes());
}

/// Wraps a square PNG (192x192) into a standards-compliant Vista+ Windows `.ico` container.
pub fn wrap_png_as_ico(png_bytes: &[u8], width: u8, height: u8) -> Vec<u8> {
    let size = png_bytes.len() as u32;
    let mut out = Vec::with_capacity(22 + png_bytes.len());
    // ICONDIR (6 bytes): reserved=0, type=1 (ICO), count=1
    out.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    // ICONDIRENTRY (16 bytes): width, height, colorCount=0, reserved=0, planes=1, bitCount=32, bytesInRes, imageOffset=22
    out.push(width);
    out.push(height);
    out.push(0);
    out.push(0);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes());
    out.extend_from_slice(png_bytes);
    out
}

#[derive(Clone)]
pub struct AppState {
    pub token: String,
    pub config: Arc<RwLock<LauncherConfig>>,
    pub paths: Arc<RwLock<RuntimePaths>>,
    pub server: Arc<ServerManager>,
    pub logs: LogBuffer,
    pub http: reqwest::Client,
    pub detected_locale: Option<String>,
    pub on_title_change: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub on_theme_change: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub on_icon_change: Option<Arc<dyn Fn(String) + Send + Sync>>,
}

impl AppState {
    pub fn new(
        token: String,
        cfg: LauncherConfig,
        paths: RuntimePaths,
        logs: LogBuffer,
    ) -> Self {
        let server = ServerManager::new(logs.clone(), &cfg);
        sync_app_icon_marker(&PathBuf::from(&cfg.data_dir), &cfg.app_icon);
        let http = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("http client");
        Self {
            token,
            config: Arc::new(RwLock::new(cfg)),
            paths: Arc::new(RwLock::new(paths)),
            server,
            logs,
            http,
            detected_locale: i18n::detect_system_locale_raw(),
            on_title_change: None,
            on_theme_change: None,
            on_icon_change: None,
        }
    }

    pub fn current_config(&self) -> LauncherConfig {
        self.config.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn current_paths(&self) -> RuntimePaths {
        self.paths.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

fn check_auth(headers: &HeaderMap, state: &AppState) -> Result<(), Response> {
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let ok = origin.starts_with("http://127.0.0.1:") || origin.starts_with("http://localhost:");
        if !ok {
            return Err((StatusCode::FORBIDDEN, Json(json!({"error": "Origin not allowed"}))).into_response());
        }
    }
    let got = headers
        .get("x-mc-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if got != state.token {
        return Err((StatusCode::UNAUTHORIZED, Json(json!({"error": "Unauthorized"}))).into_response());
    }
    Ok(())
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route("/assets/logo.png", get(serve_logo))
        .route("/assets/logo-dark.png", get(serve_logo_dark))
        .route("/assets/logo-light.png", get(serve_logo_light))
        .route("/api/i18n", get(api_i18n))
        .route("/api/state", get(api_state))
        .route("/api/logs", get(api_logs))
        .route("/api/logs/clear", post(api_logs_clear))
        .route("/api/language", post(api_language))
        .route("/api/appearance", post(api_appearance))
        .route("/api/config/save", post(api_config_save))
        .route("/api/core-prompt/save", post(api_core_prompt_save))
        .route("/api/core-prompt/reset", post(api_core_prompt_reset))
        .route("/api/pick-folder", post(api_pick_folder))
        .route("/api/pick-file", post(api_pick_file))
        .route("/api/open-path", post(api_open_path))
        .route("/api/server/start", post(api_server_start))
        .route("/api/server/stop", post(api_server_stop))
        .route("/api/server/restart", post(api_server_restart))
        .route("/api/server/build", post(api_server_build))
        .route("/api/server/open-ui", post(api_server_open_ui))
        .route("/api/server/pair-code", post(api_server_pair_code))
        .route("/api/providers/save", post(api_providers_save))
        .route("/api/providers/test", post(api_providers_test))
        .route("/api/9router/start", post(api_9router_start))
        .route("/api/remote-llm/save", post(api_remote_llm_save))
        .route("/api/remote-llm/test", post(api_remote_llm_test))
        .route("/api/antigravity/refresh", post(api_antigravity_refresh))
        .route("/api/antigravity/login", post(api_antigravity_login))
        .route("/api/antigravity/logout", post(api_antigravity_logout))
        .route("/api/antigravity/discover-models", post(api_antigravity_discover_models))
        .route("/api/antigravity/models/save", post(api_antigravity_models_save))
        .route("/api/image-gen/save", post(api_image_gen_save))
        .route("/api/colab/action", post(api_colab_action))
        .with_state(state)
}

async fn serve_index(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if q.get("token").map(String::as_str) != Some(state.token.as_str()) {
        return (StatusCode::FORBIDDEN, "Invalid session token").into_response();
    }
    let injected = UI_HTML.replace("__MC_SESSION_TOKEN__", &state.token);
    Html(injected).into_response()
}

async fn serve_logo(State(state): State<AppState>) -> Response {
    let icon = state.current_config().app_icon;
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("image/png")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        logo_png_for(&icon),
    )
        .into_response()
}

async fn serve_logo_dark() -> Response {
    (
        [(header::CONTENT_TYPE, HeaderValue::from_static("image/png"))],
        LOGO_DARK_PNG,
    )
        .into_response()
}

async fn serve_logo_light() -> Response {
    (
        [(header::CONTENT_TYPE, HeaderValue::from_static("image/png"))],
        LOGO_LIGHT_PNG,
    )
        .into_response()
}

async fn api_i18n(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let cfg = state.current_config();
    Json(json!({
        "language": cfg.effective_language().code(),
        "manualLanguage": cfg.language.map(Lang::code),
        "detectedLocale": state.detected_locale,
        "dictionaries": i18n::all_dictionaries(),
    }))
    .into_response()
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CorePromptView {
    is_custom: bool,
    path: String,
    content: String,
    chars: usize,
}

fn read_core_prompt_view(data_dir: &std::path::Path) -> CorePromptView {
    let path = data_dir.join("core-prompt.txt");
    if let Ok(raw) = std::fs::read_to_string(&path) {
        let clean = raw.trim_start_matches('\u{feff}').trim();
        if !clean.is_empty() {
            return CorePromptView {
                is_custom: true,
                path: path.to_string_lossy().into_owned(),
                chars: clean.chars().count(),
                content: clean.to_owned(),
            };
        }
    }
    let default_text = DEFAULT_CORE_PROMPT.trim();
    CorePromptView {
        is_custom: false,
        path: path.to_string_lossy().into_owned(),
        chars: default_text.chars().count(),
        content: default_text.to_owned(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatePayload {
    config: LauncherConfig,
    language: String,
    server: ServerStatusSnapshot,
    lan: LanSelection,
    local_url: String,
    lan_url: Option<String>,
    qr_url: Option<String>,
    qr_svg: Option<String>,
    providers: ProvidersOverview,
    remote_llm: RemoteLlmView,
    antigravity: AntigravityInfo,
    antigravity_models: Vec<AppCliModelEntry>,
    image_gen: ImageGenView,
    core_prompt: CorePromptView,
    colab: ColabCliInfo,
    has_source_tree: bool,
    server_exe: Option<String>,
    client_dist: Option<String>,
    default_build_output_dir: Option<String>,
    desktop_dir: Option<String>,
    config_path: String,
    log_seq: u64,
}

async fn build_state_payload(state: &AppState, probe_ag_cli: bool) -> StatePayload {
    let cfg = state.current_config();
    let paths = state.current_paths();
    let data_dir = PathBuf::from(&cfg.data_dir);
    state.server.sync_port(cfg.port, &cfg.host);
    let mut server = state.server.status(cfg.nine_router_port).await;
    if server.state == "running" && server.pairing_code.is_none() {
        if let Ok(code) = state.server.request_pairing_code(cfg.port).await {
            server.pairing_code = Some(code);
        }
    }
    let lan = accounts::detect_lan_ips();
    let local_url = format!("http://127.0.0.1:{}", cfg.port);
    let lan_url = if cfg.host == "127.0.0.1" {
        None
    } else {
        lan.primary_ip
            .as_ref()
            .map(|ip| format!("http://{ip}:{}", cfg.port))
    };
    let qr_url = if server.state == "running" && server.pairing_code.is_some() {
        lan_url.as_deref().or(Some(local_url.as_str())).map(|base| {
            accounts::build_pairing_qr_url(
                base,
                server.pairing_code.as_deref(),
                &lan.hostname,
                lan.primary_mac.as_deref(),
            )
        })
    } else {
        None
    };
    let qr_svg = qr_url.as_deref().and_then(accounts::render_qr_svg);
    let providers = providers_io::read_providers_overview(&data_dir);
    let remote_llm = providers_io::read_remote_llm_view(&data_dir);
    let antigravity_models = cli_models::load_app_cli_models(&data_dir, paths.repo_root.as_deref());
    let image_gen = cli_models::read_image_gen_view(&data_dir);
    let core_prompt = read_core_prompt_view(&data_dir);
    let mut antigravity =
        accounts::inspect_antigravity(&data_dir, &cfg.antigravity_bin, probe_ag_cli).await;
    antigravity.routes = antigravity_models.iter().map(|m| m.route_id.clone()).collect();
    let colab = accounts::inspect_colab(paths.colab_script.as_deref());

    let default_build_output_dir = paths
        .repo_root
        .as_ref()
        .map(|r| r.join("dist-windows").to_string_lossy().into_owned());
    let desktop_dir = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|h| PathBuf::from(h).join("Desktop"))
        .filter(|p| p.is_dir())
        .map(|p| p.to_string_lossy().into_owned());

    StatePayload {
        language: cfg.effective_language().code().to_owned(),
        config: cfg,
        server,
        lan,
        local_url,
        lan_url,
        qr_url,
        qr_svg,
        providers,
        remote_llm,
        antigravity,
        antigravity_models,
        image_gen,
        core_prompt,
        colab,
        has_source_tree: paths.repo_root.is_some(),
        server_exe: paths.server_exe.map(|p| p.to_string_lossy().into_owned()),
        client_dist: paths.client_dist.map(|p| p.to_string_lossy().into_owned()),
        default_build_output_dir,
        desktop_dir,
        config_path: paths.config_path.to_string_lossy().into_owned(),
        log_seq: state.logs.latest_seq(),
    }
}

async fn api_state(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    Json(build_state_payload(&state, false).await).into_response()
}

async fn api_logs(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let since = q
        .get("since")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let (head, entries) = state.logs.since(since);
    Json(json!({ "head": head, "entries": entries })).into_response()
}

async fn api_logs_clear(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    state.logs.clear();
    Json(json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct LangReq {
    language: String,
}

async fn api_language(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<LangReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let Some(lang) = Lang::from_code(&req.language) else {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "Unsupported language"}))).into_response();
    };
    let mut cfg = state.current_config();
    cfg.language = Some(lang);
    let path = state.current_paths().config_path;
    if let Err(err) = config::save_config(&path, &cfg) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": err}))).into_response();
    }
    *state.config.write().unwrap_or_else(|e| e.into_inner()) = cfg;
    if let Some(ref cb) = state.on_title_change
        && let Some(title) = i18n::dictionary(lang).get("app.title")
    {
        cb((*title).to_owned());
    }
    Json(json!({ "ok": true, "language": lang.code() })).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppearanceReq {
    #[serde(default)]
    theme: Option<String>,
    #[serde(default)]
    app_icon: Option<String>,
}

async fn api_appearance(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<AppearanceReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let mut cfg = state.current_config();
    let prev_theme = cfg.theme.clone();
    let prev_icon = cfg.app_icon.clone();
    if let Some(theme) = req.theme.as_deref() {
        cfg.theme = config::normalize_variant(theme);
    }
    if let Some(icon) = req.app_icon.as_deref() {
        cfg.app_icon = config::normalize_variant(icon);
    }
    let path = state.current_paths().config_path;
    if let Err(err) = config::save_config(&path, &cfg) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": err}))).into_response();
    }
    *state.config.write().unwrap_or_else(|e| e.into_inner()) = cfg.clone();

    if cfg.theme != prev_theme
        && let Some(ref cb) = state.on_theme_change
    {
        cb(cfg.theme.clone());
    }
    if cfg.app_icon != prev_icon {
        sync_app_icon_marker(&PathBuf::from(&cfg.data_dir), &cfg.app_icon);
        if let Some(ref cb) = state.on_icon_change {
            cb(cfg.app_icon.clone());
        }
        let icon_choice = cfg.app_icon.clone();
        let exe_dir = state.current_paths().exe_dir;
        let logs = state.logs.clone();
        tokio::task::spawn_blocking(move || {
            update_windows_shortcut_icons(&exe_dir, &icon_choice, &logs);
        });
    }
    Json(json!({
        "ok": true,
        "theme": cfg.theme,
        "appIcon": cfg.app_icon,
    }))
    .into_response()
}

async fn api_config_save(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(mut next): Json<LauncherConfig>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    // Preserve extra fields and manual language if omitted.
    let current = state.current_config();
    if next.language.is_none() {
        next.language = current.language;
    }
    if next.theme.trim().is_empty() {
        next.theme = current.theme.clone();
    }
    if next.app_icon.trim().is_empty() {
        next.app_icon = current.app_icon.clone();
    }
    for (k, v) in current.extra {
        next.extra.entry(k).or_insert(v);
    }
    if let Err(err) = next.sanitize() {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": err}))).into_response();
    }
    let path = state.current_paths().config_path;
    if let Err(err) = config::save_config(&path, &next) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": err}))).into_response();
    }
    *state.config.write().unwrap_or_else(|e| e.into_inner()) = next.clone();
    state.logs.info(
        "launcher",
        format!(
            "Saved server config (PORT={}, HOST={}, CONTEXT_LIMIT={}, DATA_DIR={})",
            next.port, next.host, next.context_hard_limit, next.data_dir
        ),
    );
    Json(json!({
        "ok": true,
        "state": build_state_payload(&state, false).await
    }))
    .into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CorePromptSaveReq {
    content: String,
}

async fn api_core_prompt_save(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<CorePromptSaveReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let clean = req.content.trim_start_matches('\u{feff}').trim();
    if clean.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Core prompt cannot be empty. Use Restore Default to reset."})),
        )
            .into_response();
    }
    let data_dir = PathBuf::from(state.current_config().data_dir);
    if let Err(err) = std::fs::create_dir_all(&data_dir) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": format!("Failed to create DATA_DIR: {err}")})),
        )
            .into_response();
    }
    let target = data_dir.join("core-prompt.txt");
    let tmp = data_dir.join(format!(".core-prompt.{}.tmp", uuid::Uuid::new_v4()));
    let payload = format!("{clean}\n");
    if let Err(err) = std::fs::write(&tmp, payload.as_bytes()) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": format!("Failed to write temporary core-prompt.txt: {err}")})),
        )
            .into_response();
    }
    if let Err(err) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": format!("Failed to save core-prompt.txt: {err}")})),
        )
            .into_response();
    }
    let view = read_core_prompt_view(&data_dir);
    state.logs.info(
        "launcher",
        format!(
            "Saved custom core prompt ({} chars) -> {}",
            view.chars, view.path
        ),
    );
    Json(json!({ "ok": true, "corePrompt": view })).into_response()
}

async fn api_core_prompt_reset(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let data_dir = PathBuf::from(state.current_config().data_dir);
    let target = data_dir.join("core-prompt.txt");
    if target.is_file()
        && let Err(err) = std::fs::remove_file(&target)
    {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": format!("Failed to remove core-prompt.txt: {err}")})),
        )
            .into_response();
    }
    let view = read_core_prompt_view(&data_dir);
    state.logs.info(
        "launcher",
        "Restored built-in default core prompt (removed DATA_DIR/core-prompt.txt)",
    );
    Json(json!({ "ok": true, "corePrompt": view })).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PickReq {
    #[serde(default)]
    initial_dir: String,
    #[serde(default)]
    title: String,
}

async fn api_pick_folder(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<PickReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let res = tokio::task::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new();
        if !req.title.trim().is_empty() {
            dialog = dialog.set_title(&req.title);
        }
        let init = PathBuf::from(req.initial_dir.trim());
        if init.is_dir() {
            dialog = dialog.set_directory(init);
        }
        dialog.pick_folder().map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten();
    Json(json!({ "path": res })).into_response()
}

async fn api_pick_file(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<PickReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let res = tokio::task::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new();
        if !req.title.trim().is_empty() {
            dialog = dialog.set_title(&req.title);
        }
        let init = PathBuf::from(req.initial_dir.trim());
        if init.is_dir() {
            dialog = dialog.set_directory(init);
        } else if let Some(parent) = init.parent().filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(parent);
        }
        dialog.pick_file().map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten();
    Json(json!({ "path": res })).into_response()
}

async fn api_server_start(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let cfg = state.current_config();
    let paths = state.current_paths();
    match state.server.start(&cfg, &paths).await {
        Ok(_) => Json(json!({ "ok": true, "state": build_state_payload(&state, false).await })).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err, "state": build_state_payload(&state, false).await })),
        )
            .into_response(),
    }
}

async fn api_server_stop(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    if let Err(err) = state.server.stop().await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": err}))).into_response();
    }
    Json(json!({ "ok": true, "state": build_state_payload(&state, false).await })).into_response()
}

async fn api_server_restart(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let _ = state.server.stop().await;
    let cfg = state.current_config();
    let paths = state.current_paths();
    match state.server.start(&cfg, &paths).await {
        Ok(_) => Json(json!({ "ok": true, "state": build_state_payload(&state, false).await })).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err, "state": build_state_payload(&state, false).await })),
        )
            .into_response(),
    }
}

async fn api_server_build(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let Some(repo) = state.current_paths().repo_root else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Running standalone install (no Rust/client source tree present)."})),
        )
            .into_response();
    };
    let cfg_now = state.current_config();
    let data_dir = PathBuf::from(&cfg_now.data_dir);
    if let Ok(true) = cli_models::sync_repo_presets_from_data_dir(&data_dir, &repo) {
        state.logs.info(
            "build",
            "Synced selected Antigravity CLI models into presets.json & default-presets.js before compiling.",
        );
    }
    let out_dir = cfg_now
        .build_output_dir
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let paths_arc = Arc::clone(&state.paths);
    match state
        .server
        .start_background_build(repo, out_dir, move |srv, dist| {
            let mut guard = paths_arc.write().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = srv {
                guard.server_exe = Some(s);
            }
            if let Some(d) = dist {
                guard.client_dist = Some(d);
            }
        })
        .await
    {
        Ok(()) => Json(json!({ "ok": true, "state": build_state_payload(&state, false).await })).into_response(),
        Err(err) => (StatusCode::CONFLICT, Json(json!({"error": err}))).into_response(),
    }
}

async fn api_server_open_ui(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let cfg = state.current_config();
    let url = format!("http://127.0.0.1:{}", cfg.port);
    open_url_in_browser(&url);
    state.logs.info("launcher", format!("Opened browser at {url}"));
    Json(json!({ "ok": true, "url": url })).into_response()
}

async fn api_server_pair_code(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let cfg = state.current_config();
    state.server.sync_port(cfg.port, &cfg.host);
    if !state.server.probe_modularchat_health(cfg.port).await {
        let msg = format!(
            "Server is not running on port {}. Start the server first to generate a QR code.",
            cfg.port
        );
        state.logs.warn("pairing", &msg);
        return (
            StatusCode::CONFLICT,
            Json(json!({ "ok": false, "code": "SERVER_NOT_RUNNING", "error": msg })),
        )
            .into_response();
    }
    match state.server.request_pairing_code(cfg.port).await {
        Ok(code) => {
            let payload = build_state_payload(&state, false).await;
            Json(json!({
                "ok": true,
                "code": code,
                "qrUrl": payload.qr_url,
                "qrSvg": payload.qr_svg,
                "state": payload
            }))
            .into_response()
        }
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "error": err}))).into_response(),
    }
}

async fn api_providers_save(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<ProviderUpsertInput>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let data_dir = PathBuf::from(state.current_config().data_dir);
    match providers_io::upsert_provider(&data_dir, &input) {
        Ok(overview) => {
            state.logs.info(
                "launcher",
                format!(
                    "Saved provider '{}' ({}) into providers.json (other providers preserved).",
                    input.id, input.base_url
                ),
            );
            Json(json!({ "ok": true, "providers": overview })).into_response()
        }
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "error": err}))).into_response(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderTestReq {
    #[serde(default)]
    id: String,
    base_url: String,
    #[serde(default)]
    api_key: String,
}

async fn api_providers_test(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<ProviderTestReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let data_dir = PathBuf::from(state.current_config().data_dir);
    let key = if !req.api_key.trim().is_empty() {
        Some(req.api_key.trim().to_owned())
    } else if !req.id.trim().is_empty() {
        providers_io::read_provider_raw_key(&data_dir, req.id.trim())
    } else {
        None
    };
    let res = providers_io::test_openai_models(&state.http, &req.base_url, key.as_deref()).await;
    state.logs.info(
        "launcher",
        format!(
            "Tested provider {} -> ok={} models={}",
            res.url,
            res.ok,
            res.models.len()
        ),
    );
    Json(res).into_response()
}

async fn api_9router_start(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let port = state.current_config().nine_router_port;
    match crate::server_proc::ensure_9router_running(port, &state.logs).await {
        Ok(msg) => Json(json!({ "ok": true, "message": msg })).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "error": err}))).into_response(),
    }
}

async fn api_remote_llm_save(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<RemoteLlmUpsertInput>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let data_dir = PathBuf::from(state.current_config().data_dir);
    match providers_io::save_remote_llm(&data_dir, &input) {
        Ok(view) => {
            state.logs.info(
                "colab",
                format!(
                    "Saved remote-llm.json (enabled={}, model={})",
                    view.enabled, view.model
                ),
            );
            Json(json!({ "ok": true, "remoteLlm": view })).into_response()
        }
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "error": err}))).into_response(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteTestReq {
    base_url: String,
    #[serde(default)]
    api_key: String,
}

async fn api_remote_llm_test(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<RemoteTestReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let data_dir = PathBuf::from(state.current_config().data_dir);
    let key = if !req.api_key.trim().is_empty() {
        Some(req.api_key.trim().to_owned())
    } else {
        providers_io::read_remote_llm_raw_key(&data_dir)
    };
    let res = providers_io::test_remote_llm_health(&state.http, &req.base_url, key.as_deref()).await;
    state.logs.info(
        "colab",
        format!(
            "Tested Colab gateway {} -> ok={} latency={}ms",
            res.url, res.ok, res.latency_ms
        ),
    );
    Json(res).into_response()
}

async fn api_antigravity_refresh(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let cfg = state.current_config();
    let data_dir = PathBuf::from(&cfg.data_dir);
    let info = accounts::inspect_antigravity(&data_dir, &cfg.antigravity_bin, true).await;
    state.logs.info(
        "auth",
        format!(
            "Antigravity CLI check: found={}, authenticated={}",
            info.binary_found, info.authenticated
        ),
    );
    Json(json!({ "ok": true, "antigravity": info })).into_response()
}

async fn api_antigravity_login(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let cfg = state.current_config();
    match accounts::start_antigravity_login(
        PathBuf::from(cfg.data_dir),
        cfg.antigravity_bin,
        state.logs.clone(),
    )
    .await
    {
        Ok(msg) => Json(json!({ "ok": true, "message": msg })).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "error": err}))).into_response(),
    }
}

async fn api_antigravity_logout(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let cfg = state.current_config();
    let data_dir = PathBuf::from(&cfg.data_dir);
    match accounts::disconnect_antigravity_local(&data_dir, &state.logs) {
        Ok(()) => {
            let info = accounts::inspect_antigravity(&data_dir, &cfg.antigravity_bin, false).await;
            Json(json!({ "ok": true, "antigravity": info })).into_response()
        }
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"ok": false, "error": err}))).into_response(),
    }
}

async fn api_antigravity_discover_models(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let cfg = state.current_config();
    let paths = state.current_paths();
    let data_dir = PathBuf::from(&cfg.data_dir);
    match cli_models::discover_antigravity_models(&cfg.antigravity_bin).await {
        Ok(discovered) => {
            state.logs.info(
                "models",
                format!(
                    "Detected {} model family(ies) from Antigravity CLI (`agy models`).",
                    discovered.len()
                ),
            );
            let configured = cli_models::load_app_cli_models(&data_dir, paths.repo_root.as_deref());
            Json(json!({
                "ok": true,
                "discovered": discovered,
                "configured": configured
            }))
            .into_response()
        }
        Err(err) => {
            state.logs.warn("models", format!("CLI model discovery failed: {err}"));
            (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": err }))).into_response()
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveCliModelsReq {
    models: Vec<AppCliModelEntry>,
}

async fn api_antigravity_models_save(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<SaveCliModelsReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let cfg = state.current_config();
    let paths = state.current_paths();
    let data_dir = PathBuf::from(&cfg.data_dir);
    match cli_models::save_and_sync_app_cli_models(&data_dir, paths.repo_root.as_deref(), &req.models)
    {
        Ok(report) => {
            state.logs.info(
                "models",
                format!(
                    "Saved {} Antigravity CLI model(s) to antigravity-models.json (source synced={}).",
                    report.models.len(),
                    report.synced_source
                ),
            );
            Json(json!({
                "ok": true,
                "models": report.models,
                "syncedSource": report.synced_source,
                "state": build_state_payload(&state, false).await
            }))
            .into_response()
        }
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": err }))).into_response(),
    }
}

async fn api_image_gen_save(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<ImageGenUpsertInput>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let data_dir = PathBuf::from(state.current_config().data_dir);
    match cli_models::save_image_gen_config(&data_dir, &input) {
        Ok(view) => {
            state.logs.info(
                "image",
                format!(
                    "Saved image-gen.json (enabled={}, provider={}, model={}, resolution={}).",
                    view.enabled, view.provider, view.model, view.resolution
                ),
            );
            Json(json!({ "ok": true, "imageGen": view })).into_response()
        }
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": err }))).into_response(),
    }
}

#[derive(Deserialize)]
struct ColabActionReq {
    action: String,
}

async fn api_colab_action(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<ColabActionReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let data_dir = PathBuf::from(state.current_config().data_dir);
    let script = state.current_paths().colab_script;
    match accounts::run_colab_action(&req.action, data_dir, script, state.logs.clone()).await {
        Ok(msg) => Json(json!({ "ok": true, "message": msg })).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "error": err}))).into_response(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExplorerTarget {
    SelectFile(PathBuf),
    OpenDir(PathBuf),
}

/// Safely validates and resolves a file or directory path for Windows Explorer without shell invocation.
pub fn resolve_explorer_target(raw: &str) -> Result<ExplorerTarget, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err("Invalid path.".into());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("Path must be absolute.".into());
    }
    if path.is_file() {
        Ok(ExplorerTarget::SelectFile(path))
    } else if path.is_dir() {
        Ok(ExplorerTarget::OpenDir(path))
    } else {
        Err("Path does not exist.".into())
    }
}

#[derive(Deserialize)]
struct OpenPathReq {
    path: String,
}

async fn api_open_path(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<OpenPathReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let target = match resolve_explorer_target(&req.path) {
        Ok(t) => t,
        Err(err) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": err })))
                .into_response();
        }
    };
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("explorer.exe");
        match &target {
            ExplorerTarget::SelectFile(p) => {
                // Direct argv (no cmd.exe), so quotes/spaces/& never execute shell syntax.
                cmd.arg(format!("/select,{}", p.to_string_lossy()));
            }
            ExplorerTarget::OpenDir(p) => {
                cmd.arg(p.as_os_str());
            }
        }
        if let Err(e) = cmd.spawn() {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": format!("Failed to open Explorer: {e}") })),
            )
                .into_response();
        }
    }
    state.logs.info("launcher", format!("Opened in Explorer: {}", req.path.trim()));
    Json(json!({ "ok": true })).into_response()
}

#[cfg(windows)]
fn update_windows_shortcut_icons(exe_dir: &std::path::Path, variant: &str, logs: &LogBuffer) {
    use std::os::windows::process::CommandExt;
    let file_name = if variant.eq_ignore_ascii_case("light") {
        "pierogi-light.ico"
    } else {
        "pierogi-dark.ico"
    };
    // Use proper 7-size multi-resolution Windows ICO (16..256px) built from 512x512 padded masters.
    let ico_bytes = ico_for(variant);
    let ico_dir = config::default_localappdata_dir().join("assets");
    let ico_path = ico_dir.join(file_name);
    let written_ico = if config::atomic_write(&ico_path, ico_bytes).is_ok() {
        ico_path
    } else {
        let fallback = exe_dir.join("assets").join(file_name);
        if config::atomic_write(&fallback, ico_bytes).is_ok() {
            fallback
        } else {
            return;
        }
    };
    let escaped = written_ico.to_string_lossy().replace('\'', "''");
    // Update existing ModularChat shortcuts on Desktop, Start Menu, AND pinned Taskbar cleanly.
    let script = format!(
        "$ico = '{escaped}'; \
         $ws = New-Object -ComObject WScript.Shell; \
         $dirs = @( \
           [Environment]::GetFolderPath('Desktop'), \
           (Join-Path $env:APPDATA 'Microsoft\\Windows\\Start Menu\\Programs\\ModularChat'), \
           (Join-Path $env:APPDATA 'Microsoft\\Windows\\Start Menu\\Programs'), \
           (Join-Path $env:APPDATA 'Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar') \
         ); \
         Add-Type -Namespace MC -Name Shell -MemberDefinition '[System.Runtime.InteropServices.DllImport(\"shell32.dll\", CharSet = System.Runtime.InteropServices.CharSet.Unicode)] public static extern void SHChangeNotify(int wEventId, uint uFlags, string dwItem1, System.IntPtr dwItem2);' -ErrorAction SilentlyContinue; \
         foreach ($d in $dirs) {{ \
           if ($d -and (Test-Path -LiteralPath $d)) {{ \
             Get-ChildItem -LiteralPath $d -Filter '*.lnk' -File -ErrorAction SilentlyContinue | ForEach-Object {{ \
               try {{ \
                 $s = $ws.CreateShortcut($_.FullName); \
                 if ($s.TargetPath -like '*ModularChat.exe') {{ \
                   $s.IconLocation = \"$ico,0\"; \
                   $s.Save(); \
                   [MC.Shell]::SHChangeNotify(0x00002000, 0x0005, $_.FullName, [IntPtr]::Zero); \
                 }} \
               }} catch {{}} \
             }}; \
           }} \
         }}; \
         [MC.Shell]::SHChangeNotify(0x08000000, 0, $null, [IntPtr]::Zero)"
    );
    let _ = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .creation_flags(0x0800_0000)
        .output();
    logs.info("launcher", format!("Updated app icon to pierogi-{variant}"));
}

#[cfg(not(windows))]
fn update_windows_shortcut_icons(_exe_dir: &std::path::Path, _variant: &str, _logs: &LogBuffer) {}

fn open_url_in_browser(url: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "start", "", url])
            .creation_flags(0x0800_0000)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = url;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use serde_json::Value;
    use tower::ServiceExt;

    #[tokio::test]
    async fn api_enforces_token_and_saves_config_and_providers_safely() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let vault = data_dir.join("modularchat.db.vault");
        std::fs::write(&vault, b"PERSONAL_VAULT_LOCKED").unwrap();

        let cfg_path = dir.path().join("launcher-config.json");
        let cfg = LauncherConfig::default_with_data_dir(data_dir.clone());
        let paths = RuntimePaths {
            config_path: cfg_path.clone(),
            exe_dir: dir.path().to_path_buf(),
            repo_root: None,
            server_exe: None,
            client_dist: None,
            colab_script: None,
            webview_data_dir: dir.path().join("wv2"),
        };
        let state = AppState::new("test-token-123".into(), cfg, paths, LogBuffer::new());
        let app = router(state);

        // Unauthorized request must fail with 401.
        let unauth = app
            .clone()
            .oneshot(Request::builder().uri("/api/state").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // Authorized i18n request returns all 3 dictionaries.
        let i18n_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/i18n")
                    .header("x-mc-token", "test-token-123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(i18n_resp.status(), StatusCode::OK);
        let i18n_json: Value = serde_json::from_slice(
            &i18n_resp.into_body().collect().await.unwrap().to_bytes(),
        )
        .unwrap();
        assert!(i18n_json["dictionaries"]["en"].is_object());
        assert!(i18n_json["dictionaries"]["pt-BR"].is_object());
        assert!(i18n_json["dictionaries"]["zh-TW"].is_object());

        // Save config with 40k context limit.
        let save_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/config/save")
                    .header("x-mc-token", "test-token-123")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "dataDir": data_dir.to_string_lossy(),
                            "host": "127.0.0.1",
                            "port": 3123,
                            "requirePairing": true,
                            "contextHardLimit": 40000,
                            "maxGenerations": 5,
                            "upstreamMaxConcurrent": 2,
                            "antigravityEnabled": true,
                            "antigravityBin": "",
                            "autoStart9router": false,
                            "nineRouterPort": 20128,
                            "localModelsEnabled": true,
                            "localHome": "",
                            "llamaServer": "",
                            "localChatModel": "",
                            "localEmbedModel": "",
                            "localIdleMs": 900000
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(save_resp.status(), StatusCode::OK);
        assert!(cfg_path.is_file());
        assert_eq!(std::fs::read(&vault).unwrap(), b"PERSONAL_VAULT_LOCKED");
    }

    #[test]
    fn resolve_explorer_target_distinguishes_files_dirs_and_rejects_invalid_paths() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sample.exe");
        std::fs::write(&file, b"ok").unwrap();

        assert_eq!(
            resolve_explorer_target(file.to_str().unwrap()).unwrap(),
            ExplorerTarget::SelectFile(file.clone())
        );
        assert_eq!(
            resolve_explorer_target(dir.path().to_str().unwrap()).unwrap(),
            ExplorerTarget::OpenDir(dir.path().to_path_buf())
        );
        assert!(resolve_explorer_target("").is_err());
        assert!(resolve_explorer_target("relative/path").is_err());
        assert!(resolve_explorer_target("C:\\bad\npath").is_err());
        assert!(resolve_explorer_target(dir.path().join("missing.exe").to_str().unwrap()).is_err());
    }

    #[test]
    fn ui_has_single_enlarged_sidebar_qr_without_duplicate_accounts_card() {
        // Duplicate big QR card inside Accounts & Pairing must stay removed.
        for forbidden in [
            "id=\"acc-qr-live\"",
            "id=\"acc-qr-box\"",
            "id=\"acc-qr-empty\"",
            "id=\"acc-pair-code\"",
            "id=\"btn-new-code-acc\"",
            "accounts.devicesCard",
            "accounts.devicesNote",
            "accounts.openBrowserNote",
        ] {
            assert!(
                !UI_HTML.contains(forbidden),
                "duplicate pairing markup/key still present in UI_HTML: {forbidden}"
            );
        }

        // Exactly one sidebar QR container plus the on-demand zoom modal.
        assert_eq!(UI_HTML.matches("id=\"ov-qr-box\"").count(), 1);
        assert_eq!(UI_HTML.matches("id=\"qr-zoom-modal\"").count(), 1);
        assert_eq!(UI_HTML.matches("id=\"qr-zoom-box\"").count(), 1);
        assert!(UI_HTML.contains("ModularChat 5.1.3"));

        // Verify widened rail & enlarged QR CSS dimensions (>= 168px sidebar, >= 280px zoom).
        let extract_px = |selector: &str, prop: &str| -> u32 {
            let block = UI_HTML
                .split(selector)
                .nth(1)
                .and_then(|s| s.split('}').next())
                .unwrap_or_else(|| panic!("missing CSS block for {selector}"));
            block
                .split(prop)
                .nth(1)
                .and_then(|s| s.split("px").next())
                .map(str::trim)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or_else(|| panic!("missing px value for {selector} {prop}"))
        };
        assert!(extract_px(".rail {", "width:") >= 312);
        assert!(extract_px(".rail-qr-box {", "width:") >= 168);
        assert!(extract_px(".rail-qr-box {", "height:") >= 168);
        assert!(extract_px(".qr-zoom-box {", "width:") >= 280);
        assert!(extract_px(".qr-zoom-box {", "height:") >= 280);

        // Light mode theme, header Pierogi icon toggle, and auto-open terminal on start must be present.
        assert!(UI_HTML.contains(":root[data-theme=\"light\"]"));
        assert!(UI_HTML.contains("id=\"btn-theme-toggle\""));
        assert!(UI_HTML.contains("id=\"btn-icon-toggle\""));
        assert!(UI_HTML.contains("if (!running) toggleTerminal(true);"));

        // Aesthetic appearance card must NOT clutter Server Settings; Core Prompt editor must be in Server Settings.
        assert!(!UI_HTML.contains("settings.appearanceCard"));
        assert!(!UI_HTML.contains("data-theme-choice="));
        assert!(!UI_HTML.contains("data-app-icon="));
        assert!(UI_HTML.contains("id=\"cp-text\""));
        assert!(UI_HTML.contains("id=\"btn-cp-save\""));
        assert!(UI_HTML.contains("id=\"btn-cp-reset\""));

        // Verify every data-i18n attribute in index.html resolves in all 3 locales.
        let dicts = i18n::all_dictionaries();
        let mut rest = UI_HTML;
        while let Some(pos) = rest.find("data-i18n=\"") {
            let after = &rest[pos + "data-i18n=\"".len()..];
            let end = after.find('"').expect("closing quote for data-i18n");
            let key = &after[..end];
            for (lang, dict) in &dicts {
                assert!(
                    dict.contains_key(key),
                    "UI_HTML references missing i18n key `{key}` in locale `{lang}`"
                );
            }
            rest = &after[end + 1..];
        }
    }

    #[tokio::test]
    async fn appearance_endpoint_persists_theme_and_icon_and_serves_both_logos() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let cfg_path = dir.path().join("launcher-config.json");
        let cfg = LauncherConfig::default_with_data_dir(data_dir);
        let paths = RuntimePaths {
            config_path: cfg_path.clone(),
            exe_dir: dir.path().to_path_buf(),
            repo_root: None,
            server_exe: None,
            client_dist: None,
            colab_script: None,
            webview_data_dir: dir.path().join("wv2"),
        };
        let state = AppState::new("tok-app".into(), cfg, paths, LogBuffer::new());
        let app = router(state);

        // Switch theme to light and icon to light.
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/appearance")
                    .header("x-mc-token", "tok-app")
                    .header("content-type", "application/json")
                    .body(Body::from(json!({"theme": "light", "appIcon": "light"}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(body["theme"], "light");
        assert_eq!(body["appIcon"], "light");

        let reloaded = config::load_config(&cfg_path, dir.path().join("fb"));
        assert_eq!(reloaded.theme, "light");
        assert_eq!(reloaded.app_icon, "light");

        // Dynamic /assets/logo.png now serves LOGO_LIGHT_PNG; both static variants work.
        let active_logo = app
            .clone()
            .oneshot(Request::builder().uri("/assets/logo.png").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(active_logo.status(), StatusCode::OK);
        assert_eq!(
            active_logo.into_body().collect().await.unwrap().to_bytes().as_ref(),
            LOGO_LIGHT_PNG
        );

        let dark_logo = app
            .clone()
            .oneshot(Request::builder().uri("/assets/logo-dark.png").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            dark_logo.into_body().collect().await.unwrap().to_bytes().as_ref(),
            LOGO_DARK_PNG
        );

        // Embedded multi-resolution ICOs (dark & light) have 7 frames (16..256px) and marker syncs to DATA_DIR/app-icon.txt.
        for (name, bytes) in [("dark", ico_for("dark")), ("light", ico_for("light"))] {
            assert_eq!(&bytes[0..4], &[0, 0, 1, 0], "invalid ICO header for {name}");
            let count = u16::from_le_bytes([bytes[4], bytes[5]]);
            assert_eq!(count, 7, "expected 7 multi-res frames in {name} ICO");
        }
        assert_eq!(
            std::fs::read_to_string(dir.path().join("data").join("app-icon.txt"))
                .unwrap()
                .trim(),
            "light"
        );
    }

    #[tokio::test]
    async fn core_prompt_endpoints_read_default_save_custom_and_reset_safely() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let cfg_path = dir.path().join("launcher-config.json");
        let cfg = LauncherConfig::default_with_data_dir(data_dir.clone());
        let paths = RuntimePaths {
            config_path: cfg_path,
            exe_dir: dir.path().to_path_buf(),
            repo_root: None,
            server_exe: None,
            client_dist: None,
            colab_script: None,
            webview_data_dir: dir.path().join("wv2"),
        };
        let state = AppState::new("tok-cp".into(), cfg, paths, LogBuffer::new());
        let app = router(state);

        // Initial state reports built-in default (not custom).
        let init_view = read_core_prompt_view(&data_dir);
        assert!(!init_view.is_custom);
        assert!(init_view.content.contains("[REGRAS DA CENA]"));

        // Save custom core prompt into DATA_DIR/core-prompt.txt.
        let custom = "[CUSTOM CORE PROMPT]\nRegras do usuário {{persona}}.";
        let save_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/core-prompt/save")
                    .header("x-mc-token", "tok-cp")
                    .header("content-type", "application/json")
                    .body(Body::from(json!({"content": custom}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(save_resp.status(), StatusCode::OK);
        let save_body: Value = serde_json::from_slice(&save_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(save_body["corePrompt"]["isCustom"], true);
        assert_eq!(save_body["corePrompt"]["content"], custom);
        assert!(data_dir.join("core-prompt.txt").is_file());

        // Blank save is rejected cleanly with 400.
        let blank_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/core-prompt/save")
                    .header("x-mc-token", "tok-cp")
                    .header("content-type", "application/json")
                    .body(Body::from(json!({"content": "   "}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(blank_resp.status(), StatusCode::BAD_REQUEST);

        // Reset removes DATA_DIR/core-prompt.txt and falls back to built-in default.
        let reset_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/core-prompt/reset")
                    .header("x-mc-token", "tok-cp")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(reset_resp.status(), StatusCode::OK);
        let reset_body: Value = serde_json::from_slice(&reset_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(reset_body["corePrompt"]["isCustom"], false);
        assert!(!data_dir.join("core-prompt.txt").exists());
    }
}
