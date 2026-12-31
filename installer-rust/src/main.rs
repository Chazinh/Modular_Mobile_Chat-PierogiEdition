#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use modularchat_installer::i18n::{self, Lang};
use modularchat_installer::install_engine::{self, InstallOptions, InstallSummary, PAYLOAD_TAR_GZ};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Icon, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

const LOGO_PNG: &[u8] = include_bytes!("../../client/public/icons/pierogi-dark-tile-192.png");
const UI_HTML: &str = include_str!("ui/index.html");

struct CliArgs {
    silent: bool,
    install_dir: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    no_shortcuts: bool,
    lang: Option<Lang>,
}

fn parse_args() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut out = CliArgs {
        silent: false,
        install_dir: None,
        data_dir: None,
        no_shortcuts: false,
        lang: None,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--silent" | "/S" => out.silent = true,
            "--no-shortcuts" => out.no_shortcuts = true,
            "--install-dir" => {
                if let Some(v) = args.next() {
                    out.install_dir = Some(PathBuf::from(v));
                }
            }
            "--data-dir" => {
                if let Some(v) = args.next() {
                    out.data_dir = Some(PathBuf::from(v));
                }
            }
            "--lang" => {
                if let Some(v) = args.next() {
                    out.lang = Lang::from_code(&v);
                }
            }
            _ => {}
        }
    }
    out
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressState {
    phase: String, // "idle" | "installing" | "done" | "error"
    percent: u8,
    step_key: String,
    summary: Option<InstallSummary>,
    error: Option<String>,
}

#[derive(Clone)]
struct InstallerState {
    token: String,
    language: Arc<Mutex<Lang>>,
    default_install_dir: String,
    default_data_dir: String,
    no_shortcuts: bool,
    progress: Arc<Mutex<ProgressState>>,
    proxy: EventLoopProxy<UserEvent>,
}

#[derive(Debug)]
enum UserEvent {
    CloseWindow,
}

fn decode_window_icon() -> Option<Icon> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(LOGO_PNG));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in bytes.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        _ => return None,
    };
    Icon::from_rgba(rgba, info.width, info.height).ok()
}

