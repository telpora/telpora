mod common;

use std::convert::Infallible;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::response::sse::{Event, Sse};
use axum::routing::get;
use futures_util::stream;
use http_body_util::BodyExt;
use hyper_util::rt::TokioIo;
use telpora_protocol::{Edition, Grant, Limits, Route, RouteKind, RouteRequest};
use tokio::net::TcpStream;
use tokio::sync::Notify;
use uuid::Uuid;

#[tokio::test]
async fn streams_sse_chunks_immediately_with_zero_buffering() {
    let gate = Arc::new(Notify::new());
    let gate_clone = Arc::clone(&gate);

    let upstream = common::spawn_router(Router::new().route(
        "/events",
        get(move || {
            let gate = Arc::clone(&gate_clone);
            async move {
                let s = stream::unfold(0u8, move |step| {
                    let gate = Arc::clone(&gate);
                    async move {
                        match step {
                            0 => Some((Ok::<Event, Infallible>(Event::default().data("first")), 1)),
                            1 => {
                                // Block event 2 until visitor proves it already received event 1!
                                gate.notified().await;
                                Some((Ok(Event::default().data("second")), 2))
                            }
                            _ => None,
                        }
                    }
                });
                Sse::new(s)
            }
        }),
    ))
    .await;

    let grant = Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_sse_test_token_0123456789".into(),
        grace_hold_secs: 0,
        routes: vec![Route {
            id: "rt_sse".into(),
            kind: RouteKind::Http,
            host: Some("sse.example.test".into()),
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

    let client = common::MockClient::new("tlp_srv_sse", grant);
    let (edge_addr, _pool, _proxy) = common::spawn_edge(client).await;

    let (_granted, cancel) = common::connect_client(
        edge_addr,
        "tlp_srv_sse",
        upstream,
        vec![RouteRequest {
            id: "rt_sse".into(),
            kind: RouteKind::Http,
            subdomain: Some("sse".into()),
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

    let io = TokioIo::new(TcpStream::connect(edge_addr).await.unwrap());
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
    tokio::spawn(async move {
        let _ = conn.await;
    });

    let resp = sender
        .send_request(
            Request::builder()
                .uri("/events")
                .header("host", "sse.example.test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/event-stream")
    );

    let mut body = resp.into_body();

    // Must receive "first" BEFORE gate is notified (proves zero buffering!).
    let mut chunk1 = String::new();
    while !chunk1.contains("data: first") {
        let frame = body.frame().await.unwrap().unwrap();
        if let Ok(data) = frame.into_data() {
            chunk1.push_str(&String::from_utf8_lossy(&data));
        }
    }

    // Now release the upstream gate and read "second".
    gate.notify_one();
    let mut chunk2 = String::new();
    while !chunk2.contains("data: second") {
        let frame = body.frame().await.unwrap().unwrap();
        if let Ok(data) = frame.into_data() {
            chunk2.push_str(&String::from_utf8_lossy(&data));
        }
    }

    cancel.cancel();
}
