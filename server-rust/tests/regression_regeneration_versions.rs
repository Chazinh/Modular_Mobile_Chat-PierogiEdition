//! Anti-regression tests for multi-version message regeneration and multi-branch user edits:
//! - 12+ consecutive regenerations keep every version intact (never capped at 2).
//! - `versionCount` and 1-based `versionIndex` stay accurate across regeneration, in-flight
//!   generations, selecting any historical version, and regenerating again afterwards.
//! - Failed/empty regeneration removes only the empty attempt and keeps prior versions intact.
//! - 12+ consecutive user-message edits (both root and child turns) preserve all sibling branches.
//! - Encrypted PC <-> Mobile `SyncDelta` preserves all 12 regenerated versions and all 12 branches.

use axum::{body::Body, extract::ConnectInfo, http::Request as HttpRequest};
use http_body_util::BodyExt;
use modularchat_server::{
    api::{AppState, router},
    config::Config,
    rules,
    store::{FinishRequest, Request, Store, TurnRequest},
};
use serde_json::{Value, json};
use std::{net::SocketAddr, path::Path};
use tower::ServiceExt;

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

async fn api_call(state: &AppState, method: &str, uri: &str, body: Option<Value>) -> (u16, Value) {
    let mut builder = HttpRequest::builder()
        .method(method)
        .uri(uri)
        .extension(ConnectInfo("127.0.0.1:0".parse::<SocketAddr>().unwrap()));
    let body = if let Some(val) = body {
        builder = builder.header("content-type", "application/json");
        Body::from(val.to_string())
    } else {
        Body::empty()
    };
    let req = builder.body(body).unwrap();
    let res = router(state.clone()).oneshot(req).await.unwrap();
    let code = res.status().as_u16();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn create_conv(store: &Store, name: &str) -> String {
    let conv = store
        .call(Request::CreateConversation(json!({
            "name": name,
            "persona": "Alex",
            "routeId": "antigravity:gemini-4-helium",
            "presetId": "gemini-helium",
            "effort": "low",
            "prompt": "Mira é uma bibliotecária observadora."
        })))
        .await
        .unwrap();
    conv["id"].as_str().unwrap().to_owned()
}

async fn run_turn(
    store: &Store,
    cid: &str,
    mode: &str,
    content: Option<&str>,
    target_id: Option<&str>,
    reply: &str,
) -> (Value, Value) {
    let begin = store
        .call(Request::BeginTurn(
            serde_json::from_value::<TurnRequest>(json!({
                "convId": cid,
                "mode": mode,
                "content": content,
                "targetId": target_id,
                "routeId": "antigravity:gemini-4-helium",
                "presetId": "gemini-helium",
                "effort": "low"
            }))
            .unwrap(),
        ))
        .await
        .unwrap();
    let fin = store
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
    (begin, fin)
}

#[tokio::test]
async fn twelve_regenerations_keep_all_versions_and_track_version_index_over_http() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(isolated_config(dir.path())).await.unwrap();
    let cid = create_conv(&state.store, "Regen 12x").await;

    // Initial turn (version 1)
    let (first_begin, first_fin) = run_turn(
        &state.store,
        &cid,
        "send",
        Some("Mira, conte a primeira versão da história."),
        None,
        "Mira: Versão 1 — A torre acendeu ao entardecer.",
    )
    .await;
    let part_id = first_begin["partId"].as_str().unwrap().to_owned();
    assert_eq!(first_fin["message"]["versionCount"], 1);
    assert_eq!(first_fin["message"]["versionIndex"], 1);

    // 11 consecutive regenerations -> 12 total distinct versions
    let mut version_ids = vec![first_begin["versionId"].as_str().unwrap().to_owned()];
    for n in 2..=12 {
        let (b, f) = run_turn(
            &state.store,
            &cid,
            "regenerate",
            None,
            Some(&part_id),
            &format!("Mira: Versão {n} — Alternativa número {n} preservada."),
        )
        .await;
        version_ids.push(b["versionId"].as_str().unwrap().to_owned());
        assert_eq!(f["message"]["versionCount"], n);
        assert_eq!(f["message"]["versionIndex"], n);
    }

    // Verify GET /api/chats/:id reports 12/12
    let (code, chat) = api_call(&state, "GET", &format!("/api/chats/{cid}"), None).await;
    assert_eq!(code, 200);
    let asst = chat["history"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "assistant")
        .unwrap();
    assert_eq!(asst["versionCount"], 12);
    assert_eq!(asst["versionIndex"], 12);
    assert_eq!(asst["versionId"], version_ids[11]);

    // Verify GET /versions returns all 12 in chronological order, preserving V1
    let (code, list) = api_call(
        &state,
        "GET",
        &format!("/api/chats/{cid}/messages/{part_id}/versions"),
        None,
    )
    .await;
    assert_eq!(code, 200);
    let versions = list["versions"].as_array().unwrap();
    assert_eq!(versions.len(), 12);
    assert!(versions[0]["content"].as_str().unwrap().contains("Versão 1"));
    assert!(versions[11]["content"].as_str().unwrap().contains("Versão 12"));
    assert_eq!(versions[11]["selected"], true);

    // Select version #1 out of 12 via HTTP
    let (code, selected) = api_call(
        &state,
        "POST",
        &format!(
            "/api/chats/{cid}/messages/{part_id}/versions/{}/select",
            version_ids[0]
        ),
        Some(json!({})),
    )
    .await;
    assert_eq!(code, 200);
    assert_eq!(selected["versionCount"], 12);
    assert_eq!(selected["versionIndex"], 1);
    assert!(selected["content"].as_str().unwrap().contains("Versão 1"));

    // Select version #5 out of 12 via HTTP
    let (code, selected5) = api_call(
        &state,
        "POST",
        &format!(
            "/api/chats/{cid}/messages/{part_id}/versions/{}/select",
            version_ids[4]
        ),
        Some(json!({})),
    )
    .await;
    assert_eq!(code, 200);
    assert_eq!(selected5["versionCount"], 12);
    assert_eq!(selected5["versionIndex"], 5);

    // Start a 13th regeneration (in-flight): generating row must NOT inflate vcount or leak into /versions
    let inflight = state
        .store
        .call(Request::BeginTurn(
            serde_json::from_value::<TurnRequest>(json!({
                "convId": cid,
                "mode": "regenerate",
                "targetId": part_id,
                "routeId": "antigravity:gemini-4-helium",
                "presetId": "gemini-helium",
                "effort": "low"
            }))
            .unwrap(),
        ))
        .await
        .unwrap();
    let (code, during_chat) = api_call(&state, "GET", &format!("/api/chats/{cid}"), None).await;
    assert_eq!(code, 200);
    let during_asst = during_chat["history"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "assistant")
        .unwrap();
    assert_eq!(during_asst["versionCount"], 12);
    assert_eq!(during_asst["versionIndex"], 5);
    let (code, during_list) = api_call(
        &state,
        "GET",
        &format!("/api/chats/{cid}/messages/{part_id}/versions"),
        None,
    )
    .await;
    assert_eq!(code, 200);
    assert_eq!(during_list["versions"].as_array().unwrap().len(), 12);

    // Finish 13th regeneration -> now 13/13, and V1 is STILL intact
    let fin13 = state
        .store
        .call(Request::FinishGeneration(
            serde_json::from_value::<FinishRequest>(json!({
                "generationId": inflight["generationId"],
                "status": "complete",
                "text": "Mira: Versão 13 — Gerada depois de visitar a versão 5.",
                "usage": {}
            }))
            .unwrap(),
        ))
        .await
        .unwrap();
    assert_eq!(fin13["message"]["versionCount"], 13);
    assert_eq!(fin13["message"]["versionIndex"], 13);

    let (code, list13) = api_call(
        &state,
        "GET",
        &format!("/api/chats/{cid}/messages/{part_id}/versions"),
        None,
    )
    .await;
    assert_eq!(code, 200);
    let versions13 = list13["versions"].as_array().unwrap();
    assert_eq!(versions13.len(), 13);
    assert!(versions13[0]["content"].as_str().unwrap().contains("Versão 1"));
    assert!(versions13[12]["content"].as_str().unwrap().contains("Versão 13"));

    state.shutdown().await;
}

