use axum::{body::Body, extract::ConnectInfo, http::Request as HttpRequest};
use http_body_util::BodyExt;
use modularchat_server::{
    antigravity::DEFAULT_ANTIGRAVITY_ROUTE,
    api::{self, AppState},
    config::Config,
    local::LocalModels,
    store::Request,
};
use serde_json::{Value, json};
use std::{net::SocketAddr, path::Path, time::Duration};
use tower::ServiceExt;

// Mock ACP server supporting:
// - normal prompt replies echoing a marker from the latest user prompt
// - SLOW_CANCEL_TURN: waits for `session/cancel` from ModularChat, logs it, and responds with stopReason="cancelled"
const MOCK_ACP_EDIT_STOP_PY: &str = r#"import sys, json, os, threading, queue

log_path = os.environ.get("MC_MOCK_ACP_LOG", "")
def log(entry):
    if log_path:
        with open(log_path, "a", encoding="utf-8") as f:
            f.write(json.dumps(entry, ensure_ascii=False) + "\n")

send_lock = threading.Lock()
def send(obj):
    with send_lock:
        sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
        sys.stdout.flush()

inbox = queue.Queue()
def reader():
    for raw in sys.stdin:
        line = raw.strip()
        if line:
            inbox.put(json.loads(line))
    inbox.put(None)

threading.Thread(target=reader, daemon=True).start()

session_seq = 0
config_options = [
    {
        "id": "model",
        "category": "model",
        "type": "select",
        "currentValue": "gemini-helium",
        "options": [{"value": "gemini-helium", "name": "Gemini Helium"}],
    },
    {
        "id": "thought_level",
        "category": "thought_level",
        "type": "select",
        "currentValue": "low",
        "options": [
            {"value": "off", "name": "Off"},
            {"value": "low", "name": "Low"},
            {"value": "high", "name": "High"},
        ],
    },
]

while True:
    msg = inbox.get()
    if msg is None:
        break
    method = msg.get("method")
    req_id = msg.get("id")
    params = msg.get("params") or {}
    log({"method": method, "params": params})

    if method == "initialize":
        send({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "protocolVersion": 1,
                "agentInfo": {"name": "Antigravity ACP Mock", "version": "1.5.25-mock"},
                "agentCapabilities": {
                    "loadSession": True,
                    "sessionCapabilities": {"resume": {}, "close": {}, "load": {}},
                    "_meta": {"antigravity": {"systemPrompt": {"append": True}}},
                },
                "authMethods": [{"id": "oauth-personal", "name": "Log in with Google"}],
            },
        })
    elif method == "authenticate":
        send({"jsonrpc": "2.0", "id": req_id, "result": {}})
    elif method == "session/new":
        session_seq += 1
        sid = f"sess-edit-{session_seq}"
        log({"created_session": sid})
        send({"jsonrpc": "2.0", "id": req_id, "result": {"sessionId": sid, "configOptions": config_options}})
    elif method in ("session/resume", "session/load"):
        sid = params.get("sessionId")
        send({"jsonrpc": "2.0", "id": req_id, "result": {"sessionId": sid, "configOptions": config_options}})
    elif method == "session/set_config_option":
        send({"jsonrpc": "2.0", "id": req_id, "result": {"configOptions": config_options}})
    elif method == "session/close":
        send({"jsonrpc": "2.0", "id": req_id, "result": {}})
    elif method == "session/prompt":
        sid = params.get("sessionId")
        prompt_text = ((params.get("prompt") or [{}])[0].get("text") or "")
        log({"prompt_session": sid, "prompt_text": prompt_text})

        if "SLOW_CANCEL_TURN" in prompt_text:
            send({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "*Lia olha para a porta...* "},
                    },
                },
            })
            cancelled = False
            while True:
                try:
                    nxt = inbox.get(timeout=5.0)
                except queue.Empty:
                    break
                if nxt is None:
                    break
                log({"while_streaming": nxt})
                if nxt.get("method") == "session/cancel":
                    cancelled = True
                    break
            send({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "stopReason": "cancelled" if cancelled else "end_turn",
                    "usage": {"prompt_tokens": 40, "completion_tokens": 6},
                },
            })
        else:
            if "JARDIM_EDITADO" in prompt_text:
                reply = "*Lia sorri sob as flores do jardim.* Lia: Fico feliz que você veio para o jardim comigo!"
            elif "VARANDA_EDITADA" in prompt_text:
                reply = "*Lia se apoia na grade da varanda.* Lia: A brisa da varanda está ótima hoje!"
            else:
                reply = "*Lia acena na sala.* Lia: Olá, Alex!"
            send({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": reply},
                    },
                },
            })
            send({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "stopReason": "end_turn",
                    "usage": {"prompt_tokens": 50, "completion_tokens": 14},
                },
            })
