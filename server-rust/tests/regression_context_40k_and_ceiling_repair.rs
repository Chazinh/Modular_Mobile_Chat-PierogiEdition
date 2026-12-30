//! Regression tests for:
//! 1. Default context hard limit sweet spot at 32,000 tokens (soft 27,200, target 23,664).
//! 2. Ceiling-hit repair logic: hitting `bot_limit` (e.g. 2,700 in target mode for 2,000)
//!    analyzes the problematic draft and edits it to fit the user's stipulated margin
//!    (1,700–2,500), while concise completed Antigravity turns below the ceiling are not rewritten.
use axum::{body::Body, extract::ConnectInfo, http::Request as HttpRequest};
use http_body_util::BodyExt;
use modularchat_server::{
    antigravity::DEFAULT_ANTIGRAVITY_ROUTE,
    api::{self, AppState},
    config::Config,
    context, presets, rules,
    store::Request,
};
use serde_json::{Value, json};
use std::{net::SocketAddr, path::Path, time::Duration};
use tower::ServiceExt;

const MOCK_CEILING_ACP_PY: &str = r#"import sys, json, os

log_path = os.environ.get("MC_MOCK_ACP_LOG", "")
def log(entry):
    if log_path:
        with open(log_path, "a", encoding="utf-8") as f:
            f.write(json.dumps(entry, ensure_ascii=False) + "\n")

def send(obj):
    sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
    sys.stdout.flush()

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
                "agentInfo": {"name": "Antigravity ACP Mock", "version": "1.6.4-mock"},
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
        sid = f"sess-cap-{session_seq}"
        log({"created_session": sid, "meta": params.get("_meta")})
        send({"jsonrpc": "2.0", "id": req_id, "result": {"sessionId": sid, "configOptions": config_options}})
    elif method in ("session/resume", "session/load"):
        send({"jsonrpc": "2.0", "id": req_id, "result": {"sessionId": params.get("sessionId"), "configOptions": config_options}})
    elif method == "session/set_config_option":
        send({"jsonrpc": "2.0", "id": req_id, "result": {"configOptions": config_options}})
    elif method == "session/cancel":
        pass
    elif method == "session/prompt":
        sid = params.get("sessionId")
        prompt_text = ((params.get("prompt") or [{}])[0].get("text") or "")
        if "[EDIÇÃO POR ESTOURO DO TETO" in prompt_text:
            if "MARKER_REJECT_OVERFLOW" in prompt_text:
                # Editor fails to shrink into 1700..=2500 (returns 2620 chars)
                reply = "*Lia respira fundo no corredor.* " + ("Lia: Ainda está longo demais para a margem pedida pelo usuário aqui. " * 39)
            else:
                # Editor condenses cleanly into ~2050 chars (inside 1700..=2500 margin),
                # with ~45% dialogue (ratioOk=false vs 65% target) to prove ceiling edit accepts margin fit.
                narration = "*" + ("Lia observa o pátio escuro sob a chuva fina enquanto organiza as cartas sobre a mesa de carvalho. " * 12) + "*"
                speech = "\n\nLia: " + ("Agora a cena fecha exatamente dentro da margem estipulada sem perder os fatos principais. " * 10)
                reply = narration + speech
            send({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}},
                },
            })
            send({"jsonrpc": "2.0", "id": req_id, "result": {"stopReason": "end_turn"}})
        elif "TRIGGER_SHORT_NATURAL" in prompt_text:
            reply = "*Lia sorri de leve e fecha o caderno.* " + ("Lia: Entendi perfeitamente o plano, podemos seguir ainda hoje sem atraso. " * 19)
            send({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}},
                },
            })
            send({"jsonrpc": "2.0", "id": req_id, "result": {"stopReason": "end_turn"}})
        elif "TRIGGER_CEILING_REJECT" in prompt_text:
            # Exceeds 2700 ceiling (>2800 chars) so server_capped=true with a clean sentence boundary + unfinished tail
            reply = (
                "*Lia avança pela biblioteca antiga.* MARKER_REJECT_OVERFLOW "
                + ("Ela examina cada prateleira com cuidado procurando o selo perdido no corredor. " * 34)
                + "E então ela percebe que o último trecho foi cortado no meio sem terminar"
            )
            send({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}},
                },
            })
            send({"jsonrpc": "2.0", "id": req_id, "result": {"stopReason": "cancelled"}})
        else:
            # Exceeds 2700 ceiling (2780 chars) with unfinished marker at char 2656..2679 (inside 2700 cap, after last '.')
            reply = (
                "*Lia caminha pelo salão principal sob as velas acesas.* "
                + ("Lia: Precisamos revisar todos os detalhes do plano antes de atravessar o portão norte hoje à noite. " * 26)
                + "FINAL_UNFINISHED_MARKER sem pontuação final porque estourou o teto bem no meio desta frase longa que continua além do limite"
            )
            send({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}},
                },
            })
            send({"jsonrpc": "2.0", "id": req_id, "result": {"stopReason": "cancelled"}})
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
fn default_context_limit_is_32k_with_derived_soft_and_target() {
    assert_eq!(context::default_context_hard_limit(), 32_000);
    let conv = json!({
        "persona": "Alex",
        "presetId": "gemini-helium",
        "routeId": DEFAULT_ANTIGRAVITY_ROUTE,
        "prompt": "Lia mora na torre.",
        "settings": {}
    });
    let (hard, soft) = context::effective_context_limits(&conv, Some(1_000_000), 4096, false);
    assert_eq!(hard, 32_000);
    assert_eq!(soft, 27_200);

    let plan = presets::request(&conv, vec![], &json!({}));
    let data = json!({
        "conv": conv,
        "pairs": [],
        "totalPairs": 0,
        "beforeSeq": 1,
        "cast": [],
        "scene": null,
        "pinned": [],
        "relationships": [],
        "threads": [],
        "notes": [],
        "episodes": [],
        "timeline": {"current": null},
        "sync": {"lag": 0, "synced": true},
        "unprocessed": [],
        "globalSettings": {},
        "current": {"interactionId": null, "seq": 1, "userText": "Oi.", "priorParts": []}
    });
    let built = context::assemble(&data, &json!({}), "send", &plan, None).unwrap();
    assert_eq!(built.report["limits"]["hard"], 32_000);
    assert_eq!(built.report["limits"]["soft"], 27_200);
    assert_eq!(built.report["limits"]["target"], 23_664);
}

