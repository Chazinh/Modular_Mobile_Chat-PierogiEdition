//! Anti-regression tests for long-term keyword / nickname recall (80+ messages later),
//! zero-knowledge witness healing, 32k budget preservation, cast alias resolution, and
//! cold-start embedding timeout resilience.
use axum::{Json, Router, routing::post};
use modularchat_server::{
    config::Config,
    context, generation, jobs,
    local::LocalModels,
    presets,
    providers::Providers,
    store::{FinishRequest, Request, Store, TurnMode, TurnRequest},
};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{Notify, broadcast};

async fn create_conv(store: &Store, extra: Value) -> String {
    let mut body = json!({
        "name": "Memória Longo Prazo",
        "persona": "Alex",
        "routeId": "antigravity:gemini-helium",
        "presetId": "gemini-helium",
        "effort": "low",
        "prompt": "Kael é um patrulheiro reservado da muralha norte. Laura é uma arquivista da cidade."
    });
    if let Some(obj) = extra.as_object() {
        for (k, v) in obj {
            body[k] = v.clone();
        }
    }
    store
        .call(Request::CreateConversation(body))
        .await
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn say(store: &Store, cid: &str, user: &str, reply: &str) -> Value {
    let begin = store
        .call(Request::BeginTurn(
            serde_json::from_value::<TurnRequest>(json!({
                "convId": cid,
                "mode": "send",
                "content": user,
                "routeId": "antigravity:gemini-helium",
                "presetId": "gemini-helium",
                "effort": "low"
            }))
            .unwrap(),
        ))
        .await
        .unwrap();
    store
        .call(Request::FinishGeneration(
            serde_json::from_value::<FinishRequest>(json!({
                "generationId": begin["generationId"],
                "status": "complete",
                "text": reply,
                "usage": {}
            }))
            .unwrap(),
        ))
        .await
        .unwrap();
    begin
}

async fn apply(store: &Store, cid: &str, turn: &Value, extraction: Value, source: &str) {
    store
        .call(Request::ApplyExtraction(json!({
            "convId": cid,
            "interactionId": turn["interactionId"],
            "versionId": turn["versionId"],
            "versionIds": [turn["versionId"]],
            "sourceText": source,
            "extraction": extraction
        })))
        .await
        .unwrap();
}

fn ext(summary: &str, scene: Value, facts: Value, cast: Value) -> Value {
    json!({
        "summary": summary,
        "cast": cast,
        "scene": scene,
        "facts": facts,
        "relationships": [],
        "openThreads": [],
        "resolvedThreads": []
    })
}

fn scene_of(location: &str, present: Value) -> Value {
    json!({
        "location": location,
        "time": "noite",
        "mood": "calmo",
        "present": present,
        "objects": [],
        "positions": {},
        "holding": {},
        "locations": {}
    })
}

fn helium_plan() -> presets::Plan {
    presets::request(
        &json!({
            "presetId": "gemini-helium",
            "routeId": "antigravity:gemini-helium",
            "effort": "low"
        }),
        vec![],
        &json!({}),
    )
}

#[tokio::test]
async fn nickname_and_origin_context_recalled_80_messages_later_in_crowded_corpus() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let cid = create_conv(&store, json!({})).await;

    let mut early_ids = Vec::new();
    let mut arasy_turn = Value::Null;
    let mut legacy_zero_kn_turn = Value::Null;

    // 45 turns (90 messages) with noisy RP facts sharing everyday words ("olho", "sorrindo", "varanda", "noite", "lembra")
    for i in 1..=45 {
        let user_msg = if i == 3 {
            "A partir de hoje vou te chamar de Arasy, porque lembra o falcão caçador da minha aldeia."
                .to_owned()
        } else if i == 5 {
            "Guardei a lanterna de cobre atrás da fonte antiga do pátio.".to_owned()
        } else if i >= 31 {
            // Sized so total tokens sit inside the 23,664..27,200 deadband (between target and soft under 32k hardLimit).
            format!(
                "Turno {i}: Olho para a varanda na noite calma sorrindo e conversamos sobre a patrulha e as rotas da muralha. {}",
                "O vento sopra pelas torres de pedra enquanto observamos o pátio tranquilo. ".repeat(14)
            )
        } else {
            format!("Turno {i}: Olho para a varanda na noite calma sorrindo e lembro do que combinamos.")
        };
        let asst_msg = if i == 3 {
            "*Kael ergue uma sobrancelha e sorri de canto.* Kael: Arasy? Um falcão caçador? Pode me chamar assim então."
                .to_owned()
        } else if i >= 31 {
            format!(
                "*Kael observa a varanda à noite e sorri.* Kael: Combinamos vigiar o portão oeste no turno {i}. {}",
                "Laura anota os relatórios da cidade enquanto o céu permanece claro sobre a muralha. ".repeat(14)
            )
        } else {
            format!("*Kael sorri na varanda à noite.* Kael: Lembro bem do turno {i} que combinamos aqui.")
        };

        let t = say(&store, &cid, &user_msg, &asst_msg).await;
        if i <= 15 {
            early_ids.push(t["interactionId"].clone());
        }

        if i == 3 {
            arasy_turn = t.clone();
            // Simulate realistic 4B extraction: CHARACTER_FACT (public default), via="heard" with paraphrased evidence,
            // plus cast alias captured via sanitize_extraction.
            let raw_ext = json!({
                "summary": "Alex apelidou Kael de Arasy por causa do falcão caçador de sua aldeia.",
                "cast": [{"name": "Kael", "aliases": ["Arasy"], "description": "Patrulheiro da muralha"}],
                "scene": scene_of("muralha", json!(["Alex", "Kael"])),
                "facts": [{
                    "kind": "CHARACTER_FACT",
                    "subject": "Kael",
                    "content": "Alex deu a Kael o apelido Arasy em homenagem ao falcão caçador de sua aldeia.",
                    "importance": 0.85,
                    "confidence": 0.9,
                    "visibility": "public",
                    "replaces": "",
                    "existing_id": "",
                    "knowledge": [{
                        "who": "Kael",
                        "state": "knows",
                        "via": "heard",
                        "evidence": "paráfrase que não bate literalmente com a fonte",
                        "belief": ""
                    }]
                }],
                "relationships": [],
                "open_threads": [],
                "resolved_threads": []
            });
            let mut sanitized = jobs::sanitize_extraction(&raw_ext).unwrap();
            sanitized["facts"][0]["witnesses"] = json!(["Alex", "Kael"]);
            apply(&store, &cid, &t, sanitized, &format!("{user_msg}\n{asst_msg}")).await;
        } else if i == 5 {
            legacy_zero_kn_turn = t.clone();
            // Pre-existing style public memory with empty knowledge_events (simulating vault rows saved before this fix).
            apply(
                &store,
                &cid,
                &t,
                ext(
                    "Alex e Kael esconderam a lanterna.",
                    scene_of("pátio", json!(["Alex", "Kael"])),
                    json!([{
                        "kind": "LOCATION",
                        "subject": "Lanterna",
                        "content": "A lanterna de cobre foi escondida atrás da fonte antiga do pátio.",
                        "importance": 0.7,
                        "confidence": 0.9,
                        "visibility": "public",
                        "knowledge": []
                    }]),
                    json!([]),
                ),
                &user_msg,
            )
            .await;
        } else {
            // Multiple noisy distractor facts sharing common words with the final query
            let present = if i >= 40 {
                json!(["Alex", "Kael", "Laura"])
            } else {
                json!(["Alex", "Kael"])
            };
            apply(
                &store,
                &cid,
                &t,
                ext(
                    &format!("Conversa calma na varanda à noite no turno {i}."),
                    scene_of("varanda", present),
                    json!([
                        {
                            "kind": "EVENT",
                            "subject": "Kael",
                            "content": format!("No turno {i}, Alex e Kael olharam sorrindo para a varanda na noite calma e lembraram do que combinaram."),
                            "importance": 0.9,
                            "confidence": 0.9,
                            "visibility": "public",
                            "knowledge": []
                        },
                        {
                            "kind": "EVENT",
                            "subject": "Muralha",
                            "content": format!("Na noite do turno {i}, a patrulha sorriu ao olhar a muralha calma e lembrar das rondas combinadas."),
                            "importance": 0.85,
                            "confidence": 0.9,
                            "visibility": "public",
                            "knowledge": []
                        }
                    ]),
                    json!([]),
                ),
                &format!("{user_msg}\n{asst_msg}"),
            )
            .await;
        }
    }

    // Consolidate turns 1..15 into a medium-term episode that omits "Arasy" (just like real 3-sentence compression).
    store
        .call(Request::CreateEpisode(json!({
            "convId": cid,
            "interactionIds": early_ids,
            "fromSeq": 1,
            "toSeq": 15,
            "summary": "Alex e Kael patrulharam a muralha norte durante a noite e reforçaram sua amizade."
        })))
        .await
        .unwrap();

    // Verify cast alias was persisted on Kael.
    let cast = store.call(Request::Cast(cid.clone())).await.unwrap();
    let kael = cast
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Kael")
        .expect("Kael in cast");
    assert!(
        kael["aliases"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a == "Arasy"),
        "Kael must carry Arasy alias: {kael}"
    );

    // Query 80+ messages later using stopwords + noisy words + the nickname "Arasy"
    let query = "*Olho para a muralha sob a lua sorrindo.* Ei, Arasy, você ainda lembra do que combinamos na varanda?";
    let data = store
        .call(Request::Context(json!({
            "convId": cid,
            "pendingUserText": query,
            "maxPairs": 15
        })))
        .await
        .unwrap();
    let plan = helium_plan();
    let window_start = context::retrieval_window_start_for_plan(&data, &plan);
    let retrieval = store
        .call(Request::Retrieve(json!({
            "convId": cid,
            "queryText": query,
            "queryVec": null,
            "beforeSeq": data["beforeSeq"],
            "windowStartSeq": window_start,
            "limit": 24
        })))
        .await
        .unwrap();

    let ctx = context::assemble(&data, &retrieval, "send", &plan, None).unwrap();
    let last_msg = ctx.messages.last().unwrap()["content"].as_str().unwrap();

    assert!(
        last_msg.contains("apelido Arasy") && last_msg.contains("falcão caçador"),
        "Long-term nickname memory must reach [MEMÓRIAS RELEVANTES] 80+ messages later:\n{last_msg}"
    );

    // Locate which [M#] tag holds the Arasy memory
    let arasy_tag = last_msg
        .lines()
        .find(|l| l.contains("apelido Arasy"))
        .and_then(|l| l.split_whitespace().next())
        .expect("Arasy memory line with [M#] tag");

    // Kael was physically present at Turn 3 -> MUST know his own nickname!
    let kael_line = last_msg
        .lines()
        .find(|l| l.starts_with("Kael:"))
        .expect("Kael knowledge line");
    let kael_knows_part = kael_line.split("NÃO sabe").next().unwrap_or(kael_line);
    assert!(
        kael_knows_part.contains(arasy_tag),
        "Kael was present at Turn 3 and must KNOW {arasy_tag}: {kael_line}"
    );

    // Laura was ABSENT at Turn 3 -> MUST stay unaware (zero metagaming)!
    let laura_line = last_msg
        .lines()
        .find(|l| l.starts_with("Laura:"))
        .expect("Laura knowledge line");
    let laura_knows_part = laura_line.split("NÃO sabe").next().unwrap_or(laura_line);
    assert!(
        !laura_knows_part.contains(arasy_tag),
        "Laura was absent at Turn 3 and must NOT know {arasy_tag}: {laura_line}"
    );

    // Verify healing of Turn 5 zero-knowledge memory as well: Kael knows it, Laura does not.
    let _ = (arasy_turn, legacy_zero_kn_turn);
    let lantern_ret = store
        .call(Request::Retrieve(json!({
            "convId": cid,
            "queryText": "Onde deixamos a lanterna de cobre atrás da fonte?",
            "queryVec": null,
            "beforeSeq": data["beforeSeq"],
            "windowStartSeq": window_start,
            "limit": 24
        })))
        .await
        .unwrap();
    let lantern_mem = lantern_ret["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["content"].as_str().unwrap_or_default().contains("lanterna de cobre"))
        .expect("lanterna memory retrieved");
    let lantern_kn = lantern_mem["knowledge"].as_array().unwrap();
    assert!(
        lantern_kn.iter().any(|k| k["key"] == "kael" && k["state"] == "knows"),
        "Kael (present in scene_states at turn 5) must be healed to knows: {lantern_kn:?}"
    );
    assert!(
        !lantern_kn.iter().any(|k| k["key"] == "laura"),
        "Laura (absent at turn 5) must NOT be granted knowledge: {lantern_kn:?}"
    );

    store.call(Request::Close).await.unwrap();
}

#[tokio::test]
async fn unextracted_nickname_recovers_paired_original_turn_80_messages_later_under_32k_budget() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let cid = create_conv(
        &store,
        json!({"settings": {"context": {"hardLimit": 32000}}}),
    )
    .await;

    let mut early_ids = Vec::new();
    for i in 1..=45 {
        let (u, a) = if i == 4 {
            // Notice: ONLY user says "Zephira"; Kael's reply accepts the nickname WITHOUT repeating "Zephira"!
            (
                "Vou te chamar de Zephira a partir de agora, por causa da tempestade prateada do norte.".to_owned(),
                "*Kael segura o punho da adaga com um sorriso raro.* Kael: Nunca recebi um apelido ligado à tempestade do norte. Vou honrá-lo.".to_owned(),
            )
        } else if i >= 31 {
            // Heavy recent turns so total tokens exceed target (23,664) while staying <= soft (27,200).
            (
                format!(
                    "Turno {i}: Olho o horizonte da muralha. {}",
                    "Conversamos sobre mantimentos, vigias, caminhos e preparativos para o inverno na fortaleza. ".repeat(22)
                ),
                format!(
                    "Kael: Tudo sob controle no turno {i}. {}",
                    "Verifiquei as sentinelas e os portões ao longo da noite sem encontrar ameaças próximas. ".repeat(22)
                ),
            )
        } else {
            (
                format!("Turno {i}: Olho o horizonte da muralha e conversamos sobre a vigia."),
                format!("Kael: Tudo tranquilo na muralha durante o turno {i}."),
            )
        };
        let t = say(&store, &cid, &u, &a).await;
        if i <= 15 {
            early_ids.push(t["interactionId"].clone());
        }
        // Intentionally DO NOT extract any fact mentioning "Zephira" (simulating 4B extractor missing it).
        apply(
            &store,
            &cid,
            &t,
            ext(
                &format!("Ronda comum da muralha no turno {i}."),
                scene_of("muralha", json!(["Alex", "Kael"])),
                json!([]),
                json!([]),
            ),
            &format!("{u}\n{a}"),
        )
        .await;
    }

    // Episode covers turns 1..15 and completely omits "Zephira"
    store
        .call(Request::CreateEpisode(json!({
            "convId": cid,
            "interactionIds": early_ids,
            "fromSeq": 1,
            "toSeq": 15,
            "summary": "Alex e Kael fizeram rondas de rotina pela muralha norte."
        })))
        .await
        .unwrap();

    let query = "Ei, Zephira, você está preparado para a ronda de hoje?";
    let data = store
        .call(Request::Context(json!({
            "convId": cid,
            "pendingUserText": query,
            "maxPairs": 15
        })))
        .await
        .unwrap();
    let plan = helium_plan();
    let window_start = context::retrieval_window_start_for_plan(&data, &plan);
    let retrieval = store
        .call(Request::Retrieve(json!({
            "convId": cid,
            "queryText": query,
            "queryVec": null,
            "beforeSeq": data["beforeSeq"],
            "windowStartSeq": window_start,
            "limit": 24
        })))
        .await
        .unwrap();

    let ctx = context::assemble(&data, &retrieval, "send", &plan, None).unwrap();
    let total_tokens = ctx.report["tokens"]["total"].as_u64().unwrap();
    let target_tokens = ctx.report["limits"]["target"].as_u64().unwrap();
    let soft_tokens = ctx.report["limits"]["soft"].as_u64().unwrap();
    assert!(
        total_tokens > target_tokens && total_tokens <= soft_tokens,
        "Test fixture must exercise the target < total <= soft deadband: total={total_tokens}, target={target_tokens}, soft={soft_tokens}"
    );
    assert!(
        ctx.report["rawIncluded"].as_u64().unwrap() >= 2,
        "Raw excerpts must NOT be wiped in target..soft deadband and must carry paired turn: {}",
        ctx.report
    );

    let last_msg = ctx.messages.last().unwrap()["content"].as_str().unwrap();
    assert!(
        last_msg.contains("[TRECHOS ORIGINAIS ANTIGOS CITADOS]"),
        "Prompt must include original excerpts section:\n{last_msg}"
    );
    assert!(
        last_msg.contains("Vou te chamar de Zephira"),
        "Prompt must recover user's original Zephira coining message:\n{last_msg}"
    );
    assert!(
        last_msg.contains("Kael: Nunca recebi um apelido ligado à tempestade do norte"),
        "Prompt must also attach Kael's paired assistant reply from Turn 4 so the model knows WHO Zephira is:\n{last_msg}"
    );

    store.call(Request::Close).await.unwrap();
}