#[tokio::test]
async fn empty_failed_regeneration_removes_only_empty_attempt_and_preserves_prior_versions() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(isolated_config(dir.path())).await.unwrap();
    let cid = create_conv(&state.store, "Empty Regen Safety").await;

    let (b1, _) = run_turn(&state.store, &cid, "send", Some("Oi"), None, "Mira: V1").await;
    let part_id = b1["partId"].as_str().unwrap().to_owned();
    run_turn(&state.store, &cid, "regenerate", None, Some(&part_id), "Mira: V2").await;
    run_turn(&state.store, &cid, "regenerate", None, Some(&part_id), "Mira: V3").await;

    // 4th attempt finishes empty with error
    let empty_begin = state
        .store
        .call(Request::BeginTurn(
            serde_json::from_value::<TurnRequest>(json!({
                "convId": cid,
                "mode": "regenerate",
                "targetId": part_id,
                "routeId": "antigravity:gemini-4-helium",
                "presetId": "gemini-helium",
                "effort": "low"
            }))
            .unwrap(),
        ))
        .await
        .unwrap();
    let empty_fin = state
        .store
        .call(Request::FinishGeneration(
            serde_json::from_value::<FinishRequest>(json!({
                "generationId": empty_begin["generationId"],
                "status": "error",
                "text": "   ",
                "usage": {},
                "error": "Timeout simulado"
            }))
            .unwrap(),
        ))
        .await
        .unwrap();
    assert_eq!(empty_fin["versionKept"], false);

    // All 3 prior versions must survive intact with V3 still active
    let (code, chat) = api_call(&state, "GET", &format!("/api/chats/{cid}"), None).await;
    assert_eq!(code, 200);
    let asst = chat["history"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "assistant")
        .unwrap();
    assert_eq!(asst["versionCount"], 3);
    assert_eq!(asst["versionIndex"], 3);
    assert_eq!(asst["content"], "Mira: V3");

    state.shutdown().await;
}

