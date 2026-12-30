//! Fast unit/regression tests for middle-timeline preservation, recalled middle arcs,
//! fuzzy fact superseding, active open threads, and scene-entity retrieval.
use modularchat_server::{
    context, presets,
    store::{FinishRequest, Request, Store, TurnRequest},
};
use serde_json::{Value, json};

fn plan() -> presets::Plan {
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

#[test]
fn stratified_timeline_never_drops_entire_middle_and_surfaces_recalled_arcs() {
    // 16 episodes + 10 trailing single-turn notes (26 items total), forced into reduced mode (cap 14)
    let episodes: Vec<Value> = (0..16)
        .map(|i| {
            let from = i * 5 + 1;
            let to = from + 4;
            json!({
                "id": format!("ep-{i}"),
                "fromSeq": from,
                "toSeq": to,
                "summary": format!("EPISODIO_MARCO_{i}: acontecimento relevante dos turnos {from} a {to}."),
                "interactionIds": (from..=to).map(|s| format!("i{s}")).collect::<Vec<_>>()
            })
        })
        .collect();
    let notes: Vec<Value> = (81..=90)
        .map(|s| {
            json!({
                "interactionId": format!("i{s}"),
                "seq": s,
                "summary": format!("NOTA_SOLTA_{s}: conversa recente.")
            })
        })
        .collect();
    let pairs: Vec<Value> = (91..=98)
        .map(|s| {
            json!({
                "id": format!("i{s}"),
                "seq": s,
                "user": format!("Turno {s}"),
                "assistant": "Lia: ".to_owned() + &"Resposta longa para pressionar orçamento. ".repeat(35),
                "complete": true
            })
        })
        .collect();

    let data = json!({
        "conv": {
            "persona": "Alex",
            "prompt": "Lia e Kael investigam a cidade.",
            "settings": {
                "context": {
                    "minPairs": 8,
                    "preferredPairs": 8,
                    "maxPairs": 15,
                    "targetTokens": 1200,
                    "softLimit": 2000,
                    "hardLimit": 3000
                }
            }
        },
        "pairs": pairs,
        "totalPairs": 98,
        "beforeSeq": 99,
        "cast": [],
        "scene": {"location": "Torre", "present": ["Alex", "Lia"]},
        "pinned": [],
        "relationships": [],
        "threads": [],
        "notes": notes,
        "episodes": episodes,
        "timeline": {"current": null},
        "sync": {"lag": 0, "synced": true},
        "unprocessed": [],
        "current": {"interactionId": null, "seq": 99, "userText": "E aquele pacto do meio?", "priorParts": []}
    });

    let retrieval = json!({
        "candidates": [
            {
                "type": "episode",
                "id": "ep-7",
                "fromSeq": 36,
                "toSeq": 40,
                "text": "EPISODIO_MARCO_7: pacto secreto firmado no cais antigo.",
                "score": 0.82
            }
        ]
    });

    let ctx = context::assemble(&data, &retrieval, "send", &plan(), None).unwrap();
    let last = ctx.messages.last().unwrap()["content"].as_str().unwrap();

    // Opening anchor preserved
    assert!(last.contains("EPISODIO_MARCO_0"), "Opening episode must be kept:\n{last}");
    // Middle episodes NOT wiped out by trailing notes
    let middle_present = (4..=11)
        .filter(|i| last.contains(&format!("EPISODIO_MARCO_{i}")))
        .count();
    assert!(
        middle_present >= 3,
        "Stratified timeline must keep middle episodes instead of creating a middle vacuum (found {middle_present}):\n{last}"
    );
    // Query-recalled middle episode surfaces explicitly
    assert!(
        last.contains("[ARCOS ANTERIORES RELEVANTES]")
            && last.contains("pacto secreto firmado no cais antigo"),
        "Recalled middle episode must surface in [ARCOS ANTERIORES RELEVANTES]:\n{last}"
    );
    assert_eq!(ctx.report["episodesRecalled"], 1);
}

#[tokio::test]
async fn fuzzy_replaces_supersedes_stale_fact_and_threads_keep_newest_hooks() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let cid = store
        .call(Request::CreateConversation(json!({
            "name": "Supersede Test",
            "persona": "Alex",
            "routeId": "antigravity:gemini-helium",
            "presetId": "gemini-helium",
            "prompt": "Lia é a guardiã do farol."
        })))
        .await
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    async fn add_turn(store: &Store, cid: &str, u: &str, a: &str) -> Value {
        let begin = store
            .call(Request::BeginTurn(
                serde_json::from_value::<TurnRequest>(json!({
                    "convId": cid,
                    "mode": "send",
                    "content": u,
                    "routeId": "antigravity:gemini-helium",
                    "presetId": "gemini-helium"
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
                    "text": a,
                    "usage": {}
                }))
                .unwrap(),
            ))
            .await
            .unwrap();
        begin
    }

    let t1 = add_turn(&store, &cid, "Oi Lia.", "Lia: Não confio em você ainda.").await;
    store
        .call(Request::ApplyExtraction(json!({
            "convId": cid,
            "interactionId": t1["interactionId"],
            "versionId": t1["versionId"],
            "versionIds": [t1["versionId"]],
            "sourceText": "Lia desconfia profundamente de Alex e mantém distância no farol.",
            "extraction": {
                "summary": "Lia mantém distância de Alex.",
                "cast": [],
                "scene": {"location": "farol", "time": "noite", "mood": "tenso", "present": ["Alex", "Lia"], "objects": [], "positions": {}, "holding": {}, "locations": {}},
                "facts": [{
                    "kind": "CHARACTER_FACT",
                    "subject": "Lia",
                    "content": "Lia desconfia profundamente de Alex e mantém distância dele no farol.",
                    "importance": 0.85,
                    "confidence": 0.9,
                    "visibility": "public",
                    "replaces": "",
                    "existingId": "",
                    "knowledge": []
                }],
                "relationships": [],
                "openThreads": ["THREAD_INICIAL_01: descobrir quem apagou o farol"],
                "resolvedThreads": []
            }
        })))
        .await
        .unwrap();

    // Add 14 more genuinely distinct open threads across turns so >12 threads exist
    let distinct_threads = [
        "investigar o barco abandonado no cais oeste",
        "decifrar a carta lacrada encontrada no porão",
        "confrontar o mercador sobre o contrabando de sal",
        "consertar a engrenagem quebrada da ponte levadiça",
        "localizar o mapa estelar roubado da biblioteca",
        "avisar o guarda do portão norte sobre os espiões",
        "descobrir quem envenenou o poço da praça central",
        "negociar passagem segura pela floresta nebulosa",
        "recuperar o medalhão de prata na estalagem antiga",
        "traduzir as runas gravadas no sino da capela",
        "interceptar o mensageiro antes do amanhecer",
        "proteger o arquivo secreto das enchentes do inverno",
        "revelar a identidade do informante do conselho",
        "THREAD_PASSO_15: selar a comporta subterrânea antes da tempestade",
    ];
    for (idx, thread_text) in distinct_threads.iter().enumerate() {
        let i = idx + 2;
        let ti = add_turn(&store, &cid, &format!("Passo {i}"), &format!("Lia: Seguimos no passo {i}.")).await;
        let is_last = i == 15;
        let facts = if is_last {
            json!([{
                "kind": "CHARACTER_FACT",
                "subject": "Lia",
                "content": "Lia passou a confiar plenamente em Alex e entregou a chave do farol.",
                "importance": 0.9,
                "confidence": 0.95,
                "visibility": "public",
                // Paraphrased replaces (not exact character-for-character match!)
                "replaces": "Lia desconfia de Alex e mantém distância no farol",
                "existingId": "",
                "knowledge": []
            }])
        } else {
            json!([])
        };
        store
            .call(Request::ApplyExtraction(json!({
                "convId": cid,
                "interactionId": ti["interactionId"],
                "versionId": ti["versionId"],
                "versionIds": [ti["versionId"]],
                "sourceText": format!("Passo {i} da investigação."),
                "extraction": {
                    "summary": format!("Resumo do passo {i}."),
                    "cast": [],
                    "scene": {"location": "farol", "time": "noite", "mood": "calmo", "present": ["Alex", "Lia"], "objects": [], "positions": {}, "holding": {}, "locations": {}},
                    "facts": facts,
                    "relationships": [],
                    "openThreads": [thread_text],
                    "resolvedThreads": []
                }
            })))
            .await
            .unwrap();
    }

    let overview = store.call(Request::Memories(cid.clone())).await.unwrap();
    let mems = overview["memories"].as_array().unwrap();
    assert!(
        !mems
            .iter()
            .any(|m| m["content"].as_str().unwrap_or_default().contains("desconfia profundamente")),
        "Stale initial fact must be superseded by paraphrased replaces: {mems:?}"
    );
    assert!(
        mems.iter()
            .any(|m| m["content"].as_str().unwrap_or_default().contains("confiar plenamente")),
        "Updated fact must remain active: {mems:?}"
    );

    // Context must keep BOTH the oldest overarching thread AND the newest active threads
    let data = store
        .call(Request::Context(json!({
            "convId": cid,
            "pendingUserText": "Vamos continuar.",
            "maxPairs": 8
        })))
        .await
        .unwrap();
    let ctx = context::assemble(&data, &json!({}), "send", &plan(), None).unwrap();
    let last = ctx.messages.last().unwrap()["content"].as_str().unwrap();
    assert!(last.contains("THREAD_INICIAL_01"), "Oldest anchor thread preserved:\n{last}");
    assert!(last.contains("THREAD_PASSO_15"), "Newest active thread must not be starved:\n{last}");

    // Scene-entity retrieval surfaces Lia's current fact even when userText does not mention "Lia"
    let ret = store
        .call(Request::Retrieve(json!({
            "convId": cid,
            "queryText": "Olho em silêncio.",
            "sceneEntities": ["lia"],
            "beforeSeq": 16,
            "windowStartSeq": 16,
            "limit": 12
        })))
        .await
        .unwrap();
    let cands = ret["candidates"].as_array().unwrap();
    assert!(
        cands
            .iter()
            .any(|m| m["content"].as_str().unwrap_or_default().contains("chave do farol")),
        "Active scene NPC memory should surface on brief contextual user reply: {cands:?}"
    );

    store.call(Request::Close).await.unwrap();
}

