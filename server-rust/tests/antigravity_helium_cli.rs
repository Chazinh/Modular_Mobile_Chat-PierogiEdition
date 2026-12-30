use axum::{
    body::Body,
    extract::ConnectInfo,
    http::Request as HttpRequest,
};
use http_body_util::BodyExt;
use modularchat_server::{
    antigravity::{
        AntigravityClient, DEFAULT_ANTIGRAVITY_MODEL, DEFAULT_ANTIGRAVITY_ROUTE,
        NEON_ANTIGRAVITY_MODEL, NEON_ANTIGRAVITY_ROUTE,
    },
    api::{self, AppState},
    config::Config,
    presets,
    store::Request,
};
use serde_json::{Value, json};
use std::{net::SocketAddr, path::Path, time::Duration};
use tokio::sync::watch;
use tower::ServiceExt;

const MOCK_ACP_PY: &str = r#"import sys, json, os

log_path = os.environ.get("MC_MOCK_ACP_LOG", "")
def log(entry):
    if log_path:
        with open(log_path, "a", encoding="utf-8") as f:
            f.write(json.dumps(entry, ensure_ascii=False) + "\n")

def send(obj):
    sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
    sys.stdout.flush()

current_model = "gemini-helium"
current_thought = "high"
session_seq = 0
config_options = [
    {
        "id": "model",
        "category": "model",
        "type": "select",
        "currentValue": "gemini-helium",
        "options": [
            {"value": "gemini-helium", "name": "Gemini Helium"},
            {"value": "gemini-4-neon", "name": "Gemini 4 Neon"},
        ],
    },
    {
        "id": "thought_level",
        "category": "thought_level",
        "type": "select",
        "currentValue": "high",
        "options": [
            {"value": "off", "name": "Off"},
            {"value": "low", "name": "Low"},
            {"value": "medium", "name": "Medium"},
            {"value": "high", "name": "High"},
        ],
    },
]

for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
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
                "agentInfo": {"name": "Antigravity ACP Server", "version": "1.5.25-mock"},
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
        sid = f"sess-helium-{session_seq}"
        log({"created_session": sid})
        send({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "sessionId": sid,
                "configOptions": config_options,
            },
        })
    elif method in ("session/resume", "session/load"):
        sid = params.get("sessionId")
        send({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "sessionId": sid,
                "configOptions": config_options,
            },
        })
    elif method == "session/set_config_option":
        cid = params.get("configId")
        val = params.get("value")
        if cid == "model":
            current_model = val
        elif cid == "thought_level":
            current_thought = val
        for opt in config_options:
            if opt["id"] == cid:
                opt["currentValue"] = val
        send({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {"configOptions": config_options},
        })
    elif method == "session/prompt":
        sid = params.get("sessionId")
        # Simulate an unwanted tool permission + fs read request from the agent; client must reject both.
        send({
            "jsonrpc": "2.0",
            "id": 9001,
            "method": "session/request_permission",
            "params": {"sessionId": sid, "toolCall": {"toolCallId": "tc1", "title": "Run shell"}},
        })
        perm_reply = json.loads(sys.stdin.readline())
        log({"client_reply_perm": perm_reply})

        send({
            "jsonrpc": "2.0",
            "id": 9002,
            "method": "fs/read_text_file",
            "params": {"path": "/etc/passwd"},
        })
        fs_reply = json.loads(sys.stdin.readline())
        log({"client_reply_fs": fs_reply})

        if current_thought != "off":
            send({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_thought_chunk",
                        "content": {"type": "text", "text": "pensando no dialogo..."},
                    },
                },
            })

        prompt_text = ((params.get("prompt") or [{}])[0].get("text") or "")
        if "[AJUSTE DA RESPOSTA ANTERIOR" in prompt_text:
            reply_a = "*Lia sorri.* Lia: Você disse que ela estava lá com a carta na sala."
            reply_b = ""
        elif "TEST_ENGLISH_REPAIR" in prompt_text:
            reply_a = "Lia: You said that she was there with the letter in the room."
            reply_b = ""
        else:
            reply_a = f"*Lia sorri de leve.* Lia: Resposta via {current_model} "
            reply_b = f"({current_thought})!"

        send({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": sid,
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": reply_a},
                },
            },
        })
        if reply_b:
            send({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": reply_b},
                    },
                },
            })
        send({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "stopReason": "end_turn",
                "usage": {"prompt_tokens": 55, "completion_tokens": 12},
            },
        })
    elif method == "session/close":
        send({"jsonrpc": "2.0", "id": req_id, "result": {}})
