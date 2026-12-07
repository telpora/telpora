mod common;

use axum::Router;
use axum::extract::ws::{Message as AxumMsg, WebSocketUpgrade};
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use telpora_protocol::{Edition, Grant, Limits, Route, RouteKind, RouteRequest};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use uuid::Uuid;

#[tokio::test]
async fn proxies_bidirectional_websocket_101_and_supports_force_disconnect() {
    let upstream = common::spawn_router(Router::new().route(
        "/ws",
        get(|ws: WebSocketUpgrade| async move {
            ws.on_upgrade(|mut socket| async move {
                while let Some(Ok(msg)) = socket.recv().await {
                    if let AxumMsg::Text(txt) = msg {
                        let _ = socket
                            .send(AxumMsg::Text(format!("ws-echo:{txt}").into()))
                            .await;
                    }
                }
            })
        }),
    ))
    .await;

    let session_id = Uuid::new_v4();
    let grant = Grant {
        session_id,
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_ws_test_token_0123456789".into(),
        grace_hold_secs: 0,
        routes: vec![Route {
            id: "rt_ws".into(),
            kind: RouteKind::Http,
            host: Some("ws.example.test".into()),
            region: None,
            port: None,
            target: upstream.to_string(),
            policy: None,
            extra: None,
        }],
        limits: Limits::default(),
        update_notice: None,
        extra: None,
    };

    let client = common::MockClient::new("tlp_srv_ws", grant);
    let (edge_addr, pool, _proxy) = common::spawn_edge(client).await;

    let (_granted, _cancel) = common::connect_client(
        edge_addr,
        "tlp_srv_ws",
        upstream,
        vec![RouteRequest {
            id: "rt_ws".into(),
            kind: RouteKind::Http,
            subdomain: Some("ws".into()),
            domain: None,
            port: None,
            target: upstream.to_string(),
            policy: None,
            extra: None,
        }],
        None,
    )
    .await
    .unwrap();

    // Connect a visitor WebSocket client to the edge with Host: ws.example.test.
    let mut ws_req = format!("ws://{edge_addr}/ws")
        .into_client_request()
        .unwrap();
    ws_req
        .headers_mut()
        .insert("host", "ws.example.test".parse().unwrap());
    let (mut visitor_ws, resp) = tokio_tungstenite::connect_async(ws_req).await.unwrap();
    assert_eq!(resp.status(), 101);

    visitor_ws
        .send(Message::Text("ping-telpora".into()))
        .await
        .unwrap();
    let reply = visitor_ws.next().await.unwrap().unwrap();
    assert_eq!(reply, Message::Text("ws-echo:ping-telpora".into()));

    // Force-disconnect via Pool cancellation immediately removes route & terminates session.
    assert!(pool.force_disconnect(session_id).await.is_some());
    assert_eq!(pool.active_count().await, 0);
    assert!(pool.resolve_http("ws.example.test").await.is_none());
}
