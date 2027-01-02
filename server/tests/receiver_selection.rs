mod common;

use common::*;
use serde_json::json;
use voiceinput_protocol::msg::{PowerSource, SelectMode, SelectTargetPayload};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn puck_receiver_selection_and_devices_api() {
    let server = spawn_mock(|_| {}, text_only_script("hello")).await;
    let a = valid_uuid();
    let b = valid_uuid();

    let mut ca = WsClient::connect_client(&server).await;
    ca.send_env("hello", None, &client_hello(&a, "Mac A", "mac", true))
        .await;
    let hoka = ca.wait_type("hello_ok", 2000).await.expect("hello_ok A");
    assert_eq!(hoka.payload["devices"].as_array().unwrap().len(), 1);
    assert!(hoka.payload["revision"].as_u64().is_some());

    let mut cb = WsClient::connect_client(&server).await;
    cb.send_env("hello", None, &client_hello(&b, "Mac B", "mac", false))
        .await;
    let _ = cb.wait_type("hello_ok", 2000).await.expect("hello_ok B");

    let mut puck = WsClient::connect_puck(&server).await;
    puck.send_env(
        "hello",
        None,
        &puck_hello("puck-01", "mac", PowerSource::Usb, Some(true)),
    )
    .await;
    let hp = puck.wait_type("hello_ok", 2000).await.expect("puck hello_ok");
    assert_eq!(hp.payload["devices"].as_array().unwrap().len(), 2);
    assert!(hp.payload.get("selected_client_id").is_some());
    let _ = puck.drain(200).await;

    // explicit select to B
    puck.send_env(
        "select_target",
        None,
        &SelectTargetPayload {
            mode: SelectMode::Explicit,
            target_client_id: Some(b.clone()),
            source: Some("puck_touch".into()),
        },
    )
    .await;
    let got = puck
        .collect_until(2000, |e| {
            e.typ == "devices.list" && e.payload["selected_client_id"] == json!(b)
        })
        .await;
    let dl = got
        .iter()
        .rev()
        .find(|e| e.typ == "devices.list")
        .cloned()
        .expect("devices.list after select");
    assert_eq!(dl.payload["selected_client_id"], json!(b));
    assert!(dl.payload["revision"].as_u64().unwrap() >= 2);
    let devices = dl.payload["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 2);
    assert!(devices.iter().all(|d| d.get("selected").is_none()));

    // puck self/auto rejected
    puck.send_env(
        "select_target",
        None,
        &SelectTargetPayload {
            mode: SelectMode::SelfTarget,
            target_client_id: None,
            source: Some("puck_touch".into()),
        },
    )
    .await;
    let err = puck.wait_type("error", 1000).await.expect("error mode");
    assert_eq!(err.payload["code"], json!("bad_message"));

    // unknown client -> unknown_client error
    puck.send_env(
        "select_target",
        None,
        &SelectTargetPayload {
            mode: SelectMode::Explicit,
            target_client_id: Some(valid_uuid()),
            source: Some("puck_touch".into()),
        },
    )
    .await;
    let err = puck.wait_type("error", 1000).await.expect("error unknown");
    assert_eq!(err.payload["code"], json!("unknown_client"));

    // HTTP devices list
    let (st, body) = http_get(&server.base, "/api/v1/devices", Some(CLIENT_TOKEN)).await;
    assert_eq!(st, 200);
    assert_eq!(body["devices"].as_array().unwrap().len(), 2);

    // delete unknown client -> 404 unknown_client
    let http = reqwest::Client::new();
    let resp = http
        .delete(format!("{}/api/v1/clients/{}", server.base, valid_uuid()))
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 404);
    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["error"]["code"], json!("unknown_client"));

    // delete B -> 204, list shrinks, puck selection cleared
    let resp = http
        .delete(format!("{}/api/v1/clients/{b}", server.base))
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 204);
    let got = puck
        .collect_until(2000, |e| {
            e.typ == "devices.list" && e.payload["devices"].as_array().map(|a| a.len() == 1).unwrap_or(false)
        })
        .await;
    let dl = got
        .iter()
        .rev()
        .find(|e| e.typ == "devices.list")
        .cloned()
        .expect("devices.list after delete");
    assert_eq!(dl.payload["devices"].as_array().unwrap().len(), 1);
    assert!(dl.payload["selected_client_id"].is_null());
    let (_, body) = http_get(&server.base, "/api/v1/devices", Some(CLIENT_TOKEN)).await;
    assert_eq!(body["devices"].as_array().unwrap().len(), 1);

    ca.close().await;
    cb.close().await;
    puck.close().await;
    server.stop().await;
}