#[test]
fn ceiling_hit_repair_e2e_in_isolated_process() {
    let dir = tempfile::tempdir().unwrap();
    let mock_script = dir.path().join("mock_ceiling_agy.py");
    let log_file = dir.path().join("acp_ceiling.log");
    std::fs::write(&mock_script, MOCK_CEILING_ACP_PY).unwrap();

    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", "ceiling_hit_repair_e2e_fixture", "--ignored"])
        .env("MC_ANTIGRAVITY_BIN", &mock_script)
        .env("MC_ANTIGRAVITY_ASSUME_AUTH", "1")
        .env("MC_MOCK_ACP_LOG", &log_file)
        .env("MC_TEST_DATA_DIR", dir.path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        child.creation_flags(0x0800_0000);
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
async fn ceiling_hit_repair_e2e_fixture() {
    let data_dir = std::path::PathBuf::from(std::env::var_os("MC_TEST_DATA_DIR").unwrap());
    let log_file = std::path::PathBuf::from(std::env::var_os("MC_MOCK_ACP_LOG").unwrap());
    let state = AppState::new(isolated_config(&data_dir)).await.unwrap();
    state.runner.stop();
    state
        .store
        .call(Request::SetGlobalSettings(json!({
            "botChars": 2000,
            "lengthMode": "target",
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
            "name": "Chat Teto",
            "persona": "Alex",
            "presetId": "gemini-helium",
            "routeId": DEFAULT_ANTIGRAVITY_ROUTE,
            "effort": "low",
            "prompt": "CARD_SECRETO_DO_PERSONAGEM_NAO_REENVIAR_NO_EDITOR"
        }),
    )
    .await;
    assert_eq!(status, 201, "{chat}");
    let chat_id = chat["id"].as_str().unwrap().to_owned();

    // 1. Hitting the 2700 ceiling triggers focused ceiling edit on the raw 2700-char draft
    //    and accepts the edited text that fits within 1700..=2500.
    std::fs::write(&log_file, "").unwrap();
    let (status, events) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-cap-1", "content": "Me conte o plano completo."}),
    )
    .await;
    assert_eq!(status, 200);
    let done = events.iter().find(|e| e["done"] == true).expect("done event");
    assert_eq!(done["status"], "complete", "{done}");
    assert_eq!(done["usage"]["style"]["attempted"], true, "{done}");
    assert_eq!(done["usage"]["style"]["accepted"], true, "{done}");
    assert_eq!(done["usage"]["style"]["reason"], "ceiling_cap", "{done}");
    assert_eq!(done["usage"]["style"]["rawCharacters"], 2700, "{done}");
    let edited_text = done["message"]["content"].as_str().unwrap();
    let edited_len = rules::utf16_len(edited_text);
    assert!(
        (1700..=2500).contains(&edited_len),
        "Edited text must fit inside 1700..=2500 margin, got {edited_len}"
    );
    assert!(edited_text.contains("fecha exatamente dentro da margem estipulada"));

    let entries: Vec<Value> = std::fs::read_to_string(&log_file)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let repair_prompt = entries
        .iter()
        .filter(|e| e["method"] == "session/prompt")
        .nth(1)
        .expect("ceiling edit session/prompt");
    let repair_text = repair_prompt["params"]["prompt"][0]["text"].as_str().unwrap();
    assert!(repair_text.contains("[TEXTO COM PROBLEMA — bateu o teto de tamanho]"));
    assert!(repair_text.contains("[EDIÇÃO POR ESTOURO DO TETO"));
    assert!(repair_text.contains("2700"));
    assert!(repair_text.contains("1700 a 2500"));
    assert!(
        repair_text.contains("FINAL_UNFINISHED_MARKER"),
        "Ceiling editor must receive the raw capped draft before trim_to_sentence"
    );
    // Verify the disposable editorial session did NOT replay the character card.
    let repair_session_new = entries
        .iter()
        .filter(|e| e["method"] == "session/new")
        .nth(1)
        .expect("repair session/new");
    let repair_sys = repair_session_new["params"]["_meta"]["antigravity"]["systemPrompt"]["append"]
        .as_str()
        .unwrap_or_default();
    assert!(
        !repair_sys.contains("CARD_SECRETO_DO_PERSONAGEM_NAO_REENVIAR_NO_EDITOR"),
        "Ceiling edit must focus on editing the problematic draft without replaying full card: {repair_sys}"
    );

    // 2. Concise natural reply (< 1700 chars, did NOT hit 2700) on Helium must NOT trigger repair.
    std::fs::write(&log_file, "").unwrap();
    let (status, events2) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-short-2", "content": "TRIGGER_SHORT_NATURAL"}),
    )
    .await;
    assert_eq!(status, 200);
    let done2 = events2.iter().find(|e| e["done"] == true).expect("done2 event");
    assert_eq!(done2["status"], "complete", "{done2}");
    assert_eq!(done2["usage"]["style"]["attempted"], false, "{done2}");

    // 3. When the ceiling edit still fails to fit inside 1700..=2500, reject it and keep the
    //    sentence-trimmed fallback with status=length.
    std::fs::write(&log_file, "").unwrap();
    let (status, events3) = sse_call(
        &state,
        "POST",
        &format!("/api/chats/{chat_id}/message"),
        json!({"mode": "send", "opId": "op-cap-reject-3", "content": "TRIGGER_CEILING_REJECT"}),
    )
    .await;
    assert_eq!(status, 200);
    let done3 = events3.iter().find(|e| e["done"] == true).expect("done3 event");
    assert_eq!(done3["status"], "length", "{done3}");
    assert_eq!(done3["usage"]["style"]["attempted"], true, "{done3}");
    assert_eq!(done3["usage"]["style"]["accepted"], false, "{done3}");
    let fallback_text = done3["message"]["content"].as_str().unwrap();
    assert!(
        fallback_text.ends_with('.'),
        "Rejected ceiling edit must keep sentence-trimmed fallback: {fallback_text}"
    );

    state.shutdown().await;
}
