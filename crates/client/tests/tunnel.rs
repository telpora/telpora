use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::routing::post;
use telpora_client::detect::detect_ports;
use telpora_client::inspector::Inspector;
use telpora_client::tunnel::{ReconnectPolicy, TunnelConfig, TunnelEvent, connect};
use telpora_edge::{Client, DefaultFallback, Error as EdgeError, Memory, Pool, Proxy};
use telpora_protocol::{
    AuthRequest, CONNECT_PATH, CloseReport, Edition, Grant, Limits, Reject, RejectCode, Route,
    RouteKind, RouteRequest, UsageFlush, UsageFlushResponse,
};
use tokio::net::TcpListener;
use uuid::Uuid;

struct TestControlClient {
    expected_token: String,
    grant: Grant,
}

#[async_trait]
impl Client for TestControlClient {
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
async fn real_wss_yamux_tunnel_forwards_http_and_captures_in_inspector() {
    // 1. Start a real local upstream HTTP server.
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    let upstream_app = Router::new().route(
        "/webhooks/stripe",
        post(|body: String| async move { format!("echo:{body}") }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(upstream_listener, upstream_app).await;
    });

    // Verify dev-server auto-detection finds our bound upstream port.
    let detected = detect_ports(&[upstream_addr.port()], Duration::from_millis(200)).await;
    assert_eq!(detected.len(), 1);
    assert_eq!(detected[0].port, upstream_addr.port());

    // 2. Start a real `telpora-edge` Proxy.
    let grant = Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_test_secret_token".into(),
        grace_hold_secs: 15,
        routes: vec![Route {
            id: "rt_http".into(),
            kind: RouteKind::Http,
            host: Some("demo.local.test".into()),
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

    let ctrl = Arc::new(TestControlClient {
        expected_token: "tlp_srv_test_123".into(),
        grant: grant.clone(),
    });
    let pool = Pool::new("test-edge", Arc::new(Memory::new()));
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

    // Query-string token URL is rejected by client before even connecting.
    let bad_cfg = TunnelConfig {
        edge_ws_url: format!("ws://{edge_addr}{CONNECT_PATH}?token=tlp_srv_leak"),
        token: "tlp_srv_test_123".into(),
        token_provider: None,
        workspace_id: None,
        client_version: "0.1.0".into(),
        requested_region: None,
        routes: vec![],
        reconnect: ReconnectPolicy {
            enabled: false,
            ..ReconnectPolicy::default()
        },
        inspector: None,
    };
    assert!(connect(bad_cfg).await.is_err());

    // 3. Connect real `telpora_client::tunnel::connect` with attached Inspector.
    let inspector = Inspector::new(32);
    let mut captured_rx = inspector.subscribe();

    let handle = connect(TunnelConfig {
        edge_ws_url: format!("ws://{edge_addr}{CONNECT_PATH}"),
        token: "tlp_srv_test_123".into(),
        token_provider: None,
        workspace_id: None,
        client_version: "0.1.0".into(),
        requested_region: None,
        routes: vec![RouteRequest {
            id: "rt_http".into(),
            kind: RouteKind::Http,
            subdomain: Some("demo".into()),
            domain: Some("local.test".into()),
            port: None,
            target: upstream_addr.to_string(),
            policy: None,
            extra: None,
        }],
        reconnect: ReconnectPolicy {
            enabled: true,
            initial_backoff: Duration::from_millis(50),
            max_backoff: Duration::from_millis(200),
            max_attempts: Some(3),
        },
        inspector: Some(inspector.clone()),
    })
    .await
    .unwrap();

    assert_eq!(handle.current_grant().unwrap().session_id, grant.session_id);

    // 4. Send a real visitor HTTP webhook through `telpora-edge` -> Yamux -> `telpora-client` -> local upstream!
    let http = reqwest::Client::new();
    let payload = r#"{"id":"evt_live_1","type":"checkout.session.completed"}"#;
    let resp = http
        .post(format!("http://{edge_addr}/webhooks/stripe"))
        .header("Host", "demo.local.test")
        .header("Stripe-Signature", "t=999,v1=deadbeef")
        .header("Content-Type", "application/json")
        .body(payload)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert_eq!(body, format!("echo:{payload}"));

    // 5. Verify live HTTP capture + automatic Stripe webhook decoding in Inspector!
    let captured = tokio::time::timeout(Duration::from_secs(2), captured_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(captured.method, "POST");
    assert_eq!(captured.path, "/webhooks/stripe");
    assert_eq!(captured.status, 200);
    assert_eq!(captured.route_id, "rt_http");
    let decoded = captured.decoded_webhook.as_ref().unwrap();
    assert_eq!(decoded.provider, "stripe");
    assert_eq!(
        decoded.event_type.as_deref(),
        Some("checkout.session.completed")
    );

    // 6. Verify AI hygiene on the captured exchange strips Stripe-Signature.
    let ai_view = captured.for_ai();
    assert!(
        ai_view
            .request_headers
            .iter()
            .all(|(k, _)| !k.eq_ignore_ascii_case("stripe-signature"))
    );

    // 7. Graceful shutdown.
    handle.shutdown();
    assert!(handle.is_closed());
}

#[tokio::test]
async fn force_disconnect_delivers_shutdown_reason_and_never_auto_reconnects() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingControlClient {
        grant: Grant,
        auth_calls: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl Client for CountingControlClient {
        async fn authenticate(
            &self,
            _req: AuthRequest,
        ) -> Result<Result<Grant, Reject>, EdgeError> {
            self.auth_calls.fetch_add(1, Ordering::SeqCst);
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

    let auth_calls = Arc::new(AtomicUsize::new(0));
    let grant = Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_force_disconnect_test".into(),
        grace_hold_secs: 15,
        routes: vec![Route {
            id: "rt_http".into(),
            kind: RouteKind::Http,
            host: Some("kick.local.test".into()),
            port: None,
            target: "127.0.0.1:9999".into(),
            region: None,
            policy: None,
            extra: None,
        }],
        limits: Limits::default(),
        update_notice: None,
        extra: None,
    };

    let store = Arc::new(Memory::new());
    let pool = Pool::new("edge-test", store);
    let client = Arc::new(CountingControlClient {
        grant: grant.clone(),
        auth_calls: Arc::clone(&auth_calls),
    });
    let proxy = Proxy::new(pool.clone(), client, Arc::new(DefaultFallback));

    let edge_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let edge_addr: SocketAddr = edge_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(edge_listener, proxy.into_router()).await;
    });

    let handle = connect(TunnelConfig {
        edge_ws_url: format!("ws://{edge_addr}{CONNECT_PATH}"),
        token: "tlp_srv_test_123".into(),
        token_provider: None,
        workspace_id: None,
        client_version: "0.1.0".into(),
        requested_region: None,
        routes: vec![RouteRequest {
            id: "rt_http".into(),
            kind: RouteKind::Http,
            subdomain: Some("kick".into()),
            domain: Some("local.test".into()),
            port: None,
            target: "127.0.0.1:9999".into(),
            policy: None,
            extra: None,
        }],
        reconnect: ReconnectPolicy {
            enabled: true,
            initial_backoff: Duration::from_millis(20),
            max_backoff: Duration::from_millis(50),
            max_attempts: Some(5),
        },
        inspector: None,
    })
    .await
    .unwrap();

    let mut events = handle.subscribe();
    assert_eq!(auth_calls.load(Ordering::SeqCst), 1);

    // Server-side force disconnect with explicit reason.
    pool.force_disconnect_with_reason(grant.session_id, "admin_force_disconnect")
        .await;

    // Client must receive TunnelEvent::Shutdown with the exact reason.
    let shutdown_reason = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match events.recv().await {
                Ok(TunnelEvent::Shutdown(reason)) => return reason,
                Ok(TunnelEvent::Reconnecting { .. }) => {
                    panic!("client must NOT enter reconnect loop after force_disconnect")
                }
                Ok(_) => {}
                Err(err) => panic!("event stream ended before Shutdown: {err}"),
            }
        }
    })
    .await
    .expect("timed out waiting for TunnelEvent::Shutdown");

    assert_eq!(shutdown_reason, "admin_force_disconnect");

    // Ensure zero auto-reconnect attempts occur past several reconnect backoffs (fail fast on any event).
    let unexpected = tokio::time::timeout(Duration::from_millis(250), events.recv()).await;
    if let Ok(Ok(TunnelEvent::Reconnecting { .. })) = unexpected {
        panic!("client must NOT enter reconnect loop after force_disconnect");
    }
    assert_eq!(
        auth_calls.load(Ordering::SeqCst),
        1,
        "client must not re-authenticate after server-initiated force_disconnect"
    );
}