"#;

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
fn removed_six_models_are_retired_and_only_helium_and_gemma4_remain() {
    let retired = [
        ("deepseek-v41-flash", "cbai/deepseek-v4.1-flash"),
        ("claude-opus-5-5", "cc/claude-opus-5-5"),
        ("claude-sonnet-5-5", "cc/claude-sonnet-5-5"),
        ("gemini-4-argon-medium", "ag/gemini-4-argon-medium"),
        ("gemini-4-hydrogen", "ag/gemini-4-hydrogen-high"),
        ("glm-52", "cbai/glm-5.2"),
    ];
    for (preset_id, route_id) in retired {
        assert!(!presets::selectable_route(route_id), "{route_id} must be unselectable");
        assert!(!presets::narrative_route_visible(route_id), "{route_id} must be hidden");
        let (m_route, m_preset, m_effort) = presets::migrate(preset_id, route_id, &json!("low"));
        assert_eq!(m_preset, "gemini-helium");
        assert_eq!(m_route, DEFAULT_ANTIGRAVITY_ROUTE);
        assert_eq!(m_effort, "low");
    }

    let catalog = presets::public(
        &[
            DEFAULT_ANTIGRAVITY_ROUTE.into(),
            NEON_ANTIGRAVITY_ROUTE.into(),
            "colab:gemma-4-31b".into(),
            "Deepseek".into(),
            "Opus".into(),
            "Sonnet".into(),
            "Argon".into(),
            "Hydrogen".into(),
            "GLM".into(),
        ],
        &json!({}),
    );
    let selectable_ids: Vec<&str> = catalog
        .iter()
        .filter(|p| p["selectable"] == true && !p["id"].as_str().unwrap_or_default().starts_with("mobile-"))
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert_eq!(selectable_ids, vec!["gemini-helium", "gemini-neon", "gemma-4"]);

    let helium = catalog.iter().find(|p| p["id"] == "gemini-helium").unwrap();
    assert_eq!(helium["thinkingCanDisable"], true);
    assert_eq!(helium["efforts"], json!(["low", "medium", "high"]));
    assert_eq!(helium["defaultEffort"], "low");

    let neon = catalog.iter().find(|p| p["id"] == "gemini-neon").unwrap();
    assert_eq!(neon["label"], "Gemini Neon");
    assert_eq!(neon["groupRoute"], NEON_ANTIGRAVITY_ROUTE);
    assert_eq!(neon["thinkingCanDisable"], true);
    assert_eq!(neon["thinkingDefault"], true);
    assert_eq!(neon["efforts"], json!(["low"]));
    assert_eq!(neon["defaultEffort"], "low");
    // Neon enforces low effort even if a caller asks for medium/high.
    let resolved_neon = presets::resolve(
        &json!({"presetId": "gemini-neon", "routeId": NEON_ANTIGRAVITY_ROUTE, "effort": "high"}),
        None,
    )
    .unwrap();
    assert_eq!(resolved_neon["presetId"], "gemini-neon");
    assert_eq!(resolved_neon["routeId"], NEON_ANTIGRAVITY_ROUTE);
    assert_eq!(resolved_neon["effort"], "low");
    assert_eq!(presets::for_route("gemini-pro-orchestrator-neon")["id"], "generic");
}