#[test]
fn max_pairs_50_with_3000_char_turns_steps_smoothly_without_retrieval_black_hole() {
    let long_reply = "*Lia caminha pelo corredor de pedra iluminado por velas.* Lia: ".to_owned()
        + &"Precisamos revisar cada detalhe do plano antes de atravessar o pátio norte esta noite. "
            .repeat(34);
    assert!(long_reply.chars().count() >= 2900);
    let pairs: Vec<Value> = (1..=50)
        .map(|s| {
            json!({
                "id": format!("i{s}"),
                "seq": s,
                "user": format!("Turno {s}: olho para Lia e pergunto o que devemos fazer agora no corredor."),
                "assistant": long_reply,
                "complete": true
            })
        })
        .collect();
    let data = json!({
        "conv": {
            "persona": "Alex",
            "prompt": "Lia e Kael investigam a cidadela. ".repeat(40),
            "settings": { "context": { "preferredPairs": 50 } }
        },
        "pairs": pairs,
        "totalPairs": 50,
        "beforeSeq": 51,
        "cast": [],
        "scene": {"location": "Corredor", "present": ["Alex", "Lia"]},
        "pinned": [],
        "relationships": [],
        "threads": [],
        "notes": [],
        "episodes": [],
        "timeline": {"current": null},
        "sync": {"lag": 0, "synced": true},
        "unprocessed": [],
        "current": {"interactionId": null, "seq": 51, "userText": "Vamos seguir em frente.", "priorParts": []}
    });

    let p = plan();
    let ctx = context::assemble(&data, &json!({}), "send", &p, None).unwrap();
    let win_start = context::retrieval_window_start_for_plan(&data, &p);
    let actual_window = 51 - (ctx.selected_history_len as i64);

    // Must step down smoothly (e.g. 20 or 25 pairs, NOT cliff-drop straight to 8!)
    assert!(
        ctx.selected_history_len >= 16,
        "50-pair ladder under 40k budget should land on an intermediate rung (>=16), got {}",
        ctx.selected_history_len
    );
    // Retrieval cutoff must not leave a multi-turn black hole below actual_window
    assert!(
        win_start >= actual_window - 5,
        "retrieval_window_start ({win_start}) drifted too far below actual assemble window ({actual_window})"
    );
}
