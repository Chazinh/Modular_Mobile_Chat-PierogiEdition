//! Anti-regression tests for cast lifecycle (clearHistory/duplicate/trash restore)
//! and character identity/kinship lock across subsequent narrative turns.

use modularchat_server::{
    context, memory_prompt, presets, s,
    store::{FinishRequest, Request, Store, TurnMode, TurnRequest},
};
use serde_json::{Value, json};

async fn create_conv(store: &Store, prompt: &str) -> Value {
    store
        .call(Request::CreateConversation(json!({
            "name": "Teste Elenco",
            "persona": "Alex",
            "routeId": "cbai/deepseek-v4.1-flash",
            "presetId": "deepseek-v41-flash",
            "effort": "high",
            "prompt": prompt
        })))
        .await
        .unwrap()
}

async fn run_turn(store: &Store, conv_id: &str, user_text: &str, reply: &str) -> Value {
    let begin = store
        .call(Request::BeginTurn(TurnRequest {
            conv_id: conv_id.to_owned(),
            mode: TurnMode::Send,
            content: user_text.to_owned(),
            op_id: None,
            target_id: None,
            route_id: None,
            preset_id: None,
            effort: None,
            request: json!({}),
        }))
        .await
        .unwrap();
    store
        .call(Request::FinishGeneration(FinishRequest {
            generation_id: s(&begin, "generationId"),
            status: "complete".into(),
            text: Some(reply.to_owned()),
            usage: json!({}),
            error: None,
        }))
        .await
        .unwrap();
    begin
}

#[tokio::test]
async fn clear_history_removes_narrative_cast_preserves_card_and_manual_and_restores_from_trash() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let conv = create_conv(
        &store,
        "Personagens:\nMira Solano: Maga principal da academia.",
    )
    .await;
    let cid = s(&conv, "id");

    // Seed card + user + manual characters
    store.call(Request::ReanalyzeCast(cid.clone())).await.unwrap();
    store
        .call(Request::SaveCast {
            conv_id: cid.clone(),
            value: json!({
                "name": "Guardião",
                "description": "Protetor da torre",
                "kind": "npc",
                "source": "manual",
                "confirmed": true
            }),
        })
        .await
        .unwrap();

    // Playthrough 1 introduces two narrative NPCs
    let t1 = run_turn(
        &store,
        &cid,
        "Dona Marta, a padeira da vila, nos cumprimenta junto de Carlos.",
        "Dona Marta: Bom dia! Carlos: Olá!",
    )
    .await;
    store
        .call(Request::ApplyExtraction(json!({
            "convId": cid,
            "interactionId": t1["interactionId"],
            "versionId": t1["versionId"],
            "versionIds": [t1["versionId"]],
            "sourceText": "Dona Marta, a padeira da vila, nos cumprimenta junto de Carlos.",
            "extraction": {
                "summary": "Dona Marta e Carlos cumprimentaram Alex.",
                "cast": [
                    {"name": "Dona Marta", "description": "Padeira da vila"},
                    {"name": "Carlos", "description": "Ajudante da padaria"}
                ],
                "scene": {
                    "location": "Praça",
                    "time": "Manhã",
                    "mood": "Calmo",
                    "present": ["Alex", "Dona Marta", "Carlos"],
                    "objects": [],
                    "characters": [
                        {"name": "Dona Marta", "location": "Praça", "position": "no balcão", "holding": []},
                        {"name": "Carlos", "location": "Praça", "position": "na porta", "holding": []}
                    ]
                },
                "facts": [],
                "relationships": [],
                "openThreads": [],
                "resolvedThreads": []
            }
        })))
        .await
        .unwrap();

    let cast_before = store.call(Request::Cast(cid.clone())).await.unwrap();
    let names_before: Vec<String> = cast_before
        .as_array()
        .unwrap()
        .iter()
        .map(|c| s(c, "name"))
        .collect();
    assert!(names_before.contains(&"Dona Marta".to_string()));
    assert!(names_before.contains(&"Carlos".to_string()));

    // Clear history -> narrative NPCs must be removed; card, manual and user remain
    let cleared = store.call(Request::ClearHistory(cid.clone())).await.unwrap();
    let cast_after_clear = store.call(Request::Cast(cid.clone())).await.unwrap();
    let names_after_clear: Vec<String> = cast_after_clear
        .as_array()
        .unwrap()
        .iter()
        .map(|c| s(c, "name"))
        .collect();
    assert!(
        !names_after_clear.contains(&"Dona Marta".to_string()),
        "Narrative NPC Dona Marta must be cleared on ClearHistory: {names_after_clear:?}"
    );
    assert!(
        !names_after_clear.contains(&"Carlos".to_string()),
        "Narrative NPC Carlos must be cleared on ClearHistory: {names_after_clear:?}"
    );
    assert!(names_after_clear.contains(&"Alex".to_string()));
    assert!(names_after_clear.contains(&"Mira Solano".to_string()));
    assert!(names_after_clear.contains(&"Guardião".to_string()));

    // Restoring the cleared batch from trash restores narrative characters present in character_states
    store
        .call(Request::RestoreBatch {
            conv_id: cid.clone(),
            batch: s(&cleared, "batch"),
        })
        .await
        .unwrap();
    let cast_restored = store.call(Request::Cast(cid.clone())).await.unwrap();
    let names_restored: Vec<String> = cast_restored
        .as_array()
        .unwrap()
        .iter()
        .map(|c| s(c, "name"))
        .collect();
    assert!(names_restored.contains(&"Dona Marta".to_string()));
    assert!(names_restored.contains(&"Carlos".to_string()));

    // Clear again and start a brand-new conversation with Helena: old NPCs must NOT accumulate
    store.call(Request::ClearHistory(cid.clone())).await.unwrap();
    let t2 = run_turn(&store, &cid, "Helena chega à academia.", "Helena: Olá.").await;
    store
        .call(Request::ApplyExtraction(json!({
            "convId": cid,
            "interactionId": t2["interactionId"],
            "versionId": t2["versionId"],
            "versionIds": [t2["versionId"]],
            "sourceText": "Helena chega à academia.",
            "extraction": {
                "summary": "Helena chegou à academia.",
                "cast": [{"name": "Helena", "description": "Aluna nova da academia"}],
                "scene": null,
                "facts": [],
                "relationships": [],
                "openThreads": [],
                "resolvedThreads": []
            }
        })))
        .await
        .unwrap();
    let cast_new = store.call(Request::Cast(cid.clone())).await.unwrap();
    let names_new: Vec<String> = cast_new
        .as_array()
        .unwrap()
        .iter()
        .map(|c| s(c, "name"))
        .collect();
    assert!(names_new.contains(&"Helena".to_string()));
    assert!(!names_new.contains(&"Dona Marta".to_string()));
    assert!(!names_new.contains(&"Carlos".to_string()));

    store.call(Request::Close).await.unwrap();
}

