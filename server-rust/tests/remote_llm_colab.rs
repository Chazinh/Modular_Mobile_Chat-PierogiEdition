use axum::{
    Json, Router,
    body::Body,
    extract::ConnectInfo,
    http::{HeaderMap, Request as HttpRequest, StatusCode},
    response::IntoResponse,
    routing::{get, post},
};
use http_body_util::BodyExt;
use modularchat_server::{
    api::{self, AppState},
    config::Config,
    providers::{DEFAULT_REMOTE_LLM_MODEL, Providers, REMOTE_LLM_PROVIDER_ID, health_url},
    rules,
    store::Request,
};
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU16, Ordering},
    },
    time::Duration,
};
use tower::ServiceExt;

const TEST_TOKEN: &str = "colab_test_token_0123456789abcdef0123456789abcdef0123456789abcd";

struct MockColab {
    url: String,
    health_status: Arc<AtomicU16>,
    chat_status: Arc<AtomicU16>,
    captured_auth: Arc<Mutex<Vec<Option<String>>>>,
    captured_bodies: Arc<Mutex<Vec<Value>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for MockColab {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn start_mock_colab() -> MockColab {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}/v1");

    let health_status = Arc::new(AtomicU16::new(200));
    let chat_status = Arc::new(AtomicU16::new(200));
    let captured_auth = Arc::new(Mutex::new(Vec::new()));
    let captured_bodies = Arc::new(Mutex::new(Vec::new()));

    let h_status = health_status.clone();
    let c_status = chat_status.clone();
    let auth_log = captured_auth.clone();
    let body_log = captured_bodies.clone();

    let app = Router::new()
        .route(
            "/health",
            get(move || {
                let h_status = h_status.clone();
                async move {
                    let code = h_status.load(Ordering::SeqCst);
                    if code == 200 {
                        (StatusCode::OK, Json(json!({"ok": true, "status": "ok"}))).into_response()
                    } else {
                        (
                            StatusCode::from_u16(code).unwrap_or(StatusCode::SERVICE_UNAVAILABLE),
                            Json(json!({"ok": false, "status": "offline", "error": "Colab GPU offline"})),
                        )
                            .into_response()
                    }
                }
            }),
        )
        .route(
            "/v1/chat/completions",
            post(move |headers: HeaderMap, Json(body): Json<Value>| {
                let c_status = c_status.clone();
                let auth_log = auth_log.clone();
                let body_log = body_log.clone();
                async move {
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned);
                    auth_log.lock().unwrap().push(auth);
                    body_log.lock().unwrap().push(body.clone());

                    let code = c_status.load(Ordering::SeqCst);
                    if code == 502 {
                        return (
                            StatusCode::BAD_GATEWAY,
                            Json(json!({"error": "COLAB_TUNNEL_UNREACHABLE"})),
                        )
                            .into_response();
                    }
                    if code == 503 {
                        return (
                            StatusCode::SERVICE_UNAVAILABLE,
                            Json(json!({"error": "Colab GPU offline"})),
                        )
                            .into_response();
                    }
                    if code == 504 {
                        return (
                            StatusCode::GATEWAY_TIMEOUT,
                            Json(json!({"error": "Gateway timeout"})),
                        )
                            .into_response();
                    }
                    if code == 530 {
                        return (
                            StatusCode::from_u16(530).unwrap(),
                            "error code: 1033",
                        )
                            .into_response();
                    }
                    if code == 531 {
                        // Sentinel: fail first attempt with HTTP 530, then recover to 200 on retry.
                        c_status.store(200, Ordering::SeqCst);
                        return (
                            StatusCode::from_u16(530).unwrap(),
                            "error code: 1033",
                        )
                            .into_response();
                    }

                    if body["stream"] == true {
                        let c1 = json!({"choices":[{"delta":{"content":"Lia: Olá do Colab! "}}]});
                        let c2 = json!({"choices":[{"delta":{"content":"Tudo pronto."},"finish_reason":"stop"}],"usage":{"prompt_tokens":42,"completion_tokens":8}});
                        let stream = futures_util::stream::iter(vec![
                            Ok::<_, std::io::Error>(format!("data: {c1}\n\n")),
                            Ok::<_, std::io::Error>(format!("data: {c2}\n\n")),
                            Ok::<_, std::io::Error>("data: [DONE]\n\n".to_string()),
                        ]);
                        return (
                            [("content-type", "text/event-stream")],
                            Body::from_stream(stream),
                        )
                            .into_response();
                    }
                    Json(json!({
                        "choices": [{"finish_reason": "stop", "message": {"content": "Lia: Olá do Colab!"}}]
                    }))
                    .into_response()
                }
            }),
        );

    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });

    MockColab {
        url,
        health_status,
        chat_status,
        captured_auth,
        captured_bodies,
        task,
    }
}

