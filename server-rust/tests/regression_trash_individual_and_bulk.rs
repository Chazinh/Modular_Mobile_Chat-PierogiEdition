//! Anti-regression tests for Trash ("Lixeira"):
//! - Individual conversation restore returns the chat to the main active chat list.
//! - Individual conversation permanent delete purges only that chat cleanly (no orphan rows, sync tombstone kept).
//! - Empty trash (`{ all: true }`) purges many trashed chats + deleted message batches cleanly and fast.

use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Request as HttpRequest, StatusCode},
};
use http_body_util::BodyExt;
use modularchat_server::{
    api::{AppState, router},
    config::Config,
    store::{FinishRequest, Request, Store, TurnRequest},
};
use serde_json::{Value, json};
use std::{net::SocketAddr, path::Path, time::Instant};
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

async fn seed_chat_with_turns(store: &Store, name: &str, turns: usize) -> (String, Vec<String>) {
    let conv = store
        .call(Request::CreateConversation(json!({
            "name": name,
            "persona": "Alex",
            "routeId": "antigravity:gemini-4-helium",
            "presetId": "gemini-helium",
            "effort": "high",
            "prompt": format!("{name} é uma personagem de teste para validação da lixeira.")
        })))
        .await
        .unwrap();
    let cid = conv["id"].as_str().unwrap().to_owned();
    let mut interaction_ids = Vec::with_capacity(turns);
    for i in 1..=turns {
        let begin = store
            .call(Request::BeginTurn(
                serde_json::from_value::<TurnRequest>(json!({
                    "convId": cid,
                    "mode": "send",
                    "content": format!("Mensagem {i} de {name} sobre o jardim cristalino."),
                    "routeId": "antigravity:gemini-4-helium",
                    "presetId": "gemini-helium",
                    "effort": "high"
                }))
                .unwrap(),
            ))
            .await
            .unwrap();
        interaction_ids.push(begin["interactionId"].as_str().unwrap().to_owned());
        store
            .call(Request::FinishGeneration(
                serde_json::from_value::<FinishRequest>(json!({
                    "generationId": begin["generationId"],
                    "status": "complete",
                    "text": format!("{name}: Resposta {i} confirmando a cena no jardim cristalino."),
                    "usage": {}
                }))
                .unwrap(),
            ))
            .await
            .unwrap();
    }
    (cid, interaction_ids)
}

#[tokio::test]
async fn individual_restore_moves_chat_out_of_trash_and_back_to_main_chat_list() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(isolated_config(dir.path())).await.unwrap();
    state.runner.stop();

    let (chat_a, _) = seed_chat_with_turns(&state.store, "Chat A", 2).await;
    let (chat_b, _) = seed_chat_with_turns(&state.store, "Chat B", 2).await;

    // Soft-delete both conversations via HTTP API.
    assert_eq!(api_call(&state, "DELETE", &format!("/api/chats/{chat_a}"), None).await.0, 200);
    assert_eq!(api_call(&state, "DELETE", &format!("/api/chats/{chat_b}"), None).await.0, 200);

    // Main active list must now be empty and Trash must list both chats.
    let (code, active) = api_call(&state, "GET", "/api/chats?archived=0&q=", None).await;
    assert_eq!(code, 200);
    assert_eq!(active["chats"].as_array().unwrap().len(), 0);

    let (code, trash) = api_call(&state, "GET", "/api/trash", None).await;
    assert_eq!(code, 200);
    let items = trash["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let item_a = items.iter().find(|it| it["id"] == chat_a).unwrap();
    assert_eq!(item_a["type"], "conversation");
    assert_eq!(item_a["name"], "Chat A");

    // Restore ONLY Chat A via POST /api/trash/restore.
    let (code, restored) = api_call(
        &state,
        "POST",
        "/api/trash/restore",
        Some(json!({"type": "conversation", "id": chat_a})),
    )
    .await;
    assert_eq!(code, StatusCode::OK.as_u16());
    assert_eq!(restored["id"], chat_a);
    assert_eq!(restored["archived"], false);

    // Chat A immediately reappears in the active main chat list with full history.
    let (code, active_after) = api_call(&state, "GET", "/api/chats?archived=0&q=", None).await;
    assert_eq!(code, 200);
    let active_list = active_after["chats"].as_array().unwrap();
    assert_eq!(active_list.len(), 1);
    assert_eq!(active_list[0]["id"], chat_a);
    assert_eq!(active_list[0]["messageCount"], 4);

    // Chat B stays safely in Trash until restored or purged.
    let (_, trash_after) = api_call(&state, "GET", "/api/trash", None).await;
    let remaining = trash_after["items"].as_array().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["id"], chat_b);

    state.shutdown().await;
}