#[tokio::test]
async fn twelve_user_edits_preserve_all_sibling_branches_on_root_and_child_turns() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(isolated_config(dir.path())).await.unwrap();
    let cid = create_conv(&state.store, "Branch 12x").await;

    // Root turn: 1 original + 11 edits = 12 sibling branches
    let (root1, _) = run_turn(&state.store, &cid, "send", Some("Raiz 1"), None, "Mira: R1").await;
    let mut root_ids = vec![root1["interactionId"].as_str().unwrap().to_owned()];
    for n in 2..=12 {
        let prev = root_ids.last().unwrap().clone();
        let (b, _) = run_turn(
            &state.store,
            &cid,
            "edit",
            Some(&format!("Raiz {n}")),
            Some(&prev),
            &format!("Mira: R{n}"),
        )
        .await;
        root_ids.push(b["interactionId"].as_str().unwrap().to_owned());
    }
    let (code, chat) = api_call(&state, "GET", &format!("/api/chats/{cid}"), None).await;
    assert_eq!(code, 200);
    assert_eq!(chat["history"][0]["branch"]["count"], 12);
    assert_eq!(chat["history"][0]["branch"]["index"], 12);

    // Switch back to branch #1, then #6, then #12 via HTTP
    for (idx, target) in [(1, &root_ids[0]), (6, &root_ids[5]), (12, &root_ids[11])] {
        let (code, activated) = api_call(
            &state,
            "POST",
            &format!("/api/chats/{cid}/branches/activate"),
            Some(json!({ "interactionId": target })),
        )
        .await;
        assert_eq!(code, 200);
        assert_eq!(activated["history"][0]["branch"]["count"], 12);
        assert_eq!(activated["history"][0]["branch"]["index"], idx);
    }

    // Child turn under root #12: 1 original + 11 edits = 12 child branches
    let (child1, _) = run_turn(&state.store, &cid, "send", Some("Filho 1"), None, "Mira: C1").await;
    let mut child_ids = vec![child1["interactionId"].as_str().unwrap().to_owned()];
    for n in 2..=12 {
        let prev = child_ids.last().unwrap().clone();
        let (b, _) = run_turn(
            &state.store,
            &cid,
            "edit",
            Some(&format!("Filho {n}")),
            Some(&prev),
            &format!("Mira: C{n}"),
        )
        .await;
        child_ids.push(b["interactionId"].as_str().unwrap().to_owned());
    }
    let (code, chat2) = api_call(&state, "GET", &format!("/api/chats/{cid}"), None).await;
    assert_eq!(code, 200);
    assert_eq!(chat2["history"][2]["branch"]["count"], 12);
    assert_eq!(chat2["history"][2]["branch"]["index"], 12);

    state.shutdown().await;
}

