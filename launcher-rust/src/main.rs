#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use modularchat_launcher::{api, config, i18n, logs::LogBuffer};
use std::path::PathBuf;
use std::sync::Arc;
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

#[derive(Debug)]
enum LauncherEvent {
    SetTitle(String),
    SetTheme(String),
    SetIcon(String),
}

struct CliArgs {
    data_dir: Option<PathBuf>,
    config_path: Option<PathBuf>,
    lang: Option<i18n::Lang>,
    smoke_test: bool,
}

fn parse_args() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut out = CliArgs {
        data_dir: None,
        config_path: None,
        lang: None,
        smoke_test: false,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                if let Some(v) = args.next() {
                    out.data_dir = Some(PathBuf::from(v));
                }
            }
            "--config" => {
                if let Some(v) = args.next() {
                    out.config_path = Some(PathBuf::from(v));
                }
            }
            "--lang" => {
                if let Some(v) = args.next() {
                    out.lang = i18n::Lang::from_code(&v);
                }
            }
            "--smoke-test" => {
                out.smoke_test = true;
            }
            _ => {}
        }
    }
    out
}

fn decode_window_icon(variant: &str) -> Option<Icon> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(api::logo_png_for(variant)));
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
fn apply_titlebar_theme(window: &tao::window::Window, dark_mode: bool) {
    use tao::platform::windows::WindowExtWindows;
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    let hwnd = window.hwnd() as *mut core::ffi::c_void;
    let dark: i32 = if dark_mode { 1 } else { 0 };
    // DWMWA_USE_IMMERSIVE_DARK_MODE = 20 (Windows 10 2004+ & Windows 11).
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
fn apply_titlebar_theme(_window: &tao::window::Window, _dark_mode: bool) {}

fn generate_session_token() -> String {
    use rand::Rng;
    let mut bytes = [0u8; 32];
    rand::rng().fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn main() {
    let cli = parse_args();
    let paths = config::discover_runtime_paths(cli.config_path.clone(), cli.data_dir.clone());
    let fallback_data = cli
        .data_dir
        .clone()
        .unwrap_or_else(|| config::default_data_dir(paths.repo_root.as_deref()));

    let mut cfg = config::load_config(&paths.config_path, fallback_data.clone());
    if let Some(ref forced_data) = cli.data_dir {
        cfg.data_dir = forced_data.to_string_lossy().into_owned();
    }
    if let Some(forced_lang) = cli.lang {
        cfg.language = Some(forced_lang);
    }

    let logs = LogBuffer::new();
    logs.info(
        "launcher",
        format!(
            "ModularChat 5.0.7 Server Manager ready (locale={}, dataDir={})",
            cfg.effective_language().code(),
            cfg.data_dir
        ),
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    let event_loop = if cli.smoke_test {
        None
    } else {
        Some(EventLoopBuilder::<LauncherEvent>::with_user_event().build())
    };

    let token = generate_session_token();
    let mut state = api::AppState::new(token.clone(), cfg.clone(), paths.clone(), logs);
    if let Some(ref el) = event_loop {
        let proxy_title = el.create_proxy();
        state.on_title_change = Some(Arc::new(move |title| {
            let _ = proxy_title.send_event(LauncherEvent::SetTitle(title));
        }));
        let proxy_theme = el.create_proxy();
        state.on_theme_change = Some(Arc::new(move |theme| {
            let _ = proxy_theme.send_event(LauncherEvent::SetTheme(theme));
        }));
        let proxy_icon = el.create_proxy();
        state.on_icon_change = Some(Arc::new(move |icon| {
            let _ = proxy_icon.send_event(LauncherEvent::SetIcon(icon));
        }));
    }
    let router = api::router(state.clone());

    let (port, _server_task) = rt.block_on(async move {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback control port");
        let port = listener.local_addr().expect("local addr").port();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        (port, handle)
    });

    if cli.smoke_test {
        let diag = serde_json::json!({
            "ok": true,
            "port": port,
            "language": cfg.effective_language().code(),
            "dataDir": cfg.data_dir,
            "configPath": paths.config_path,
            "serverExe": paths.server_exe,
            "clientDist": paths.client_dist,
        });
        println!("{diag}");
        rt.block_on(async {
            let _ = state.server.stop().await;
        });
        return;
    }

    let event_loop = event_loop.expect("gui event loop");
    let initial_title = i18n::dictionary(cfg.effective_language())
        .get("app.title")
        .copied()
        .unwrap_or("ModularChat 5.0.7 — Server Manager");

    let mut builder = WindowBuilder::new()
        .with_title(initial_title)
        .with_inner_size(LogicalSize::new(1180.0, 720.0))
        .with_min_inner_size(LogicalSize::new(980.0, 620.0))
        .with_resizable(true)
        .with_maximized(false)
        .with_fullscreen(None);

    if let Some(icon) = decode_window_icon(&cfg.app_icon) {
        builder = builder.with_window_icon(Some(icon));
    }

    let window = builder.build(&event_loop).expect("create desktop window");
    let is_light_initial = cfg.theme.eq_ignore_ascii_case("light");
    apply_titlebar_theme(&window, !is_light_initial);

    // Center window on primary monitor cleanly.
    if let Some(monitor) = window.primary_monitor().or_else(|| window.current_monitor()) {
        let scale = monitor.scale_factor();
        let screen = monitor.size().to_logical::<f64>(scale);
        let x = ((screen.width - 1180.0) / 2.0).max(24.0);
        let y = ((screen.height - 720.0) / 2.0).max(24.0);
        window.set_outer_position(LogicalPosition::new(x, y));
    }

    let _ = std::fs::create_dir_all(&paths.webview_data_dir);
    let mut web_context = WebContext::new(Some(paths.webview_data_dir.clone()));
    let ui_url = format!("http://127.0.0.1:{port}/?token={token}");
    let bg = if is_light_initial {
        (247, 240, 245, 255)
    } else {
        (16, 11, 16, 255)
    };

    let _webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(&ui_url)
        .with_background_color(bg)
        .with_devtools(cfg!(debug_assertions))
        .build(&window)
        .expect("initialize Edge WebView2");

    let cleanup_webview_temp = cli.data_dir.is_some() || cli.config_path.is_some();
    let webview_dir_to_clean = paths.webview_data_dir.clone();

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(LauncherEvent::SetTitle(title)) => {
                window.set_title(&title);
            }
            Event::UserEvent(LauncherEvent::SetTheme(theme)) => {
                apply_titlebar_theme(&window, !theme.eq_ignore_ascii_case("light"));
            }
            Event::UserEvent(LauncherEvent::SetIcon(icon)) => {
                if let Some(decoded) = decode_window_icon(&icon) {
                    window.set_window_icon(Some(decoded));
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                rt.block_on(async {
                    let _ = state.server.stop().await;
                });
                if cleanup_webview_temp {
                    let _ = std::fs::remove_dir_all(&webview_dir_to_clean);
                }
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
