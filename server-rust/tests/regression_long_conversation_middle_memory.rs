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
            let summary = if i == 7 {
                "EPISODIO_MARCO_7: durante a madrugada chuvosa no cais antigo, Alex e Lia decifraram os registros ocultos do porto, descobriram a traição do conselho e firmaram um pacto secreto antes do amanhecer. O combinado determinou que ninguém revelaria o mapa até a próxima lua nova, deixando ambos em alerta máximo para a travessia seguinte.".to_owned()
            } else {
                format!("EPISODIO_MARCO_{i}: acontecimento relevante dos turnos {from} a {to}.")
            };
            json!({
                "id": format!("ep-{i}"),
                "fromSeq": from,
                "toSeq": to,
                "summary": summary,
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

    // Opening anchor preserved with chronological turn tag
    assert!(
        last.contains("[T1–5] EPISODIO_MARCO_0"),
        "Opening episode must be kept with turn tag:\n{last}"
    );
    // Middle episodes NOT wiped out by trailing notes
    let middle_present = (4..=11)
        .filter(|i| last.contains(&format!("EPISODIO_MARCO_{i}")))
        .count();
    assert!(
        middle_present >= 3,
        "Stratified timeline must keep middle episodes instead of creating a middle vacuum (found {middle_present}):\n{last}"
    );
    // Stratified omissions must be explicitly marked so skipped turns don't appear consecutive
    assert!(
        last.contains("trechos intermediários omitidos"),
        "Skipped timeline stretches must emit explicit gap markers:\n{last}"
    );
    // Query-recalled middle episode stays in its exact chronological slot inside [LINHA DO TEMPO ANTERIOR]
    // (protected from 260-char clipping) and is NOT duplicated out-of-order after the timeline!
    assert!(
        last.contains("[T36–40] EPISODIO_MARCO_7")
            && last.contains("firmaram um pacto secreto antes do amanhecer")
            && last.contains("deixando ambos em alerta máximo para a travessia seguinte."),
        "Recalled middle episode must stay unclipped in-place in [LINHA DO TEMPO ANTERIOR]:\n{last}"
    );
    assert!(
        !last.contains("[ARCOS ANTERIORES RELEVANTES]"),
        "Already-in-timeline middle episode must NOT be duplicated out-of-order at the bottom:\n{last}"
    );
    let pos_ep0 = last.find("EPISODIO_MARCO_0").unwrap();
    let pos_ep7 = last.find("EPISODIO_MARCO_7").unwrap();
    let pos_ep15 = last.find("EPISODIO_MARCO_15").unwrap();
    assert!(
        pos_ep0 < pos_ep7 && pos_ep7 < pos_ep15,
        "Recalled middle episode must stay strictly between earlier and later episodes:\n{last}"
    );
    assert_eq!(ctx.report["episodesRecalled"], 1);
}

#[test]
fn chronological_ordering_across_memories_raw_excerpts_and_omitted_recalled_arcs() {
    let pairs: Vec<Value> = (81..=95)
        .map(|s| {
            json!({
                "id": format!("i{s}"),
                "seq": s,
                "user": format!("Turno {s}"),
                "assistant": format!("Lia: Seguimos no turno {s}."),
                "complete": true
            })
        })
        .collect();

    let data = json!({
        "conv": {
            "persona": "Alex",
            "prompt": "Lia e Kael investigam a cidadela.",
            "settings": { "context": { "preferredPairs": 15, "minPairs": 8, "maxPairs": 15 } }
        },
        "pairs": pairs,
        "totalPairs": 95,
        "beforeSeq": 96,
        "cast": [],
        "scene": {"location": "Torre", "present": ["Alex", "Lia", "Kael"]},
        "pinned": [
            {
                "id": "pin-world",
                "kind": "WORLD_FACT",
                "subject": "Mundo",
                "content": "A cidadela fecha os portões ao pôr do sol.",
                "visibility": "public",
                "knowledge": []
            },
            {
                "id": "pin-t12",
                "kind": "EVENT",
                "subject": "Lia",
                "sourceSeq": 12,
                "content": "Lia jurou proteger a relíquia.",
                "visibility": "public",
                "knowledge": [{"name": "Lia", "state": "knows"}]
            }
        ],
        "relationships": [],
        "threads": [],
        "notes": [],
        "episodes": [],
        "timeline": {"current": null},
        "sync": {"lag": 0, "synced": true},
        "unprocessed": [],
        "current": {"interactionId": null, "seq": 96, "userText": "Vamos revisar a ordem dos fatos.", "priorParts": []}
    });

    // Intentionally shuffled by relevance score (newer high-score events BEFORE older events!)
    let retrieval = json!({
        "candidates": [
            {
                "type": "memory",
                "id": "mem-t72",
                "kind": "EVENT",
                "subject": "Lia",
                "sourceSeq": 72,
                "content": "EVENTO_T72: Lia revelou o segredo na torre.",
                "score": 0.98,
                "visibility": "public",
                "knowledge": [{"name": "Lia", "state": "knows"}, {"name": "Kael", "state": "knows"}]
            },
            {
                "type": "memory",
                "id": "mem-t19",
                "kind": "EVENT",
                "subject": "Lia",
                "sourceSeq": 19,
                "content": "EVENTO_T19: Lia entregou a chave para Alex.",
                "score": 0.91,
                "visibility": "public",
                "knowledge": [{"name": "Lia", "state": "knows"}]
            },
            {
                "type": "memory",
                "id": "mem-t54",
                "kind": "EVENT",
                "subject": "Alex",
                "sourceSeq": 54,
                "content": "EVENTO_T54: Alex perdeu a chave na ponte.",
                "score": 0.87,
                "visibility": "public",
                "knowledge": [{"name": "Lia", "state": "knows"}]
            },
            {
                "type": "memory",
                "id": "mem-t28",
                "kind": "EVENT",
                "subject": "Kael",
                "sourceSeq": 28,
                "content": "EVENTO_T28: Kael encontrou o mapa no porão.",
                "score": 0.82,
                "visibility": "public",
                "knowledge": [{"name": "Kael", "state": "knows"}]
            },
            {
                "type": "episode",
                "id": "omitted-late",
                "fromSeq": 50,
                "toSeq": 55,
                "text": "ARCO_T50_55: fuga pela ponte quebrada.",
                "score": 0.92
            },
            {
                "type": "episode",
                "id": "omitted-early",
                "fromSeq": 15,
                "toSeq": 20,
                "text": "ARCO_T15_20: chegada inicial ao cais.",
                "score": 0.80
            }
        ],
        "privateMemories": [
            {
                "type": "memory",
                "id": "priv-t61",
                "kind": "SECRET",
                "subject": "Kael",
                "sourceSeq": 61,
                "content": "SEGREDO_T61: Kael escondeu a carta rasgada.",
                "score": 0.95,
                "visibility": "private",
                "knowledge": [{"name": "Kael", "state": "knows"}]
            }
        ],
        "raw": [
            {
                "sourceId": "s68",
                "role": "assistant",
                "sourceInteractionId": "i68",
                "sourceSeq": 68,
                "start": 0,
                "end": 34,
                "text": "RAW_T68: Kael fechou a porta alta."
            },
            {
                "sourceId": "s24a",
                "role": "assistant",
                "sourceInteractionId": "i24",
                "sourceSeq": 24,
                "start": 0,
                "end": 38,
                "text": "RAW_T24_ASST: Lia aceitou a proposta."
            },
            {
                "sourceId": "s24u",
                "role": "user",
                "sourceInteractionId": "i24",
                "sourceSeq": 24,
                "start": 0,
                "end": 37,
                "text": "RAW_T24_USER: Alex propôs o acordo."
            }
        ]
    });

    let ctx = context::assemble(&data, &retrieval, "send", &plan(), None).unwrap();
    let last = ctx.messages.last().unwrap()["content"].as_str().unwrap();

    // Context header explains strict chronological markers
    assert!(
        last.contains("ordem cronológica estrita dos turnos"),
        "Header must declare chronological order rule:\n{last}"
    );

    // 1. Pinned anchors first (dated pinned chronologically, then timeless world fact),
    // followed by all retrieved public+private memories strictly oldest-to-newest (T19..T72)
    let mem_markers = [
        "[M1] (fixada, EVENT, T12) Lia:",
        "[M2] (fixada, WORLD_FACT) Mundo:",
        "[M3] (EVENT, T19) Lia: EVENTO_T19",
        "[M4] (EVENT, T28) Kael: EVENTO_T28",
        "[M5] (EVENT, T54) Alex: EVENTO_T54",
        "[M6] (SECRET, T61) Kael: SEGREDO_T61",
        "[M7] (EVENT, T72) Lia: EVENTO_T72",
    ];
    let mem_positions: Vec<usize> = mem_markers
        .iter()
        .map(|m| last.find(m).unwrap_or_else(|| panic!("Missing memory marker '{m}':\n{last}")))
        .collect();
    assert!(
        mem_positions.windows(2).all(|w| w[0] < w[1]),
        "Memories must be strictly chronological after top-K selection: {mem_positions:?}\n{last}"
    );

    // Knowledge matrix indices align with post-sort [M#] numbering (Kael knows [M2]=WORLD_FACT, [M4]=T28, [M6]=T61, [M7]=T72)
    let kael_line = last
        .lines()
        .find(|l| l.starts_with("Kael:"))
        .expect("Kael knowledge line");
    let kael_knows = kael_line.split("NÃO sabe").next().unwrap_or(kael_line);
    assert!(
        kael_knows.contains("[M2]")
            && kael_knows.contains("[M4]")
            && kael_knows.contains("[M6]")
            && kael_knows.contains("[M7]"),
        "Kael knowledge indices must align with chronologically sorted [M#]: {kael_line}"
    );
    assert!(
        !kael_knows.contains("[M3]") && !kael_knows.contains("[M5]"),
        "Kael must remain unaware of [M3] and [M5]: {kael_line}"
    );

    // 2. Omitted recalled episodes surface in chronological order with turn tags
    let pos_arc_early = last.find("- [T15–20] ARCO_T15_20").expect("early omitted arc");
    let pos_arc_late = last.find("- [T50–55] ARCO_T50_55").expect("late omitted arc");
    assert!(
        pos_arc_early < pos_arc_late,
        "Omitted recalled arcs must be sorted chronologically:\n{last}"
    );

    // 3. Raw excerpts sorted chronologically (user before assistant on same turn, T24 before T68)
    // and prefixed with "- [T#]" so ACP "\n\n[" section splitting stays intact
    let pos_raw_u24 = last.find("- [T24] RAW_T24_USER").expect("raw T24 user");
    let pos_raw_a24 = last.find("- [T24] RAW_T24_ASST").expect("raw T24 assistant");
    let pos_raw_68 = last.find("- [T68] RAW_T68").expect("raw T68");
    assert!(
        pos_raw_u24 < pos_raw_a24 && pos_raw_a24 < pos_raw_68,
        "Raw excerpts must be strictly chronological with user before assistant:\n{last}"
    );
}

#[tokio::test]
async fn queue_episodes_never_stitches_across_unextracted_middle_turn_gap() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let cid = store
        .call(Request::CreateConversation(json!({
            "name": "Contiguous Episode Gap Test",
            "persona": "Alex",
            "routeId": "antigravity:gemini-helium",
            "presetId": "gemini-helium",
            "prompt": "Lia investiga a fortaleza."
        })))
        .await
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Create 32 turns so cutoff leaves turns 1..=17 eligible for episode queueing (32 - 15 = 17).
    let mut turn_info = Vec::new();
    for i in 1..=32 {
        let begin = store
            .call(Request::BeginTurn(
                serde_json::from_value::<TurnRequest>(json!({
                    "convId": cid,
                    "mode": "send",
                    "content": format!("Turno {i}: seguimos investigando a fortaleza."),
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
                    "text": format!("Lia: Seguimos investigando a fortaleza no turno {i}."),
                    "usage": {}
                }))
                .unwrap(),
            ))
            .await
            .unwrap();
        turn_info.push((i, begin));
    }

    // Extract turns 1..=9 and 11..=17, deliberately leaving turn 10 UNEXTRACTED (delayed job).
    for (i, t) in &turn_info {
        if *i > 17 || *i == 10 {
            continue;
        }
        store
            .call(Request::ApplyExtraction(json!({
                "convId": cid,
                "interactionId": t["interactionId"],
                "versionId": t["versionId"],
                "versionIds": [t["versionId"]],
                "sourceText": format!("Investigação contínua na fortaleza no turno {i}."),
                "extraction": {
                    "summary": format!("Investigação contínua na fortaleza durante o turno {i}."),
                    "cast": [],
                    "scene": {"location": "fortaleza", "time": "noite", "mood": "alerta", "present": ["Alex", "Lia"], "objects": [], "positions": {}, "holding": {}, "locations": {}},
                    "facts": [],
                    "relationships": [],
                    "openThreads": [],
                    "resolvedThreads": []
                }
            })))
            .await
            .unwrap();
    }

    let queued = store
        .call(Request::QueueEpisodes(cid.clone()))
        .await
        .unwrap()
        .as_u64()
        .unwrap();
    assert_eq!(queued, 1, "Only the contiguous 1..=9 block (>=8 turns) should queue; 11..=17 must wait");

    // Claim pending jobs and verify NO episode job spans across the missing turn 10!
    let mut episode_payloads = Vec::new();
    while let Ok(job) = store.call(Request::ClaimJob).await {
        if job.is_null() {
            break;
        }
        if job["kind"] == "episode" {
            episode_payloads.push(job["payload"].clone());
        }
        store
            .call(Request::FinishJob {
                id: job["id"].as_str().unwrap().to_owned(),
                status: "done".into(),
                error: None,
            })
            .await
            .unwrap();
    }
    assert_eq!(episode_payloads.len(), 1);
    let ep = &episode_payloads[0];
    assert_eq!(ep["fromSeq"], json!(1));
    assert_eq!(ep["toSeq"], json!(9));
    assert!(
        !(ep["fromSeq"].as_i64().unwrap() <= 9 && ep["toSeq"].as_i64().unwrap() >= 11),
        "Episode must never stitch across unextracted turn 10: {ep}"
    );

    // Also verify pinned memory tied to a turn exposes sourceSeq in both Memories and Context
    let turn_5_id = turn_info[4].1["interactionId"].as_str().unwrap().to_owned();
    let turn_5_ver = turn_info[4].1["versionId"].as_str().unwrap().to_owned();
    store
        .call(Request::ApplyExtraction(json!({
            "convId": cid,
            "interactionId": turn_5_id,
            "versionId": turn_5_ver,
            "versionIds": [turn_5_ver],
            "sourceText": "Lia entregou o anel de prata no turno 5.",
            "extraction": {
                "summary": "Investigação contínua na fortaleza durante o turno 5.",
                "cast": [],
                "scene": {"location": "fortaleza", "time": "noite", "mood": "alerta", "present": ["Alex", "Lia"], "objects": [], "positions": {}, "holding": {}, "locations": {}},
                "facts": [{
                    "kind": "EVENT",
                    "subject": "Lia",
                    "content": "Lia entregou o anel de prata a Alex na fortaleza.",
                    "importance": 0.9,
                    "confidence": 0.95,
                    "visibility": "public",
                    "replaces": "",
                    "existingId": "",
                    "knowledge": []
                }],
                "relationships": [],
                "openThreads": [],
                "resolvedThreads": []
            }
        })))
        .await
        .unwrap();
    let overview = store.call(Request::Memories(cid.clone())).await.unwrap();
    let ring_mem = overview["memories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["content"].as_str().unwrap_or_default().contains("anel de prata"))
        .expect("ring memory exists");
    assert_eq!(ring_mem["sourceSeq"], json!(5));
    let ring_id = ring_mem["id"].as_str().unwrap().to_owned();
    store
        .call(Request::PatchMemory {
            conv_id: cid.clone(),
            memory_id: ring_id,
            value: json!({"pinned": true}),
        })
        .await
        .unwrap();
    let ctx_data = store
        .call(Request::Context(json!({
            "convId": cid,
            "pendingUserText": "Seguimos.",
            "maxPairs": 8
        })))
        .await
        .unwrap();
    let pinned_ring = ctx_data["pinned"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["content"].as_str().unwrap_or_default().contains("anel de prata"))
        .expect("pinned ring memory in context_data");
    assert_eq!(pinned_ring["sourceSeq"], json!(5));

    store.call(Request::Close).await.unwrap();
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