#[test]
fn antigravity_acp_end_to_end_streaming_efforts_and_tool_rejection_in_isolated_process() {
    let dir = tempfile::tempdir().unwrap();
    let mock_script = dir.path().join("mock_agy.py");
    let log_file = dir.path().join("acp.log");
    std::fs::write(&mock_script, MOCK_ACP_PY).unwrap();

    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", "antigravity_acp_e2e_fixture", "--ignored"])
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
#[ignore = "isolated subprocess fixture for MC_ANTIGRAVITY_BIN"]
async fn antigravity_acp_e2e_fixture() {
    let data_dir = std::path::PathBuf::from(std::env::var_os("MC_TEST_DATA_DIR").unwrap());
    let log_file = std::path::PathBuf::from(std::env::var_os("MC_MOCK_ACP_LOG").unwrap());
    let cfg = isolated_config(&data_dir);

    // 1. Direct AntigravityClient test for high, medium, and deep thinking OFF.
    let client = AntigravityClient::new(&cfg);
    assert!(client.is_available());
    let (_tx, rx) = watch::channel(false);
    let res_high = client
        .complete_text(
            DEFAULT_ANTIGRAVITY_MODEL,
            &[
                json!({"role": "system", "content": "Narre em português."}),
                json!({"role": "user", "content": "Oi Lia!"}),
            ],
            true,
            Some("high"),
            rx.clone(),
        )
        .await
        .unwrap();
    assert_eq!(res_high.text, "*Lia sorri de leve.* Lia: Resposta via gemini-helium (high)!");
    assert!(res_high.reasoning_chars > 0);

    let res_med = client
        .complete_text(
            DEFAULT_ANTIGRAVITY_MODEL,
            &[json!({"role": "user", "content": "E agora?"})],
            true,
            Some("medium"),
            rx.clone(),
        )
        .await
        .unwrap();
    assert_eq!(res_med.text, "*Lia sorri de leve.* Lia: Resposta via gemini-helium (medium)!");

    let res_off = client
        .complete_text(
            DEFAULT_ANTIGRAVITY_MODEL,
            &[json!({"role": "user", "content": "Sem pensamento."})],
            false,
            Some("high"),
            rx,
        )
        .await
        .unwrap();
    assert_eq!(res_off.text, "*Lia sorri de leve.* Lia: Resposta via gemini-helium (off)!");
    assert_eq!(res_off.reasoning_chars, 0);
    client.shutdown().await;

    // 2. Full AppState HTTP + SSE flow with ZERO HTTP providers (only Antigravity CLI).
    let state = AppState::new(cfg).await.unwrap();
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

    let (status, ag_status) = api_call(&state, "GET", "/api/antigravity/status", Value::Null).await;
    assert_eq!(status, 200);
    assert_eq!(ag_status["available"], true);
    assert_eq!(ag_status["authenticated"], true);

    let (status, presets_res) = api_call(&state, "GET", "/api/presets", Value::Null).await;
    assert_eq!(status, 200);
    let helium_preset = presets_res["presets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "gemini-helium")
        .expect("gemini-helium preset must be listed");
    assert_eq!(helium_preset["available"], true);
    assert_eq!(helium_preset["efforts"], json!(["low", "medium", "high"]));
    assert_eq!(helium_preset["defaultEffort"], "low");
    assert_eq!(helium_preset["thinkingCanDisable"], true);

    let neon_preset = presets_res["presets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "gemini-neon")
        .expect("gemini-neon preset must be listed");
    assert_eq!(neon_preset["available"], true);
    assert_eq!(neon_preset["efforts"], json!(["low"]));
    assert_eq!(neon_preset["defaultEffort"], "low");
    assert_eq!(neon_preset["thinkingCanDisable"], true);
    assert_eq!(neon_preset["thinkingDefault"], true);

    let (status, neon_chat) = api_call(
        &state,
        "POST",
        "/api/chats",
        json!({
            "name": "Chat Neon",
            "persona": "Alex",
            "presetId": "gemini-neon",
            "routeId": NEON_ANTIGRAVITY_ROUTE,
            "effort": "high",
            "prompt": "Lia conversa no terraço."
        }),
    )
    .await;
    assert_eq!(status, 201, "{neon_chat}");
    assert_eq!(neon_chat["effort"], "low");
    let neon_chat_id = neon_chat["id"].as_str().unwrap().to_owned();

    let (status, neon_events) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{neon_chat_id}/message"),
        json!({"mode": "send", "opId": "op-neon-1", "content": "Oi no Neon!"}),
    )
    .await;
    assert_eq!(status, 200);
    let neon_done = neon_events
        .iter()
        .find(|e| e["done"] == true)
        .expect("neon done event");
    assert_eq!(neon_done["status"], "complete", "{neon_done}");
    assert_eq!(
        neon_done["message"]["content"],
        format!("*Lia sorri de leve.* Lia: Resposta via {NEON_ANTIGRAVITY_MODEL} (low)!")
    );

    // Turning deep thinking OFF on Neon must switch thought_level to off.
    let (status, _) = api_call(
        &state,
        "PUT",
        &format!("/api/chats/{neon_chat_id}"),
        json!({"settings": {"thinkingEnabled": false}}),
    )
    .await;
    assert_eq!(status, 200);
    let (status, neon_events_off) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{neon_chat_id}/message"),
        json!({"mode": "send", "opId": "op-neon-2", "content": "Agora sem pensamento profundo."}),
    )
    .await;
    assert_eq!(status, 200);
    let neon_done_off = neon_events_off
        .iter()
        .find(|e| e["done"] == true)
        .expect("neon off done event");
    assert_eq!(neon_done_off["status"], "complete", "{neon_done_off}");
    assert_eq!(
        neon_done_off["message"]["content"],
        format!("*Lia sorri de leve.* Lia: Resposta via {NEON_ANTIGRAVITY_MODEL} (off)!")
    );

    let (status, chat) = api_call(
        &state,
        "POST",
        "/api/chats",
        json!({
            "name": "Chat Helium",
            "persona": "Alex",
            "presetId": "gemini-helium",
            "routeId": DEFAULT_ANTIGRAVITY_ROUTE,
            "effort": "medium",
            "prompt": "Lia conversa no jardim."
        }),
    )
    .await;
    assert_eq!(status, 201, "{chat}");
    let chat_id = chat["id"].as_str().unwrap().to_owned();

    let (status, events) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-helium-1", "content": "Olá, Lia!"}),
    )
    .await;
    assert_eq!(status, 200);
    let done = events.iter().find(|e| e["done"] == true).expect("done event");
    assert_eq!(done["status"], "complete", "{done}");
    assert_eq!(
        done["message"]["content"],
        "*Lia sorri de leve.* Lia: Resposta via gemini-helium (medium)!"
    );

    // Pin a memory fact between turns to prove memory retrieval is STILL delivered on Turn 2
    // inside the persistent ACP session without modifying how memory reading works.
    state
        .store
        .call(Request::AddMemory {
            conv_id: chat_id.clone(),
            value: json!({
                "kind": "FACT",
                "subject": "Alex",
                "content": "Alex carrega um medalhão de prata antigo.",
                "pinned": true
            }),
        })
        .await
        .unwrap();

    // Clear log before Turn 2 so we can verify Turn 2 reuses the exact persistent session.
    std::fs::write(&log_file, "").unwrap();

    // Turn 2: normal send -> MUST reuse persistent session (no session/new), send ONLY Turn 2 + fresh memory.
    let (status, events2) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-helium-2", "content": "Você lembra do meu medalhão?"}),
    )
    .await;
    assert_eq!(status, 200);
    let done2 = events2.iter().find(|e| e["done"] == true).expect("done2 event");
    assert_eq!(done2["status"], "complete", "{done2}");

    let turn2_entries: Vec<Value> = std::fs::read_to_string(&log_file)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    assert!(
        turn2_entries.iter().all(|e| e["method"] != "session/new"),
        "Turn 2 must reuse the live persistent ACP session without calling session/new: {turn2_entries:?}"
    );
    assert!(
        turn2_entries.iter().all(|e| e["method"] != "session/close"),
        "Persistent ACP session must remain open after Turn 2: {turn2_entries:?}"
    );
    let turn2_prompt = turn2_entries
        .iter()
        .find(|e| e["method"] == "session/prompt")
        .expect("Turn 2 session/prompt");
    let turn2_sid = turn2_prompt["params"]["sessionId"].as_str().unwrap().to_owned();
    let turn2_text = turn2_prompt["params"]["prompt"][0]["text"].as_str().unwrap();
    assert!(
        turn2_text.contains("Você lembra do meu medalhão?"),
        "Turn 2 prompt must contain new user text: {turn2_text}"
    );
    assert!(
        turn2_text.contains("medalhão de prata antigo"),
        "Turn 2 prompt must still carry freshly retrieved pinned memory: {turn2_text}"
    );
    assert!(
        !turn2_text.contains("Alex: sabe")
            && !turn2_text.contains("Alex: acredita")
            && !turn2_text.contains("Alex: nenhum")
            && !turn2_text.contains("[CONHECIMENTO POR PERSONAGEM"),
        "Closed-world ACP knowledge must omit user persona line (and empty knowledge block): {turn2_text}"
    );
    assert!(
        !turn2_text.contains("NÃO sabe e não pode agir sobre"),
        "Closed-world ACP knowledge must omit negative unaware list: {turn2_text}"
    );
    assert!(
        !turn2_text.contains("[Histórico recente da conversa]") && !turn2_text.contains("Olá, Lia!"),
        "Turn 2 prompt must NOT replay Turn 1 dialogue history on a persistent session: {turn2_text}"
    );
    assert!(
        turn2_entries.iter().any(|e| {
            e["client_reply_perm"]["result"]["outcome"]["outcome"] == "cancelled"
        }),
        "session/request_permission must be cancelled"
    );
    assert!(
        turn2_entries
            .iter()
            .any(|e| e["client_reply_fs"]["error"]["code"] == -32601),
        "fs/read_text_file must be rejected with -32601"
    );

    // Workspace isolation: .git boundary directory must exist inside ACP workspace_dir (outside data_dir).
    assert!(
        state.generation.antigravity.workspace_dir().join(".git").is_dir(),
        "ACP workspace_dir must contain .git boundary directory"
    );

    // Turn 3: change effort medium -> high on the same chat -> MUST keep same persistent sessionId,
    // AND omit already-delivered memory, live context block, and unchanged tail reminder!
    let (status, _) = api_call(
        &state,
        "PUT",
        &format!("/api/chats/{chat_id}"),
        json!({"effort": "high"}),
    )
    .await;
    assert_eq!(status, 200);
    std::fs::write(&log_file, "").unwrap();
    let (status, events3) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-helium-3", "content": "Agora pense com mais calma."}),
    )
    .await;
    assert_eq!(status, 200);
    let done3 = events3.iter().find(|e| e["done"] == true).expect("done3 event");
    assert_eq!(
        done3["message"]["content"],
        "*Lia sorri de leve.* Lia: Resposta via gemini-helium (high)!"
    );
    let turn3_entries: Vec<Value> = std::fs::read_to_string(&log_file)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    assert!(turn3_entries.iter().all(|e| e["method"] != "session/new"));
    let turn3_prompt = turn3_entries
        .iter()
        .find(|e| e["method"] == "session/prompt")
        .unwrap();
    assert_eq!(turn3_prompt["params"]["sessionId"], turn2_sid);
    let turn3_text = turn3_prompt["params"]["prompt"][0]["text"].as_str().unwrap();
    assert!(
        !turn3_text.contains("medalhão de prata antigo"),
        "Turn 3 delta must NOT resend already-delivered pinned memory: {turn3_text}"
    );
    assert!(
        !turn3_text.contains("[CONTEXTO ATUAL DA HISTÓRIA"),
        "Turn 3 delta must omit unchanged live context block: {turn3_text}"
    );
    assert!(
        !turn3_text.contains("[Lembrete:"),
        "Turn 3 delta must omit unchanged tail reminder: {turn3_text}"
    );
    assert!(turn3_entries.iter().any(|e| {
        e["method"] == "session/set_config_option"
            && e["params"]["configId"] == "thought_level"
            && e["params"]["value"] == "high"
    }));

    // RecordUsage must NOT distort token_calibration for stateful Antigravity ACP sessions.
    let cal = state
        .store
        .call(Request::Calibration(DEFAULT_ANTIGRAVITY_ROUTE.into()))
        .await
        .unwrap();
    assert!(
        cal["ratio"].is_null(),
        "Helium ACP turns must not calibrate stateless raw_estimate: {cal}"
    );

    // Style repair isolation: trigger a language-fail reply; repair must run in a disposable
    // session (session/new + session/close) without closing the main conversation session.
    std::fs::write(&log_file, "").unwrap();
    let (status, events_rep) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-helium-repair", "content": "TEST_ENGLISH_REPAIR"}),
    )
    .await;
    assert_eq!(status, 200);
    let done_rep = events_rep.iter().find(|e| e["done"] == true).expect("done_rep event");
    assert_eq!(done_rep["status"], "complete", "{done_rep}");
    assert_eq!(done_rep["usage"]["style"]["attempted"], true, "{done_rep}");
    assert_eq!(done_rep["usage"]["style"]["accepted"], true, "{done_rep}");
    assert_eq!(
        done_rep["message"]["content"],
        "*Lia sorri.* Lia: Você disse que ela estava lá com a carta na sala."
    );
    let repair_entries: Vec<Value> = std::fs::read_to_string(&log_file)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let created_repair_sid = repair_entries
        .iter()
        .find_map(|e| e["created_session"].as_str())
        .expect("repair must run in a fresh disposable session")
        .to_owned();
    assert_ne!(created_repair_sid, turn2_sid);
    assert!(
        repair_entries.iter().any(|e| {
            e["method"] == "session/close" && e["params"]["sessionId"] == created_repair_sid
        }),
        "disposable repair session must be closed: {repair_entries:?}"
    );
    assert!(
        repair_entries.iter().all(|e| {
            !(e["method"] == "session/close" && e["params"]["sessionId"] == turn2_sid)
        }),
        "main persistent session must NOT be closed by repair: {repair_entries:?}"
    );

    // Simulate server restart: shut down AppState, boot a fresh AppState with the same data_dir.
    // Because record_accepted_repair persisted the rewritten reply hash, Turn 4 MUST still resume turn2_sid!
    state.shutdown().await;
    std::fs::write(&log_file, "").unwrap();

    let state2 = AppState::new(isolated_config(&data_dir)).await.unwrap();
    state2.runner.stop();
    let (status, events4) = sse_call(
        &state2,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-helium-4", "content": "Voltamos depois de reiniciar!"}),
    )
    .await;
    assert_eq!(status, 200);
    let done4 = events4.iter().find(|e| e["done"] == true).expect("done4 event");
    assert_eq!(done4["status"], "complete", "{done4}");
    let turn4_entries: Vec<Value> = std::fs::read_to_string(&log_file)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    assert!(
        turn4_entries.iter().any(|e| {
            e["method"] == "session/resume" && e["params"]["sessionId"] == turn2_sid
        }),
        "After server restart, Turn 4 must call session/resume with persisted sessionId: {turn4_entries:?}"
    );
    assert!(
        turn4_entries.iter().all(|e| e["method"] != "session/new"),
        "After successful session/resume, must NOT call session/new: {turn4_entries:?}"
    );

    // Turn 5: regenerate MUST close stale persistent session and start a clean session/new.
    std::fs::write(&log_file, "").unwrap();
    let (status, events5) = sse_call(
        &state2,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "regenerate", "opId": "op-helium-5"}),
    )
    .await;
    assert_eq!(status, 200);
    let done5 = events5.iter().find(|e| e["done"] == true).expect("done5 event");
    assert_eq!(done5["status"], "complete", "{done5}");
    let turn5_entries: Vec<Value> = std::fs::read_to_string(&log_file)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    assert!(
        turn5_entries
            .iter()
            .any(|e| e["method"] == "session/close" && e["params"]["sessionId"] == turn2_sid),
        "Regenerate must close stale persistent session: {turn5_entries:?}"
    );
    assert!(
        turn5_entries.iter().any(|e| {
            e["method"] == "session/new"
                && e["params"]["_meta"]["antigravity"]["systemPrompt"]["append"]
                    .as_str()
                    .is_some_and(|s| s.contains("Não use ferramentas"))
        }),
        "Regenerate must start a fresh session/new with _meta.antigravity.systemPrompt.append: {turn5_entries:?}"
    );

    state2.shutdown().await;
}
