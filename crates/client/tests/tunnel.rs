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

#[tokio::test]
async fn offline_webhook_inbox_captures_and_decodes_when_local_server_down_and_tunnel_connected() {
    use axum::body::Body;
    use axum::http::{HeaderMap, Method, Request, Response, StatusCode};
    use http_body_util::BodyExt;
    use telpora_client::decoder::DecoderRegistry;
    use telpora_edge::{Fallback, OfflineReason};
    use tokio::sync::Mutex;

    #[derive(Debug, Clone)]
    struct StoredWebhook {
        host: String,
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    struct InboxCapturingFallback {
        inbox: Arc<Mutex<Vec<StoredWebhook>>>,
    }

    #[async_trait]
    impl Fallback for InboxCapturingFallback {
        async fn handle(
            &self,
            host: &str,
            req: Request<Body>,
            _reason: OfflineReason,
        ) -> Response<Body> {
            let method = req.method().as_str().to_owned();
            let path = req.uri().path().to_owned();
            let headers: Vec<(String, String)> = req
                .headers()
                .iter()
                .filter_map(|(k, v)| {
                    v.to_str()
                        .ok()
                        .map(|val| (k.as_str().to_owned(), val.to_owned()))
                })
                .collect();
            let body = req.into_body().collect().await.unwrap().to_bytes().to_vec();
            self.inbox.lock().await.push(StoredWebhook {
                host: host.to_owned(),
                method,
                path,
                headers,
                body,
            });
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "application/json")
                .header("x-telpora-inbox", "captured")
                .body(Body::from(r#"{"status":"captured","inbox":true}"#))
                .unwrap()
        }

        async fn upstream_down_buffer_limit(
            &self,
            host: &str,
            method: &Method,
            headers: &HeaderMap,
        ) -> Option<usize> {
            if host == "hooks.tlpr.cc"
                && matches!(
                    *method,
                    Method::POST | Method::PUT | Method::PATCH | Method::DELETE
                )
                && !headers.contains_key("x-telpora-replay")
            {
                Some(1024 * 1024)
            } else {
                None
            }
        }
    }

    // Step 1: Custom decoder (header_match = "x-demo-event", event_json_path = "type").
    let mut decoders = DecoderRegistry::with_builtins();
    decoders
        .load_toml_str(
            r#"
name = "demo"
display_name = "Demo"
category = "webhook"
header_match = "x-demo-event"
event_json_path = "type"
"#,
        )
        .unwrap();
    let inspector = Inspector::with_decoders(64, decoders);

    // Step 2 & 3: Start local server on an ephemeral port (like :3000) with graceful shutdown.
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let upstream_app = Router::new().route(
        "/echo",
        post(|body: String| async move { format!("ok:{body}") }),
    );
    let upstream_handle = tokio::spawn(async move {
        let _ = axum::serve(upstream_listener, upstream_app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            })
            .await;
    });

    // Start real `telpora-edge` Proxy with InboxCapturingFallback on reserved subdomain `hooks.tlpr.cc`.
    let grant = Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Cloud,
        workspace_id: Some(Uuid::new_v4()),
        reconnect_token: "rc_hooks_test".into(),
        grace_hold_secs: 15,
        routes: vec![Route {
            id: "rt_hooks".into(),
            kind: RouteKind::Http,
            host: Some("hooks.tlpr.cc".into()),
            region: Some("eu-central".into()),
            port: None,
            target: upstream_addr.to_string(),
            policy: None,
            extra: None,
        }],
        limits: Limits::default(),
        update_notice: None,
        extra: None,
    };

    let inbox = Arc::new(Mutex::new(Vec::new()));
    let ctrl = Arc::new(TestControlClient {
        expected_token: "tlp_usr_hooks_test".into(),
        grant: grant.clone(),
    });
    let pool = Pool::new("edge-eu-01", Arc::new(Memory::new()));
    let fallback = Arc::new(InboxCapturingFallback {
        inbox: Arc::clone(&inbox),
    });
    let proxy = Proxy::new(pool, ctrl, fallback);
    let edge_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let edge_addr: SocketAddr = edge_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(edge_listener, proxy.into_router()).await;
    });

    // Connect real WSS+Yamux tunnel (kept ON through steps 3 -> 7).
    let handle = connect(TunnelConfig {
        edge_ws_url: format!("ws://{edge_addr}{CONNECT_PATH}"),
        token: "tlp_usr_hooks_test".into(),
        token_provider: None,
        workspace_id: None,
        client_version: "0.9.3".into(),
        requested_region: Some("eu-central".into()),
        routes: vec![RouteRequest {
            id: "rt_hooks".into(),
            kind: RouteKind::Http,
            subdomain: Some("hooks".into()),
            domain: Some("tlpr.cc".into()),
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

    let http = reqwest::Client::new();
    let payload = r#"{"type":"demo.created","id":"evt_1"}"#;

    // Step 4: Online POST -> 200, recorded in Traffic, custom decoder parses `demo.created`.
    let online_resp = http
        .post(format!("http://{edge_addr}/echo"))
        .header("host", "hooks.tlpr.cc")
        .header("content-type", "application/json")
        .header("x-demo-event", "1")
        .body(payload)
        .send()
        .await
        .unwrap();
    assert_eq!(online_resp.status(), 200);
    assert_eq!(online_resp.text().await.unwrap(), format!("ok:{payload}"));
    assert!(inbox.lock().await.is_empty());

    let entries_online = inspector.list();
    assert_eq!(entries_online.len(), 1);
    assert_eq!(entries_online[0].status, 200);
    assert_eq!(
        entries_online[0]
            .decoded_webhook
            .as_ref()
            .and_then(|d| d.event_type.as_deref()),
        Some("demo.created")
    );

    // Step 5: Stop local server while keeping tunnel ON!
    let _ = shutdown_tx.send(());
    let _ = upstream_handle.await;

    // Step 6: Same POST while local server is down -> Always-200 inbox capture, NOT bare 502,
    // AND recorded in Traffic with custom decoder parsed!
    let offline_resp = http
        .post(format!("http://{edge_addr}/echo"))
        .header("host", "hooks.tlpr.cc")
        .header("content-type", "application/json")
        .header("x-demo-event", "1")
        .body(payload)
        .send()
        .await
        .unwrap();
    assert_eq!(offline_resp.status(), 200);
    assert_eq!(
        offline_resp
            .headers()
            .get("x-telpora-inbox")
            .and_then(|v| v.to_str().ok()),
        Some("captured")
    );
    assert_eq!(
        offline_resp.text().await.unwrap(),
        r#"{"status":"captured","inbox":true}"#
    );

    // Inbox has the captured webhook with intact headers and body.
    let stored = inbox.lock().await.clone();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].host, "hooks.tlpr.cc");
    assert_eq!(stored[0].method, "POST");
    assert_eq!(stored[0].path, "/echo");
    assert_eq!(stored[0].body, payload.as_bytes());
    assert!(
        stored[0]
            .headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("x-demo-event") && v == "1")
    );

    // Traffic ALSO recorded the request AND custom decoder parsed `demo.created`!
    let entries_offline = inspector.list();
    assert_eq!(entries_offline.len(), 2);
    assert_eq!(entries_offline[0].status, 502);
    assert_eq!(entries_offline[0].path, "/echo");
    assert_eq!(
        entries_offline[0]
            .decoded_webhook
            .as_ref()
            .and_then(|d| d.event_type.as_deref()),
        Some("demo.created")
    );

    // Step 7: Restart local server on the same port and replay the stored webhook!
    let restarted_listener = TcpListener::bind(upstream_addr).await.unwrap();
    let restarted_app = Router::new().route(
        "/echo",
        post(|body: String| async move { format!("replayed:{body}") }),
    );
    let restarted_handle = tokio::spawn(async move {
        let _ = axum::serve(restarted_listener, restarted_app).await;
    });

    let replay_resp = http
        .post(format!("http://{edge_addr}{}", stored[0].path))
        .header("host", &stored[0].host)
        .header("content-type", "application/json")
        .header("x-demo-event", "1")
        .header("x-telpora-replay", "1")
        .body(stored[0].body.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(replay_resp.status(), 200);
    assert_eq!(
        replay_resp.text().await.unwrap(),
        format!("replayed:{payload}")
    );
    assert_eq!(inbox.lock().await.len(), 1, "replay must not re-capture");

    let entries_replayed = inspector.list();
    assert_eq!(entries_replayed.len(), 3);
    assert_eq!(entries_replayed[0].status, 200);
    assert_eq!(
        entries_replayed[0]
            .decoded_webhook
            .as_ref()
            .and_then(|d| d.event_type.as_deref()),
        Some("demo.created")
    );

    restarted_handle.abort();
    handle.shutdown();
}