#[tokio::test]
async fn individual_permanent_delete_purges_only_target_chat_and_preserves_sync_tombstone() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(isolated_config(dir.path())).await.unwrap();
    state.runner.stop();

    let (chat_keep, _) = seed_chat_with_turns(&state.store, "Manter", 2).await;
    let (chat_purge, _) = seed_chat_with_turns(&state.store, "ApagarUnico", 3).await;

    // Add a manual memory with memory_knowledge on the chat that will be permanently deleted
    // to verify zero orphan rows survive after bulk purge_conversation_rows.
    state
        .store
        .call(Request::AddMemory {
            conv_id: chat_purge.clone(),
            value: json!({
                "kind": "SECRET",
                "subject": "ApagarUnico",
                "content": "Segredo que precisa desaparecer da tabela memory_knowledge.",
                "visibility": "private",
                "knowledge": [{"who": "Alex", "state": "knows", "via": "witnessed"}]
            }),
        })
        .await
        .unwrap();

    // Soft-delete both chats.
    assert_eq!(api_call(&state, "DELETE", &format!("/api/chats/{chat_keep}"), None).await.0, 200);
    assert_eq!(api_call(&state, "DELETE", &format!("/api/chats/{chat_purge}"), None).await.0, 200);

    // Permanently delete ONLY chat_purge via POST /api/trash/purge.
    let (code, purged) = api_call(
        &state,
        "POST",
        "/api/trash/purge",
        Some(json!({"type": "conversation", "id": chat_purge})),
    )
    .await;
    assert_eq!(code, 200);
    assert_eq!(purged["ok"], true);
    assert_eq!(purged["conversations"], 1);

    // Trash now has ONLY chat_keep.
    let (_, trash) = api_call(&state, "GET", "/api/trash", None).await;
    let items = trash["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], chat_keep);

    // Purged chat cannot be restored (404) and carries a sync tombstone (purged=true).
    let (code, _) = api_call(
        &state,
        "POST",
        "/api/trash/restore",
        Some(json!({"type": "conversation", "id": chat_purge})),
    )
    .await;
    assert_eq!(code, 404);

    let sync = state.store.call(Request::SyncStatus(json!({}))).await.unwrap();
    let purged_manifest = sync["manifests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["convId"] == chat_purge)
        .expect("purged conversation must keep its sync tombstone manifest");
    assert_eq!(purged_manifest["purged"], true);

    // Sibling trashed chat can still be restored intact.
    let (code, _) = api_call(
        &state,
        "POST",
        "/api/trash/restore",
        Some(json!({"type": "conversation", "id": chat_keep})),
    )
    .await;
    assert_eq!(code, 200);
    let (_, active) = api_call(&state, "GET", "/api/chats?archived=0&q=", None).await;
    assert_eq!(active["chats"].as_array().unwrap().len(), 1);
    assert_eq!(active["chats"][0]["id"], chat_keep);

    state.shutdown().await;

    // Inspect SQLite directly to guarantee zero orphaned rows from chat_purge.
    let db = rusqlite::Connection::open(dir.path().join("modularchat.db")).unwrap();
    for (table, col) in [
        ("conversations", "id"),
        ("interactions", "conv_id"),
        ("memories", "conv_id"),
        ("text_chunks", "conv_id"),
        ("search_fts", "conv_id"),
    ] {
        let count: i64 = db
            .query_row(
                &format!("SELECT count(*) FROM {table} WHERE {col}=?"),
                [&chat_purge],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 0, "expected 0 orphan rows in {table} for purged chat");
    }
    let orphan_mk: i64 = db
        .query_row(
            "SELECT count(*) FROM memory_knowledge WHERE memory_id NOT IN (SELECT id FROM memories)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(orphan_mk, 0, "memory_knowledge must have no orphaned rows");
    let tomb: i64 = db
        .query_row(
            "SELECT count(*) FROM sync_tombstones WHERE conv_id=?",
            [&chat_purge],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tomb, 1, "sync_tombstones must preserve the purged chat tombstone");
}

#[tokio::test]
async fn empty_trash_purges_many_chats_and_deleted_batches_cleanly_and_fast() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(isolated_config(dir.path())).await.unwrap();
    state.runner.stop();

    // Seed 10 chats with 12 turns each (120 interactions / 240 messages) and soft-delete all 10.
    let mut trashed_ids = Vec::new();
    for idx in 0..10 {
        let (cid, _) = seed_chat_with_turns(&state.store, &format!("LoteLixeira{idx}"), 12).await;
        assert_eq!(api_call(&state, "DELETE", &format!("/api/chats/{cid}"), None).await.0, 200);
        trashed_ids.push(cid);
    }

    // Seed an active chat, delete 10 of its 14 turns, and keep 4 active turns.
    let (active_id, active_interactions) = seed_chat_with_turns(&state.store, "ChatAtivo", 14).await;
    for iid in active_interactions.iter().take(10) {
        assert_eq!(
            api_call(&state, "DELETE", &format!("/api/chats/{active_id}/messages/{iid}"), None).await.0,
            200
        );
    }

    // Empty all trash in one request and assert speed + correctness.
    let started = Instant::now();
    let (code, res) = api_call(&state, "POST", "/api/trash/purge", Some(json!({"all": true}))).await;
    let elapsed = started.elapsed();

    assert_eq!(code, 200);
    assert_eq!(res["ok"], true);
    assert_eq!(res["conversations"], 10);
    assert_eq!(res["interactions"], 10);
    assert!(
        elapsed.as_secs_f64() < 5.0,
        "empty trash took too long: {:.2}s",
        elapsed.as_secs_f64()
    );

    // Trash must be empty now.
    let (_, trash) = api_call(&state, "GET", "/api/trash", None).await;
    assert_eq!(trash["items"].as_array().unwrap().len(), 0);

    // Active chat must remain intact with its 4 surviving turns (8 messages) still linked and searchable.
    let (code, conv) = api_call(&state, "GET", &format!("/api/chats/{active_id}"), None).await;
    assert_eq!(code, 200);
    assert_eq!(conv["history"].as_array().unwrap().len(), 8);

    // All 10 purged conversations must carry sync tombstones.
    let sync = state.store.call(Request::SyncStatus(json!({}))).await.unwrap();
    let manifests = sync["manifests"].as_array().unwrap();
    for cid in &trashed_ids {
        let m = manifests.iter().find(|row| row["convId"] == *cid).unwrap();
        assert_eq!(m["purged"], true, "missing purged tombstone for {cid}");
    }

    state.shutdown().await;
}