fn isolated_config(dir: &Path, providers: Option<Arc<Providers>>) -> Config {
    Config {
        data_dir: dir.into(),
        dist: dir.join("absent"),
        address: "127.0.0.1:0".parse().unwrap(),
        require_pairing: false,
        providers,
        max_generations: 1,
        production: false,
        native_lib_dir: None,
        review: false,
    }
}

async fn api_call(state: &AppState, method: &str, path: &str, body: Value) -> (u16, Value) {
    let req = HttpRequest::builder()
        .method(method)
        .uri(path)
        .extension(ConnectInfo("127.0.0.1:1".parse::<SocketAddr>().unwrap()))
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {TEST_TOKEN}"))
        .body(if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        })
        .unwrap();
    let resp = api::router(state.clone()).oneshot(req).await.unwrap();
    let status = resp.status().as_u16();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn sse_call(state: &AppState, method: &str, path: &str, body: Value) -> (u16, Vec<Value>) {
    let req = HttpRequest::builder()
        .method(method)
        .uri(path)
        .extension(ConnectInfo("127.0.0.1:1".parse::<SocketAddr>().unwrap()))
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {TEST_TOKEN}"))
        .body(if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        })
        .unwrap();
    let resp = api::router(state.clone()).oneshot(req).await.unwrap();
    let status = resp.status().as_u16();
    let bytes = tokio::time::timeout(Duration::from_secs(10), resp.into_body().collect())
        .await
        .unwrap()
        .unwrap()
        .to_bytes();
    let text = std::str::from_utf8(&bytes).unwrap();
    let events = text
        .lines()
        .filter_map(|line| {
            line.strip_prefix("data:")
                .and_then(|d| serde_json::from_str::<Value>(d.trim()).ok())
        })
        .collect();
    (status, events)
}

#[test]
fn health_url_strips_trailing_slash_and_v1() {
    assert_eq!(
        health_url("https://gemma-colab.example.workers.dev/v1"),
        "https://gemma-colab.example.workers.dev/health"
    );
    assert_eq!(
        health_url("https://gemma-colab.example.workers.dev/v1/"),
        "https://gemma-colab.example.workers.dev/health"
    );
    assert_eq!(
        health_url("https://gemma-colab.example.workers.dev/"),
        "https://gemma-colab.example.workers.dev/health"
    );
    assert_eq!(
        health_url("http://127.0.0.1:8080"),
        "http://127.0.0.1:8080/health"
    );
}