#[tokio::test]
async fn duplicate_conversation_excludes_old_narrative_cast_while_keeping_card_and_manual() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let conv = create_conv(
        &store,
        "Personagens:\nMira Solano: Maga principal da academia.",
    )
    .await;
    let cid = s(&conv, "id");
    store.call(Request::ReanalyzeCast(cid.clone())).await.unwrap();
    store
        .call(Request::SaveCast {
            conv_id: cid.clone(),
            value: json!({
                "name": "Guardião",
                "description": "Manual",
                "source": "manual",
                "confirmed": true
            }),
        })
        .await
        .unwrap();
    let t1 = run_turn(&store, &cid, "Encontramos Marcos no bar.", "Marcos: E aí?").await;
    store
        .call(Request::ApplyExtraction(json!({
            "convId": cid,
            "interactionId": t1["interactionId"],
            "versionId": t1["versionId"],
            "versionIds": [t1["versionId"]],
            "sourceText": "Encontramos Marcos no bar.",
            "extraction": {
                "summary": "Marcos apareceu.",
                "cast": [{"name": "Marcos", "description": "Dono do bar"}],
                "scene": null,
                "facts": [],
                "relationships": [],
                "openThreads": [],
                "resolvedThreads": []
            }
        })))
        .await
        .unwrap();

    let copy = store
        .call(Request::DuplicateConversation(cid.clone()))
        .await
        .unwrap();
    let copy_cast = store
        .call(Request::Cast(s(&copy, "id")))
        .await
        .unwrap();
    let copy_names: Vec<String> = copy_cast
        .as_array()
        .unwrap()
        .iter()
        .map(|c| s(c, "name"))
        .collect();
    assert!(copy_names.contains(&"Alex".to_string()));
    assert!(copy_names.contains(&"Mira Solano".to_string()));
    assert!(copy_names.contains(&"Guardião".to_string()));
    assert!(
        !copy_names.contains(&"Marcos".to_string()),
        "Duplicate clean conversation must exclude old narrative NPCs: {copy_names:?}"
    );

    store.call(Request::Close).await.unwrap();
}

