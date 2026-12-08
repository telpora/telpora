use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::extract::State;
use axum::routing::post;
use telpora_cli::embed::inspector_router;
use telpora_client::inspector::{CapturedExchange, Inspector};
use telpora_client::tunnel::{ReconnectPolicy, TunnelConfig, connect};
use telpora_edge::{Client, DefaultFallback, Error as EdgeError, Memory, Pool, Proxy};
use telpora_protocol::{
    AuthRequest, CONNECT_PATH, CloseReport, Edition, Grant, Limits, Reject, RejectCode, Route,
    RouteKind, RouteRequest, UsageFlush, UsageFlushResponse,
};
use tokio::net::TcpListener;
use uuid::Uuid;

struct MockEdgeControl {
    expected_token: String,
    grant: Grant,
}

#[async_trait]
impl Client for MockEdgeControl {
    async fn authenticate(&self, req: AuthRequest) -> Result<Result<Grant, Reject>, EdgeError> {
        if req.token != self.expected_token {
            return Ok(Err(Reject {
                code: RejectCode::Unauthorized,
                message: "invalid token".into(),
                retry_after_secs: None,
            }));
        }
        Ok(Ok(self.grant.clone()))
    }

    async fn close(&self, _report: CloseReport) -> Result<(), EdgeError> {
        Ok(())
    }

    async fn flush(&self, _batch: UsageFlush) -> Result<UsageFlushResponse, EdgeError> {
        Ok(UsageFlushResponse::default())
    }

    async fn can_issue_tls(&self, _domain: &str) -> Result<bool, EdgeError> {
        Ok(true)
    }
}

#[tokio::test]
async fn cli_e2e_tunnel_with_embedded_inspector_spa_capture_and_replay() {
    // 1. Start real local upstream server counting deliveries.
    let hits = Arc::new(AtomicU32::new(0));
    let upstream_app = Router::new()
        .route(
            "/webhooks/stripe",
            post(
                |State(hits): State<Arc<AtomicU32>>, body: String| async move {
                    let n = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    format!("delivered#{n}:{body}")
                },
            ),
        )
        .with_state(Arc::clone(&hits));
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(upstream_listener, upstream_app).await;
    });

    // 2. Start real embedded Inspector SPA + JSON API server.
    let inspector = Inspector::new(64);
    let mut rx = inspector.subscribe();
    let insp_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let insp_addr = insp_listener.local_addr().unwrap();
    let insp_app = inspector_router(&inspector, Some(format!("http://{upstream_addr}")));
    tokio::spawn(async move {
        let _ = axum::serve(insp_listener, insp_app).await;
    });

    let http = reqwest::Client::new();

    // Verify embedded `@telpora/inspector` Preact SPA is served at `/`.
    let spa_resp = http
        .get(format!("http://{insp_addr}/"))
        .send()
        .await
        .unwrap();
    assert_eq!(spa_resp.status(), 200);
    let ct = spa_resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    assert!(ct.contains("text/html"), "expected text/html, got {ct}");
    let spa_html = spa_resp.text().await.unwrap();
    assert!(spa_html.contains("<!doctype html>") || spa_html.contains("<!DOCTYPE html>"));

    // 3. Start real `telpora-edge` Proxy.
    let grant = Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_cli_e2e".into(),
        grace_hold_secs: 15,
        routes: vec![Route {
            id: "rt_cli".into(),
            kind: RouteKind::Http,
            host: Some("cli-e2e.local.test".into()),
            region: None,
            port: None,
            target: upstream_addr.to_string(),
            policy: None,
            extra: None,
        }],
        limits: Limits::default(),
        update_notice: None,
        extra: None,
    };
    let ctrl = Arc::new(MockEdgeControl {
        expected_token: "tlp_srv_cli_e2e".into(),
        grant: grant.clone(),
    });
    let pool = Pool::new("cli-test-edge", Arc::new(Memory::new()));
    let proxy = Proxy::new(pool, ctrl, Arc::new(DefaultFallback));

    let edge_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let edge_addr = edge_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(
            edge_listener,
            proxy
                .into_router()
                .into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });

    // 4. Connect tunnel with attached Inspector.
    let handle = connect(TunnelConfig {
        edge_ws_url: format!("ws://{edge_addr}{CONNECT_PATH}"),
        token: "tlp_srv_cli_e2e".into(),
        token_provider: None,
        workspace_id: None,
        client_version: "0.1.0".into(),
        requested_region: None,
        routes: vec![RouteRequest {
            id: "rt_cli".into(),
            kind: RouteKind::Http,
            subdomain: Some("cli-e2e".into()),
            domain: Some("local.test".into()),
            port: None,
            target: upstream_addr.to_string(),
            policy: None,
            extra: None,
        }],
        reconnect: ReconnectPolicy::default(),
        inspector: Some(inspector.clone()),
    })
    .await
    .unwrap();

    // 5. Send real visitor webhook through edge -> tunnel -> local upstream.
    let payload = r#"{"id":"evt_cli_1","type":"invoice.payment_succeeded"}"#;
    let resp = http
        .post(format!("http://{edge_addr}/webhooks/stripe"))
        .header("Host", "cli-e2e.local.test")
        .header("Stripe-Signature", "t=123,v1=sig")
        .header("Content-Type", "application/json")
        .body(payload)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.text().await.unwrap(), format!("delivered#1:{payload}"));

    let captured = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        captured.decoded_webhook.as_ref().unwrap().provider,
        "stripe"
    );

    // 6. Query `/_inspector/api/requests`, replay via `/_inspector/api/requests/{id}/replay`,
    //    and clear via `DELETE /_inspector/api/requests` (matching `@telpora/inspector` SPA).
    let list: Vec<CapturedExchange> = http
        .get(format!("http://{insp_addr}/_inspector/api/requests"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list.len(), 1);
    let captured_id = list[0].id;

    let replayed: CapturedExchange = http
        .post(format!(
            "http://{insp_addr}/_inspector/api/requests/{captured_id}/replay"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(replayed.status, 200);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(
        String::from_utf8_lossy(&replayed.response_body),
        format!("delivered#2:{payload}")
    );

    let del = http
        .delete(format!("http://{insp_addr}/_inspector/api/requests"))
        .send()
        .await
        .unwrap();
    assert_eq!(del.status(), 204);
    assert!(inspector.list().is_empty());

    handle.shutdown();
}