#[tokio::test]
async fn remote_llm_crud_redaction_reload_and_health() {
    let colab = start_mock_colab().await;
    let dir = tempfile::tempdir().unwrap();

    // Base 9Router provider (default index 0) must remain default when colab is overlaid.
    let base_9router = Providers::from_json(&json!({
        "default": "9router",
        "providers": [
            {"id": "9router", "baseUrl": "http://127.0.0.1:1/v1", "models": ["cbai/deepseek-v4.1-flash"]}
        ]
    }))
    .unwrap();

    let state = AppState::new(isolated_config(dir.path(), Some(Arc::new(base_9router.clone())))).await.unwrap();
    state.runner.stop();

    // Initially unconfigured
    let (status, initial) = api_call(&state, "GET", "/api/remote-llm", Value::Null).await;
    assert_eq!(status, 200);
    assert_eq!(initial["enabled"], false);
    assert_eq!(initial["model"], DEFAULT_REMOTE_LLM_MODEL);
    assert_eq!(initial["hasApiKey"], false);

    // Health when unconfigured -> 503
    let (status, health) = api_call(&state, "GET", "/api/remote-llm/health", Value::Null).await;
    assert_eq!(status, 503);
    assert_eq!(health["ok"], false);

    // Subscribe to events before PUT
    let mut events = state.events.subscribe();

    // PUT configures colab provider, redacts secret, preserves 9router default, broadcasts providers event
    let (status, saved) = api_call(
        &state,
        "PUT",
        "/api/remote-llm",
        json!({
            "baseUrl": format!("{}/", colab.url),
            "apiKey": "COLAB_SECRET_XYZ",
            "model": "gemma-4-31b"
        }),
    )
    .await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["enabled"], true);
    assert_eq!(saved["providerId"], REMOTE_LLM_PROVIDER_ID);
    assert_eq!(saved["baseUrl"], colab.url);
    assert_eq!(saved["model"], "gemma-4-31b");
    assert_eq!(saved["hasApiKey"], true);
    assert!(!saved.to_string().contains("COLAB_SECRET_XYZ"));

    let evt = tokio::time::timeout(Duration::from_secs(1), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(evt, json!({"type": "providers"}));

    // Check RuntimeProviders keeps 9router default and exposes colab:gemma-4-31b
    let snap = state.providers.snapshot().unwrap();
    assert_eq!(snap.default_provider().id, "9router");
    let (resolved_p, resolved_m) = snap.resolve("colab:gemma-4-31b");
    assert_eq!(resolved_p.id, "colab");
    assert_eq!(resolved_m, "gemma-4-31b");

    // GET /api/models & /api/presets advertise colab:gemma-4-31b and gemma-4
    let (status, models_res) = api_call(&state, "GET", "/api/models", Value::Null).await;
    assert_eq!(status, 200, "{models_res}");
    assert!(models_res["models"].as_array().unwrap().contains(&json!("colab:gemma-4-31b")));

    // PUT omitting apiKey on same normalized URL preserves existing secret
    let (status, updated) = api_call(
        &state,
        "PUT",
        "/api/remote-llm",
        json!({
            "baseUrl": format!("{}/", colab.url),
            "model": "gemma-4-31b"
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(updated["hasApiKey"], true);
    assert_eq!(
        state
            .providers
            .snapshot()
            .unwrap()
            .resolve("colab:gemma-4-31b")
            .0
            .api_key
            .as_deref(),
        Some("COLAB_SECRET_XYZ")
    );

    // Health check 200 and 503
    let (status, h200) = api_call(&state, "GET", "/api/remote-llm/health", Value::Null).await;
    assert_eq!(status, 200, "{h200}");
    assert_eq!(h200["ok"], true);
    assert_eq!(h200["httpStatus"], 200);
    assert!(h200["url"].as_str().unwrap().ends_with("/health"));

    colab.health_status.store(503, Ordering::SeqCst);
    let (status, h503) = api_call(&state, "GET", "/api/remote-llm/health", Value::Null).await;
    assert_eq!(status, 503, "{h503}");
    assert_eq!(h503["ok"], false);
    assert_eq!(h503["httpStatus"], 503);
    assert_eq!(h503["error"], "Colab GPU offline");

    // Reload from disk in a fresh AppState using remote-llm.json
    assert!(dir.path().join("remote-llm.json").is_file());
    state.shutdown().await;

    let reloaded_providers = Providers::load(dir.path(), None).unwrap().unwrap();
    assert_eq!(reloaded_providers.resolve("colab:gemma-4-31b").0.api_key.as_deref(), Some("COLAB_SECRET_XYZ"));

    let state2 = AppState::new(isolated_config(dir.path(), Some(Arc::new(base_9router)))).await.unwrap();
    state2.runner.stop();
    let (status, reloaded_get) = api_call(&state2, "GET", "/api/remote-llm", Value::Null).await;
    assert_eq!(status, 200);
    assert_eq!(reloaded_get["enabled"], true);
    assert_eq!(reloaded_get["hasApiKey"], true);
    assert_eq!(reloaded_get["baseUrl"], colab.url);

    // clearKey: true removes key on same URL
    let (status, cleared_key) = api_call(
        &state2,
        "PUT",
        "/api/remote-llm",
        json!({
            "baseUrl": colab.url,
            "clearKey": true,
            "model": "gemma-4-31b"
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(cleared_key["hasApiKey"], false);

    // Disable removes remote-llm.json and removes colab from RuntimeProviders
    let (status, disabled) = api_call(
        &state2,
        "PUT",
        "/api/remote-llm",
        json!({ "enabled": false }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(disabled["enabled"], false);
    assert!(!dir.path().join("remote-llm.json").exists());
    assert!(
        state2
            .providers
            .snapshot()
            .unwrap()
            .resolve("colab:gemma-4-31b")
            .0
            .id
            == "9router"
    );

    state2.shutdown().await;
}

#[tokio::test]
async fn remote_llm_android_vault_persistence_works() {
    let colab = start_mock_colab().await;
    let dir = tempfile::tempdir().unwrap();
    let native = tempfile::tempdir().unwrap();
    let mut cfg = Config::for_android(dir.path(), native.path()).unwrap();
    cfg.address = "127.0.0.1:0".parse().unwrap();

    let state = AppState::new(cfg.clone()).await.unwrap();
    state.runner.stop();
    state
        .store
        .call(Request::AddDevice {
            name: "Android test".into(),
            token_hash: rules::hash(TEST_TOKEN),
        })
        .await
        .unwrap();

    let (status, saved) = api_call(
        &state,
        "PUT",
        "/api/remote-llm",
        json!({
            "baseUrl": colab.url,
            "apiKey": "ANDROID_SECRET_KEY",
            "model": "gemma-4-31b"
        }),
    )
    .await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["enabled"], true);
    assert_eq!(saved["hasApiKey"], true);
    assert!(!saved.to_string().contains("ANDROID_SECRET_KEY"));
    assert!(!dir.path().join("remote-llm.json").exists(), "Android must store in encrypted vault, not plain JSON");
    state.shutdown().await;

    let state2 = AppState::new(cfg).await.unwrap();
    state2.runner.stop();
    let (status, reloaded) = api_call(&state2, "GET", "/api/remote-llm", Value::Null).await;
    assert_eq!(status, 200);
    assert_eq!(reloaded["enabled"], true);
    assert_eq!(reloaded["hasApiKey"], true);
    assert_eq!(reloaded["baseUrl"], colab.url);
    state2.shutdown().await;
}

#[test]
fn env_loading_from_llm_base_url_works_in_isolated_process() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", "env_loading_fixture", "--ignored"])
        .env_clear()
        .env("LLM_BASE_URL", "https://gemma-colab.example.workers.dev/v1/")
        .env("LLM_API_KEY", "ENV_COLAB_SECRET")
        .env("LLM_MODEL", "gemma-4-31b")
        .env("MC_TEST_DATA_DIR", dir.path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        child.creation_flags(0x08000000);
    }
    let output = child.output().unwrap();
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "isolated environment subprocess fixture only"]
fn env_loading_fixture() {
    let dir = std::env::var_os("MC_TEST_DATA_DIR").unwrap();
    let loaded = Providers::load(Path::new(&dir), None).unwrap().unwrap();
    assert_eq!(loaded.default_provider().id, REMOTE_LLM_PROVIDER_ID);
    let (p, m) = loaded.resolve("colab:gemma-4-31b");
    assert_eq!(p.id, REMOTE_LLM_PROVIDER_ID);
    assert_eq!(p.base_url, "https://gemma-colab.example.workers.dev/v1");
    assert_eq!(p.api_key.as_deref(), Some("ENV_COLAB_SECRET"));
    assert_eq!(m, "gemma-4-31b");
    assert_eq!(p.context_window, 16384);
    assert_eq!(p.max_output, 4096);
}

#[tokio::test]
async fn colab_streaming_chat_turn_and_502_503_errors() {
    let colab = start_mock_colab().await;
    let dir = tempfile::tempdir().unwrap();
    let base_9router = Providers::from_json(&json!({
        "default": "9router",
        "providers": [
            {"id": "9router", "baseUrl": "http://127.0.0.1:1/v1", "models": ["cbai/deepseek-v4.1-flash"]}
        ]
    }))
    .unwrap();
    let state = AppState::new(isolated_config(dir.path(), Some(Arc::new(base_9router)))).await.unwrap();
    state.runner.stop();
    state
        .store
        .call(Request::SetGlobalSettings(json!({
            "botChars": 2000,
            "dialoguePct": 65,
            "monologueChars": 300
        })))
        .await
        .unwrap();

    let (status, _) = api_call(
        &state,
        "PUT",
        "/api/remote-llm",
        json!({
            "baseUrl": colab.url,
            "apiKey": "STREAM_SECRET",
            "model": "gemma-4-31b"
        }),
    )
    .await;
    assert_eq!(status, 200);

    let (status, chat) = api_call(
        &state,
        "POST",
        "/api/chats",
        json!({
            "name": "Colab Gemma 4",
            "persona": "Alex",
            "presetId": "gemma-4",
            "routeId": "colab:gemma-4-31b",
            "prompt": "Lia conversa no pátio da escola."
        }),
    )
    .await;
    assert_eq!(status, 201, "{chat}");
    assert_eq!(chat["presetId"], "gemma-4");
    assert_eq!(chat["routeId"], "colab:gemma-4-31b");
    assert!(chat["effort"].is_null());
    let chat_id = chat["id"].as_str().unwrap().to_string();

    // 1. Successful streaming turn
    let (status, events) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-colab-ok", "content": "Oi, Lia!"}),
    )
    .await;
    assert_eq!(status, 200);
    let done = events.iter().find(|e| e["done"] == true).expect("done event");
    assert_eq!(done["status"], "complete", "{done}");
    assert_eq!(done["message"]["content"], "Lia: Olá do Colab! Tudo pronto.");

    let sent_auth = colab.captured_auth.lock().unwrap().last().cloned().flatten();
    assert_eq!(sent_auth.as_deref(), Some("Bearer STREAM_SECRET"));
    let sent_body = colab.captured_bodies.lock().unwrap().last().cloned().unwrap();
    assert_eq!(sent_body["model"], "gemma-4-31b");
    assert!(sent_body.get("reasoning_effort").is_none());
    assert!(sent_body.get("thinking").is_none());

    // 2. 502 Tunnel unreachable -> PROVIDER_UNAVAILABLE
    colab.chat_status.store(502, Ordering::SeqCst);
    let (status, events) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-colab-502", "content": "Teste 502"}),
    )
    .await;
    assert_eq!(status, 200);
    let done_502 = events.iter().find(|e| e["done"] == true).expect("done 502");
    assert_eq!(done_502["status"], "error", "{done_502}");
    assert_eq!(done_502["code"], "PROVIDER_UNAVAILABLE", "{done_502}");
    assert!(
        done_502["error"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("colab"),
        "{done_502}"
    );

    // 3. 503 Colab GPU offline -> PROVIDER_UNAVAILABLE
    colab.chat_status.store(503, Ordering::SeqCst);
    let (status, events) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-colab-503", "content": "Teste 503"}),
    )
    .await;
    assert_eq!(status, 200);
    let done_503 = events.iter().find(|e| e["done"] == true).expect("done 503");
    assert_eq!(done_503["status"], "error", "{done_503}");
    assert_eq!(done_503["code"], "PROVIDER_UNAVAILABLE", "{done_503}");
    assert!(
        done_503["error"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("colab"),
        "{done_503}"
    );

    // 4. 504 Gateway Timeout -> UPSTREAM_TIMEOUT
    colab.chat_status.store(504, Ordering::SeqCst);
    let (status, events) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-colab-504", "content": "Teste 504"}),
    )
    .await;
    assert_eq!(status, 200);
    let done_504 = events.iter().find(|e| e["done"] == true).expect("done 504");
    assert_eq!(done_504["status"], "error", "{done_504}");
    assert_eq!(done_504["code"], "UPSTREAM_TIMEOUT", "{done_504}");

    // 5. Transient 530 (Cloudflare Tunnel 1033) retries once and completes cleanly
    colab.chat_status.store(531, Ordering::SeqCst);
    let (status, events) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-colab-530-retry", "content": "Teste 530 transitorio"}),
    )
    .await;
    assert_eq!(status, 200);
    let done_530_ok = events.iter().find(|e| e["done"] == true).expect("done 530 retry");
    assert_eq!(done_530_ok["status"], "complete", "{done_530_ok}");
    assert_eq!(done_530_ok["message"]["content"], "Lia: Olá do Colab! Tudo pronto.");

    // 6. Persistent 530 maps to PROVIDER_UNAVAILABLE with clear Colab message
    colab.chat_status.store(530, Ordering::SeqCst);
    let (status, events) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-colab-530-fail", "content": "Teste 530 persistente"}),
    )
    .await;
    assert_eq!(status, 200);
    let done_530 = events.iter().find(|e| e["done"] == true).expect("done 530");
    assert_eq!(done_530["status"], "error", "{done_530}");
    assert_eq!(done_530["code"], "PROVIDER_UNAVAILABLE", "{done_530}");
    assert!(
        done_530["error"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("530"),
        "{done_530}"
    );

    state.shutdown().await;
}