"#;

fn isolated_config(dir: &Path) -> Config {
    Config {
        data_dir: dir.into(),
        dist: dir.join("absent"),
        address: "127.0.0.1:0".parse().unwrap(),
        require_pairing: false,
        providers: None,
        max_generations: 2,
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
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = api::router(state.clone()).oneshot(req).await.unwrap();
    let status = resp.status().as_u16();
    let bytes = tokio::time::timeout(Duration::from_secs(15), resp.into_body().collect())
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
fn edit_and_stop_antigravity_lifecycle_in_isolated_process() {
    let dir = tempfile::tempdir().unwrap();
    let mock_script = dir.path().join("mock_agy_edit_stop.py");
    let log_file = dir.path().join("acp.log");
    std::fs::write(&mock_script, MOCK_ACP_EDIT_STOP_PY).unwrap();

    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", "edit_and_stop_e2e_fixture", "--ignored"])
        .env("MC_ANTIGRAVITY_BIN", &mock_script)
        .env("MC_ANTIGRAVITY_ASSUME_AUTH", "1")
        .env("MC_MOCK_ACP_LOG", &log_file)
        .env("MC_TEST_DATA_DIR", dir.path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        child.creation_flags(0x08000000);
    }
    let output = child.output().unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
#[ignore = "isolated subprocess fixture for edit/stop Antigravity lifecycle"]
async fn edit_and_stop_e2e_fixture() {
    let data_dir = std::path::PathBuf::from(std::env::var_os("MC_TEST_DATA_DIR").unwrap());
    let log_file = std::path::PathBuf::from(std::env::var_os("MC_MOCK_ACP_LOG").unwrap());
    let state = AppState::new(isolated_config(&data_dir)).await.unwrap();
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

    let (status, chat) = api_call(
        &state,
        "POST",
        "/api/chats",
        json!({
            "name": "Teste Edit e Stop",
            "persona": "Alex",
            "presetId": "gemini-helium",
            "routeId": DEFAULT_ANTIGRAVITY_ROUTE,
            "effort": "low",
            "prompt": "Lia conversa em casa."
        }),
    )
    .await;
    assert_eq!(status, 201, "{chat}");
    let chat_id = chat["id"].as_str().unwrap().to_owned();

    // 1. Pre-begin stop with opId ("active") succeeds idempotently (200) and aborts matching start with 499.
    let (stop_early_status, stop_early_body) = api_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/generations/active/stop"),
        json!({ "opId": "op-cancelled-before-start" }),
    )
    .await;
    assert_eq!(stop_early_status, 200, "{stop_early_body}");
    assert_eq!(stop_early_body["ok"], true);
    assert_eq!(stop_early_body["already"], true);

    let (early_send_status, early_send_body) = api_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({
            "mode": "send",
            "content": "Esta mensagem foi cancelada antes de comecar.",
            "opId": "op-cancelled-before-start"
        }),
    )
    .await;
    assert_eq!(early_send_status, 499, "{early_send_body}");
    assert_eq!(early_send_body["code"], "GENERATION_CANCELLED");

    // 2. Turn 1 succeeds and establishes ACP session 1.
    let (s1, ev1) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({ "mode": "send", "content": "Oi Lia, estou na sala." }),
    )
    .await;
    assert_eq!(s1, 200);
    let done1 = ev1.iter().find(|e| e["done"] == true).expect("turn 1 done");
    assert_eq!(done1["status"], "complete", "{done1}");

    // 3. Turn 2 starts a slow stream, then we stop via "active" (without knowing gid).
    let state_bg = state.clone();
    let cid_bg = chat_id.clone();
    let slow_task = tokio::spawn(async move {
        sse_call(
            &state_bg,
            "POST",
            &format!("/api/chats/{cid_bg}/message"),
            json!({ "mode": "send", "content": "SLOW_CANCEL_TURN: Vou para a cozinha." }),
        )
        .await
    });

    // Wait until generation is active on the server.
    let mut active_gid = None;
    for _ in 0..80 {
        if let Some(g) = state.generation.get(&chat_id, None).await {
            active_gid = Some(g.id.clone());
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(active_gid.is_some(), "slow generation must become active");
    // Give ACP a brief moment to emit its first chunk before stopping.
    tokio::time::sleep(Duration::from_millis(120)).await;

    let stop_started = std::time::Instant::now();
    let (stop_status, stop_body) = api_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/generations/active/stop"),
        Value::Null,
    )
    .await;
    assert_eq!(stop_status, 200, "{stop_body}");
    assert_eq!(stop_body["ok"], true);
    assert!(
        stop_started.elapsed() < Duration::from_secs(3),
        "stop took too long: {:?}",
        stop_started.elapsed()
    );

    let (s2, ev2) = slow_task.await.unwrap();
    assert_eq!(s2, 200);
    let ack2 = ev2.iter().find(|e| e["ack"].is_object()).expect("turn 2 ack");
    let turn2_iid = ack2["ack"]["interactionId"].as_str().unwrap().to_owned();
    let done2 = ev2.iter().find(|e| e["done"] == true).expect("turn 2 done");
    assert_eq!(done2["status"], "interrupted", "{done2}");

    // Verify Context for TurnMode::Edit clears priorParts on current turn.
    let edit_ctx = state
        .store
        .call(Request::Context(json!({
            "convId": chat_id,
            "interactionId": turn2_iid,
            "overrideUserText": "JARDIM_EDITADO: Vamos ao jardim."
        })))
        .await
        .unwrap();
    assert_eq!(
        edit_ctx["current"]["priorParts"],
        json!([]),
        "edit context must not keep prior assistant parts"
    );

    // 4. Immediately edit Turn 2 and resend -> must generate a complete reply from the edited text
    // on the FIRST attempt without needing a follow-up regenerate.
    let (s3, ev3) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({
            "mode": "edit",
            "messageId": turn2_iid,
            "content": "JARDIM_EDITADO: Vamos ao jardim."
        }),
    )
    .await;
    assert_eq!(s3, 200);
    let ack3 = ev3.iter().find(|e| e["ack"].is_object()).expect("edit ack");
    let turn3_iid = ack3["ack"]["interactionId"].as_str().unwrap().to_owned();
    let done3 = ev3.iter().find(|e| e["done"] == true).expect("edit done");
    assert_eq!(done3["status"], "complete", "{done3}");
    let reply3 = done3["message"]["content"].as_str().unwrap_or_default();
    assert!(
        reply3.contains("jardim"),
        "edited turn must generate response based on edited text, got: {reply3}"
    );

    // 5. Editing an already-completed Turn 3 must ALSO close the live ACP session (never reuse)
    // and generate a fresh reply based on the second edit.
    let (s4, ev4) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({
            "mode": "edit",
            "messageId": turn3_iid,
            "content": "VARANDA_EDITADA: Vamos para a varanda."
        }),
    )
    .await;
    assert_eq!(s4, 200);
    let done4 = ev4.iter().find(|e| e["done"] == true).expect("second edit done");
    assert_eq!(done4["status"], "complete", "{done4}");
    let reply4 = done4["message"]["content"].as_str().unwrap_or_default();
    assert!(
        reply4.contains("varanda"),
        "second edit must generate response based on new edit, got: {reply4}"
    );

    // Inspect mock ACP log: confirm session/cancel was delivered AND edits created fresh sessions.
    let log_text = std::fs::read_to_string(&log_file).unwrap();
    let entries: Vec<Value> = log_text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let saw_cancel = entries.iter().any(|e| {
        e["method"] == "session/cancel" || e["while_streaming"]["method"] == "session/cancel"
    });
    assert!(
        saw_cancel,
        "stopping an Antigravity turn must deliver session/cancel to ACP"
    );

    let prompt_sessions: Vec<(String, String)> = entries
        .iter()
        .filter(|e| e["prompt_session"].is_string())
        .map(|e| {
            (
                e["prompt_session"].as_str().unwrap().to_owned(),
                e["prompt_text"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let edit1_entry = prompt_sessions
        .iter()
        .find(|(_, text)| text.contains("JARDIM_EDITADO"))
        .expect("edit 1 prompt logged");
    let edit2_entry = prompt_sessions
        .iter()
        .find(|(_, text)| text.contains("VARANDA_EDITADA"))
        .expect("edit 2 prompt logged");
    assert_ne!(
        edit1_entry.0, edit2_entry.0,
        "edit mode must never reuse the previous turn's ACP session"
    );
    assert!(
        !edit1_entry.1.contains("SLOW_CANCEL_TURN"),
        "edit 1 prompt must not leak the cancelled unedited turn"
    );

    state.generation.antigravity.shutdown().await;
}

#[test]
fn local_model_priority_prefers_deepseek_v4_qwen35_4b_q6_in_isolated_process() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", "local_model_priority_fixture", "--ignored"])
        .env("MC_LOCAL_HOME", dir.path())
        .env_remove("LOCAL_CHAT_MODEL");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        child.creation_flags(0x08000000);
    }
    let output = child.output().unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "isolated subprocess fixture for MC_LOCAL_HOME model priority"]
fn local_model_priority_fixture() {
    let home = std::path::PathBuf::from(std::env::var_os("MC_LOCAL_HOME").unwrap());
    let models = home.join("models");
    let llama = home.join("llama-cuda");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::create_dir_all(&llama).unwrap();
    std::fs::write(llama.join("llama-server.exe"), b"stub").unwrap();
    for name in [
        "Nemotron-3.5-Bolt-E4B-Q4_K_M.gguf",
        "Qwen3.5-4B-Q6_K.gguf",
        "DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic.Q6_K.gguf",
    ] {
        std::fs::write(models.join(name), b"stub").unwrap();
    }
    let cfg = isolated_config(&home.join("data"));
    let local = LocalModels::new(&cfg, reqwest::Client::new()).unwrap();
    assert_eq!(
        local.chat_model_path().file_name().and_then(|s| s.to_str()),
        Some("DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic.Q6_K.gguf")
    );
}

#[test]
fn stale_local_chat_model_env_falls_back_to_installed_model_in_isolated_process() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", "stale_local_chat_model_env_fixture", "--ignored"])
        .env("MC_LOCAL_HOME", dir.path())
        .env("MC_LOCAL_MODELS_ENABLED", "1")
        .env(
            "LOCAL_CHAT_MODEL",
            dir.path()
                .join("models")
                .join("Nemotron-3.5-Bolt-E4B-Q4_K_M.gguf"),
        )
        .env_remove("LLAMA_SERVER");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        child.creation_flags(0x08000000);
    }
    let output = child.output().unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "isolated subprocess fixture for stale LOCAL_CHAT_MODEL fallback"]
fn stale_local_chat_model_env_fixture() {
    let home = std::path::PathBuf::from(std::env::var_os("MC_LOCAL_HOME").unwrap());
    let models = home.join("models");
    let llama = home.join("llama-cuda");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::create_dir_all(&llama).unwrap();
    std::fs::write(llama.join("llama-server.exe"), b"stub").unwrap();

    // 1. When no model exists anywhere, chat remains unavailable.
    let cfg = isolated_config(&home.join("data"));
    let unavailable = LocalModels::new(&cfg, reqwest::Client::new()).unwrap();
    assert!(!unavailable.chat_available());

    // 2. When the new GGUF is installed but LOCAL_CHAT_MODEL still points to the deleted Nemotron file,
    // LocalModels::new must fall back to the installed GGUF instead of stalling memory jobs forever.
    std::fs::write(
        models.join("DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic.Q6_K.gguf"),
        b"stub",
    )
    .unwrap();
    let recovered = LocalModels::new(&cfg, reqwest::Client::new()).unwrap();
    assert_eq!(
        recovered
            .chat_model_path()
            .file_name()
            .and_then(|s| s.to_str()),
        Some("DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic.Q6_K.gguf")
    );
    assert!(recovered.chat_available());
}