#[tokio::test]
async fn character_role_and_kinship_stay_locked_across_subsequent_turns() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let conv = create_conv(&store, "História familiar na cidade.").await;
    let cid = s(&conv, "id");

    // Turn 1: User introduces Clara explicitly as mother of Alex
    let t1 = run_turn(
        &store,
        &cid,
        "Clara, mãe de Alex e enfermeira aposentada, abre a porta da cozinha.",
        "Clara: Entre, filho, o café está quente.",
    )
    .await;
    store
        .call(Request::ApplyExtraction(json!({
            "convId": cid,
            "interactionId": t1["interactionId"],
            "versionId": t1["versionId"],
            "versionIds": [t1["versionId"]],
            "sourceText": "Clara, mãe de Alex e enfermeira aposentada, abre a porta da cozinha. Clara: Entre, filho, o café está quente.",
            "extraction": {
                "summary": "Clara, mãe de Alex, recebeu Alex na cozinha.",
                "cast": [{"name": "Clara", "description": "Mãe de Alex, enfermeira aposentada"}],
                "scene": {
                    "location": "Cozinha",
                    "time": "Manhã",
                    "mood": "Acolhedor",
                    "present": ["Alex", "Clara"],
                    "objects": [],
                    "characters": []
                },
                "facts": [{
                    "kind": "KINSHIP",
                    "subject": "Clara",
                    "content": "Clara é mãe de Alex.",
                    "importance": 0.9,
                    "confidence": 1.0,
                    "visibility": "public",
                    "knowledge": []
                }],
                "relationships": [
                    {"a": "Clara", "b": "Alex", "description": "mãe de Alex"}
                ],
                "openThreads": [],
                "resolvedThreads": []
            }
        })))
        .await
        .unwrap();

    // Turn 2: Local model mistakenly emits mutated description, dynamic relationship update,
    // ungrounded kinship to Lia, and contradictory gender/role flip to Bruno!
    let t2 = run_turn(
        &store,
        &cid,
        "Na sala, Clara serve chá para Lia e Bruno, depois discute com Alex sobre o horário.",
        "Clara: Dona Clara só quer que vocês cheguem cedo!",
    )
    .await;
    store
        .call(Request::ApplyExtraction(json!({
            "convId": cid,
            "interactionId": t2["interactionId"],
            "versionId": t2["versionId"],
            "versionIds": [t2["versionId"]],
            "sourceText": "Na sala, Clara serve chá para Lia e Bruno, depois discute com Alex sobre o horário. Clara: Dona Clara só quer que vocês cheguem cedo!",
            "extraction": {
                "summary": "Clara serviu chá para Lia e Bruno e discutiu com Alex.",
                "cast": [
                    {"name": "Clara", "aliases": ["Dona Clara"], "description": "Mãe de Lia"}
                ],
                "scene": {
                    "location": "Sala",
                    "time": "Tarde",
                    "mood": "Tenso",
                    "present": ["Alex", "Clara", "Lia", "Bruno"],
                    "objects": [],
                    "characters": []
                },
                "facts": [
                    {
                        "kind": "KINSHIP",
                        "subject": "Clara",
                        "content": "Clara é irmão de Bruno.",
                        "importance": 0.8,
                        "confidence": 0.9,
                        "visibility": "public",
                        "knowledge": []
                    }
                ],
                "relationships": [
                    {"a": "Clara", "b": "Alex", "description": "Discutiram na sala sobre o horário"},
                    {"a": "Clara", "b": "Lia", "description": "mãe de Lia"},
                    {"a": "Clara", "b": "Bruno", "description": "irmão de Bruno"}
                ],
                "openThreads": [],
                "resolvedThreads": []
            }
        })))
        .await
        .unwrap();

    // 1. Cast description remains locked to initial user introduction, while alias "Dona Clara" merged
    let cast = store.call(Request::Cast(cid.clone())).await.unwrap();
    let clara = cast
        .as_array()
        .unwrap()
        .iter()
        .find(|c| s(c, "name") == "Clara")
        .expect("Clara must exist in cast");
    assert_eq!(
        s(clara, "description"),
        "Mãe de Alex, enfermeira aposentada",
        "Narrative turn must NOT overwrite established character description"
    );
    assert!(
        clara["aliases"]
            .as_array()
            .unwrap()
            .contains(&json!("Dona Clara")),
        "New alias must still be merged"
    );

    // 2. Relationships preserve "mãe de Alex" alongside dynamic state, and reject hallucinated kinships
    let mem = store.call(Request::Memories(cid.clone())).await.unwrap();
    let rels = mem["relationships"].as_array().unwrap();
    let clara_alex = rels
        .iter()
        .find(|r| s(r, "a") == "Clara" && s(r, "b") == "Alex")
        .expect("Clara -> Alex relationship must survive");
    assert!(
        s(clara_alex, "description").to_lowercase().contains("mãe de alex")
            && s(clara_alex, "description").contains("Discutiram na sala"),
        "Dynamic relationship update must preserve kinship anchor: {clara_alex:?}"
    );
    assert!(
        !rels.iter().any(|r| s(r, "a") == "Clara" && s(r, "b") == "Lia"),
        "Ungrounded kinship Clara -> Lia must be rejected: {rels:?}"
    );
    assert!(
        !rels.iter().any(|r| s(r, "a") == "Clara" && s(r, "b") == "Bruno"),
        "Gender/role flip Clara -> Bruno (irmão) must be rejected: {rels:?}"
    );
    assert!(
        !mem["memories"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| s(m, "content").to_lowercase().contains("irmão de bruno")),
        "Contradictory KINSHIP fact must be rejected"
    );

    // 3. Manual UI edit (with id) MUST still update Clara's description
    store
        .call(Request::SaveCast {
            conv_id: cid.clone(),
            value: json!({
                "id": clara["id"],
                "name": "Clara",
                "description": "Mãe de Alex, médica aposentada",
                "confirmed": true
            }),
        })
        .await
        .unwrap();
    let cast_after_edit = store.call(Request::Cast(cid.clone())).await.unwrap();
    let clara_edited = cast_after_edit
        .as_array()
        .unwrap()
        .iter()
        .find(|c| s(c, "name") == "Clara")
        .unwrap();
    assert_eq!(s(clara_edited, "description"), "Mãe de Alex, médica aposentada");

    store.call(Request::Close).await.unwrap();
}