#[tokio::test]
async fn slow_embedding_timeout_still_runs_lexical_long_term_retrieval() {
    let dir = tempfile::tempdir().unwrap();
    let captured_messages: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = captured_messages.clone();

    // Slow mock embedding server: hangs for 9 seconds (exceeding the 6s embed timeout).
    let embed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let embed_url = format!("http://{}", embed_listener.local_addr().unwrap());
    let embed_app = Router::new().route(
        "/v1/embeddings",
        post(|| async move {
            tokio::time::sleep(Duration::from_secs(9)).await;
            Json(json!({"data": [{"embedding": [1.0, 0.0, 0.0]}]}))
        }),
    );
    let embed_server = tokio::spawn(async move {
        axum::serve(embed_listener, embed_app).await.unwrap();
    });

    // Mock upstream chat server capturing the exact assembled messages sent by Generation Manager.
    let chat_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let chat_url = format!("http://{}/v1", chat_listener.local_addr().unwrap());
    let chat_app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let cap = cap_clone.clone();
            async move {
                let mut guard = cap.lock().unwrap();
                if guard.is_empty() {
                    *guard = body["messages"].as_array().cloned().unwrap_or_default();
                }
                drop(guard);
                let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"*Kael olha para Alex com um sorriso breve.* Kael: Lembro perfeitamente de Arasy!\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
                (
                    [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                    sse,
                )
            }
        }),
    );
    let chat_server = tokio::spawn(async move {
        axum::serve(chat_listener, chat_app).await.unwrap();
    });

    let providers = Providers::from_json(&json!({
        "default": "test-upstream",
        "providers": [{
            "id": "test-upstream",
            "baseUrl": chat_url,
            "apiKey": "sk-test",
            "maxConcurrent": 1,
            "models": ["custom/test-model"]
        }]
    }))
    .unwrap();
    let config = Config {
        data_dir: dir.path().to_path_buf(),
        dist: dir.path().join("dist"),
        address: "127.0.0.1:0".parse().unwrap(),
        require_pairing: false,
        providers: Some(Arc::new(providers)),
        max_generations: 2,
        production: false,
        native_lib_dir: None,
        review: false,
    };
    let store = Store::open_for_config(&config).unwrap();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    // Point LocalModels to the hanging mock embed server.
    unsafe {
        std::env::set_var("MC_TEST_LOCAL_URL", &embed_url);
    }
    let local = LocalModels::new(&config, client.clone()).unwrap();
    unsafe {
        std::env::remove_var("MC_TEST_LOCAL_URL");
    }
    let (events, _) = broadcast::channel(16);
    let mgr = generation::Manager::new(
        store.clone(),
        local,
        client,
        config,
        events,
        Arc::new(Notify::new()),
    );

    let cid = create_conv(
        &store,
        json!({"routeId": "custom/test-model", "presetId": "generic"}),
    )
    .await;
    // Populate 20 turns so Turn 1 leaves the 15-pair recent window.
    for i in 1..=20 {
        let u = if i == 1 {
            "Seu apelido será Arasy, o falcão da aurora."
        } else {
            "Conversa rotineira sobre a estrada."
        };
        let a = if i == 1 {
            "Kael: Arasy? Gostei."
        } else {
            "Kael: Seguimos em frente."
        };
        let t = say(&store, &cid, u, a).await;
        if i == 1 {
            apply(
                &store,
                &cid,
                &t,
                ext(
                    "Alex apelidou Kael de Arasy.",
                    scene_of("estrada", json!(["Alex", "Kael"])),
                    json!([{
                        "kind": "CHARACTER_FACT",
                        "subject": "Kael",
                        "content": "Alex deu a Kael o apelido Arasy, o falcão da aurora.",
                        "importance": 0.9,
                        "confidence": 0.9,
                        "visibility": "public",
                        "knowledge": []
                    }]),
                    json!([]),
                ),
                u,
            )
            .await;
        }
    }

    let (generation, _) = mgr
        .start(TurnRequest {
            conv_id: cid.clone(),
            mode: TurnMode::Send,
            content: "Ei Arasy, ainda lembra do apelido?".into(),
            op_id: Some("op-slow-embed".into()),
            target_id: None,
            route_id: None,
            preset_id: None,
            effort: None,
            request: Value::Null,
        })
        .await
        .unwrap();

    // Wait for generation completion (embed times out at 6s, then lexical Retrieve still completes!).
    tokio::time::timeout(Duration::from_secs(15), generation.ended.notified())
        .await
        .expect("generation finished");

    let sent = captured_messages.lock().unwrap().clone();
    let last_sent = sent.last().unwrap()["content"].as_str().unwrap();
    assert!(
        last_sent.contains("apelido Arasy, o falcão da aurora"),
        "Lexical long-term retrieval MUST still run when embedding times out:\n{last_sent}"
    );
    let report = generation.output.lock().await.context.clone();
    assert_eq!(
        report["retrievalMethod"], "lexical",
        "Expected lexical fallback method instead of none: {report}"
    );

    embed_server.abort();
    chat_server.abort();
    store.call(Request::Close).await.unwrap();
}