#[tokio::test]
async fn encrypted_sync_preserves_twelve_regenerated_versions_and_twelve_branches() {
    let pc_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let pc = Store::open_encrypted(pc_dir.path()).unwrap();
    let phone = Store::open_encrypted(phone_dir.path()).unwrap();
    let pc_id = pc.call(Request::SyncStatus(json!({}))).await.unwrap()["serverId"].clone();
    let phone_id = phone.call(Request::SyncStatus(json!({}))).await.unwrap()["serverId"].clone();
    let model = rules::hash("sync-version-parity-fixture");

    let cid = create_conv(&pc, "Sync 12v + 12b").await;

    // 12 branches on turn 1
    let (t1, _) = run_turn(&pc, &cid, "send", Some("Ramo 1"), None, "Mira: R1").await;
    let mut prev_iid = t1["interactionId"].as_str().unwrap().to_owned();
    let mut part_id = t1["partId"].as_str().unwrap().to_owned();
    for n in 2..=12 {
        let (b, _) = run_turn(
            &pc,
            &cid,
            "edit",
            Some(&format!("Ramo {n}")),
            Some(&prev_iid),
            &format!("Mira: R{n}-V1"),
        )
        .await;
        prev_iid = b["interactionId"].as_str().unwrap().to_owned();
        part_id = b["partId"].as_str().unwrap().to_owned();
    }
    // 11 regenerations on branch #12 -> 12 versions
    for v in 2..=12 {
        run_turn(
            &pc,
            &cid,
            "regenerate",
            None,
            Some(&part_id),
            &format!("Mira: R12-V{v}"),
        )
        .await;
    }

    // Pull snapshot from PC and push to encrypted Phone vault via SyncDelta
    let offer = pc
        .call(Request::SyncDelta {
            value: json!({
                "format": "modularchat-sync",
                "version": 1,
                "peerId": phone_id,
                "known": [],
                "convIds": [cid],
                "limit": 4
            }),
            embedding_model: model.clone(),
        })
        .await
        .unwrap();
    let entry = &offer["snapshots"][0];
    let applied = phone
        .call(Request::SyncDelta {
            value: json!({
                "format": "modularchat-sync",
                "version": 1,
                "peerId": pc_id,
                "batchId": uuid::Uuid::new_v4().to_string(),
                "known": [],
                "convIds": [cid],
                "limit": 4,
                "pushes": [{
                    "convId": entry["convId"],
                    "baseHash": Value::Null,
                    "hash": entry["hash"],
                    "snapshot": entry["snapshot"]
                }]
            }),
            embedding_model: model,
        })
        .await
        .unwrap();
    assert!(applied["conflicts"].as_array().unwrap().is_empty(), "{applied}");

    let phone_chat = phone.call(Request::GetConversation(cid.clone())).await.unwrap();
    assert_eq!(phone_chat["history"][0]["branch"]["count"], 12);
    assert_eq!(phone_chat["history"][0]["branch"]["index"], 12);
    assert_eq!(phone_chat["history"][1]["versionCount"], 12);
    assert_eq!(phone_chat["history"][1]["versionIndex"], 12);

    let phone_versions = phone
        .call(Request::Versions {
            conv_id: cid,
            part_id,
        })
        .await
        .unwrap();
    assert_eq!(phone_versions.as_array().unwrap().len(), 12);

    pc.call(Request::Close).await.unwrap();
    phone.call(Request::Close).await.unwrap();
}