#[tokio::test]
async fn extraction_prompt_and_live_context_receive_anchored_cast_and_relationships() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let conv = create_conv(&store, "História escolar.").await;
    let cid = s(&conv, "id");

    let t1 = run_turn(
        &store,
        &cid,
        "Clara, mãe de Alex e professora de história, chega à escola.",
        "Clara: Olá!",
    )
    .await;
    store
        .call(Request::ApplyExtraction(json!({
            "convId": cid,
            "interactionId": t1["interactionId"],
            "versionId": t1["versionId"],
            "versionIds": [t1["versionId"]],
            "sourceText": "Clara, mãe de Alex e professora de história, chega à escola.",
            "extraction": {
                "summary": "Clara chegou à escola.",
                "cast": [{"name": "Clara", "aliases": ["Prof. Clara"], "description": "Mãe de Alex, professora de história"}],
                "scene": null,
                "facts": [],
                "relationships": [{"a": "Clara", "b": "Alex", "description": "mãe de Alex"}],
                "openThreads": [],
                "resolvedThreads": []
            }
        })))
        .await
        .unwrap();

    // Verify extraction prompt receives ELENCO CONHECIDO and RELAÇÕES ESTABELECIDAS
    let t2 = run_turn(&store, &cid, "Lia entra na sala.", "Lia: Bom dia!").await;
    let job = store
        .call(Request::EnqueueJob(json!({
            "convId": cid,
            "kind": "turn",
            "interactionId": t2["interactionId"],
            "versionId": t2["versionId"]
        })))
        .await
        .unwrap();
    let input = store.call(Request::JobInput(s(&job, "id"))).await.unwrap();
    let extraction_user_prompt = memory_prompt::desktop(
        &input,
        &input["scene"],
        &input["related"],
        &json!({"candidates": []}),
        "Lia entra na sala.",
        "",
        &[],
    );
    assert!(
        extraction_user_prompt.contains("ELENCO CONHECIDO")
            && extraction_user_prompt.contains("Clara")
            && extraction_user_prompt.contains("Mãe de Alex, professora de história"),
        "Extraction prompt must carry anchored cast: {extraction_user_prompt}"
    );
    assert!(
        extraction_user_prompt.contains("RELAÇÕES ESTABELECIDAS")
            && extraction_user_prompt.contains("Clara -> Alex: mãe de Alex"),
        "Extraction prompt must carry established relationships: {extraction_user_prompt}"
    );

    // Verify main chat live context receives [ELENCO CONHECIDO] for narrative character Clara
    let ctx_data = store
        .call(Request::Context(json!({
            "convId": cid,
            "pendingUserText": "O que Clara disse?"
        })))
        .await
        .unwrap();
    let plan = presets::request(&ctx_data["conv"], vec![], &json!({}));
    let assembled = context::assemble(&ctx_data, &json!({}), "send", &plan, None).unwrap();
    let combined: String = assembled
        .messages
        .iter()
        .filter_map(|m| m["content"].as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    assert!(
        combined.contains("[ELENCO CONHECIDO")
            && combined.contains("Clara (Prof. Clara): Mãe de Alex, professora de história"),
        "Main narrative context must include narrative cast bio: {combined}"
    );

    store.call(Request::Close).await.unwrap();
}