#[cfg(windows)]
fn apply_dark_titlebar(window: &tao::window::Window) {
    use tao::platform::windows::WindowExtWindows;
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    let hwnd = window.hwnd() as *mut core::ffi::c_void;
    let dark: i32 = 1;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            20,
            std::ptr::addr_of!(dark).cast(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(not(windows))]
fn apply_dark_titlebar(_window: &tao::window::Window) {}

fn generate_token() -> String {
    use rand::Rng;
    let mut bytes = [0u8; 24];
    rand::rng().fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn check_auth(headers: &HeaderMap, state: &InstallerState) -> Result<(), Response> {
    let got = headers
        .get("x-mc-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if got != state.token {
        return Err((StatusCode::UNAUTHORIZED, Json(json!({"error": "Unauthorized"}))).into_response());
    }
    Ok(())
}

async fn serve_index(
    State(state): State<InstallerState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if q.get("token").map(String::as_str) != Some(state.token.as_str()) {
        return (StatusCode::FORBIDDEN, "Invalid token").into_response();
    }
    Html(UI_HTML.replace("__MC_SETUP_TOKEN__", &state.token)).into_response()
}

async fn serve_logo() -> Response {
    (
        [(header::CONTENT_TYPE, HeaderValue::from_static("image/png"))],
        LOGO_PNG,
    )
        .into_response()
}

async fn api_init(headers: HeaderMap, State(state): State<InstallerState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let lang = *state.language.lock().unwrap_or_else(|e| e.into_inner());
    let prog = state.progress.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Json(json!({
        "language": lang.code(),
        "dictionaries": i18n::all_dictionaries(),
        "defaultInstallDir": state.default_install_dir,
        "defaultDataDir": state.default_data_dir,
        "noShortcuts": state.no_shortcuts,
        "progress": prog,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct LangReq {
    language: String,
}

async fn api_lang(
    headers: HeaderMap,
    State(state): State<InstallerState>,
    Json(req): Json<LangReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    if let Some(l) = Lang::from_code(&req.language) {
        *state.language.lock().unwrap_or_else(|e| e.into_inner()) = l;
        return Json(json!({ "ok": true, "language": l.code() })).into_response();
    }
    (StatusCode::BAD_REQUEST, Json(json!({"error": "Unsupported language"}))).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PickDirReq {
    #[serde(default)]
    initial_dir: String,
}

async fn api_pick_dir(
    headers: HeaderMap,
    State(state): State<InstallerState>,
    Json(req): Json<PickDirReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let path = tokio::task::spawn_blocking(move || {
        let mut d = rfd::FileDialog::new();
        let init = PathBuf::from(req.initial_dir.trim());
        if init.is_dir() {
            d = d.set_directory(init);
        }
        d.pick_folder().map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten();
    Json(json!({ "path": path })).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartInstallReq {
    install_dir: String,
    data_dir: String,
    create_start_menu: bool,
    create_desktop_shortcut: bool,
    language: String,
}

async fn api_install(
    headers: HeaderMap,
    State(state): State<InstallerState>,
    Json(req): Json<StartInstallReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    {
        let mut p = state.progress.lock().unwrap_or_else(|e| e.into_inner());
        if p.phase == "installing" {
            return (StatusCode::CONFLICT, Json(json!({"error": "Install already in progress"}))).into_response();
        }
        p.phase = "installing".into();
        p.percent = 5;
        p.step_key = "progress.staging".into();
        p.error = None;
        p.summary = None;
    }
    let lang = Lang::from_code(&req.language).unwrap_or_else(i18n::detect_default_lang);
    let opts = InstallOptions {
        install_dir: PathBuf::from(req.install_dir.trim()),
        data_dir: PathBuf::from(req.data_dir.trim()),
        create_start_menu: !state.no_shortcuts && req.create_start_menu,
        create_desktop_shortcut: !state.no_shortcuts && req.create_desktop_shortcut,
        register_uninstaller: !state.no_shortcuts,
        language: lang,
    };
    let progress = Arc::clone(&state.progress);
    tokio::task::spawn_blocking(move || {
        let res = install_engine::run_install(&opts, PAYLOAD_TAR_GZ, |pct, key| {
            let mut p = progress.lock().unwrap_or_else(|e| e.into_inner());
            p.percent = pct;
            p.step_key = key.to_owned();
        });
        let mut p = progress.lock().unwrap_or_else(|e| e.into_inner());
        match res {
            Ok(summary) => {
                p.phase = "done".into();
                p.percent = 100;
                p.step_key = "done.heading".into();
                p.summary = Some(summary);
            }
            Err(err) => {
                p.phase = "error".into();
                p.error = Some(err);
            }
        }
    });
    Json(json!({ "ok": true })).into_response()
}

async fn api_progress(headers: HeaderMap, State(state): State<InstallerState>) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    let prog = state.progress.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Json(prog).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FinishReq {
    #[serde(default)]
    launch: bool,
}

async fn api_finish(
    headers: HeaderMap,
    State(state): State<InstallerState>,
    Json(req): Json<FinishReq>,
) -> Response {
    if let Err(r) = check_auth(&headers, &state) {
        return r;
    }
    if req.launch {
        let launcher_exe = state
            .progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .summary
            .as_ref()
            .map(|s| PathBuf::from(&s.launcher_exe));
        if let Some(exe) = launcher_exe
            && exe.is_file()
        {
            let _ = std::process::Command::new(&exe).spawn();
        }
    }
    let _ = state.proxy.send_event(UserEvent::CloseWindow);
    Json(json!({ "ok": true })).into_response()
}

fn main() {
    let cli = parse_args();
    let initial_lang = cli.lang.unwrap_or_else(i18n::detect_default_lang);
    let default_install = cli
        .install_dir
        .clone()
        .unwrap_or_else(install_engine::default_install_dir);
    let default_data = cli
        .data_dir
        .clone()
        .unwrap_or_else(install_engine::default_data_dir);

    if cli.silent {
        let opts = InstallOptions {
            install_dir: default_install,
            data_dir: default_data,
            create_start_menu: !cli.no_shortcuts,
            create_desktop_shortcut: false,
            register_uninstaller: !cli.no_shortcuts,
            language: initial_lang,
        };
        match install_engine::run_install(&opts, PAYLOAD_TAR_GZ, |_, _| {}) {
            Ok(summary) => {
                println!(
                    "{}",
                    serde_json::to_string(&summary).unwrap_or_else(|_| "{}".into())
                );
                std::process::exit(0);
            }
            Err(err) => {
                eprintln!("ModularChat Setup error: {err}");
                std::process::exit(1);
            }
        }
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    let token = generate_token();
    let state = InstallerState {
        token: token.clone(),
        language: Arc::new(Mutex::new(initial_lang)),
        default_install_dir: default_install.to_string_lossy().into_owned(),
        default_data_dir: default_data.to_string_lossy().into_owned(),
        no_shortcuts: cli.no_shortcuts,
        progress: Arc::new(Mutex::new(ProgressState {
            phase: "idle".into(),
            percent: 0,
            step_key: "step.1".into(),
            summary: None,
            error: None,
        })),
        proxy,
    };

    let router = Router::new()
        .route("/", get(serve_index))
        .route("/assets/logo.png", get(serve_logo))
        .route("/api/init", get(api_init))
        .route("/api/lang", post(api_lang))
        .route("/api/pick-dir", post(api_pick_dir))
        .route("/api/install", post(api_install))
        .route("/api/progress", get(api_progress))
        .route("/api/finish", post(api_finish))
        .with_state(state);

    let (port, _srv) = rt.block_on(async move {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind setup control port");
        let port = listener.local_addr().expect("local addr").port();
        let h = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        (port, h)
    });

    let title = i18n::dictionary(initial_lang)
        .get("window.title")
        .copied()
        .unwrap_or("ModularChat 5.0.6 — Setup");

    let mut builder = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(900.0, 640.0))
        .with_min_inner_size(LogicalSize::new(820.0, 580.0))
        .with_resizable(true)
        .with_maximized(false)
        .with_fullscreen(None);
    if let Some(icon) = decode_window_icon() {
        builder = builder.with_window_icon(Some(icon));
    }

    let window = builder.build(&event_loop).expect("create setup window");
    apply_dark_titlebar(&window);

    if let Some(monitor) = window.primary_monitor().or_else(|| window.current_monitor()) {
        let scale = monitor.scale_factor();
        let screen = monitor.size().to_logical::<f64>(scale);
        let x = ((screen.width - 900.0) / 2.0).max(24.0);
        let y = ((screen.height - 640.0) / 2.0).max(24.0);
        window.set_outer_position(LogicalPosition::new(x, y));
    }

    let wv_temp = std::env::temp_dir().join(format!("ModularChat-Setup-WV2-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&wv_temp);
    let mut web_context = WebContext::new(Some(wv_temp.clone()));
    let url = format!("http://127.0.0.1:{port}/?token={token}");

    let _webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(&url)
        .with_background_color((16, 11, 16, 255))
        .build(&window)
        .expect("initialize setup WebView2");

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::CloseWindow)
            | Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let _ = std::fs::remove_dir_all(&wv_temp);
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
