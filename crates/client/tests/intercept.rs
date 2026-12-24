//! Integration tests for Local Forwarder + Intercept Engine:
//! - Path-prefix routing (`--route /api=...`)
//! - Local Mock rule short-circuiting
//! - Mid-flight Breakpoint pause + header/body mutation + Continue / Respond / Abort
//! - Request/Response Diff, Edit & Replay, 7 Exporters & mandatory AI secret redaction
//! - 16 built-in decoders (including AI/Agent OpenAI, Anthropic, Gemini, MCP, A2A)

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::extract::ws::WebSocketUpgrade;
use axum::http::HeaderMap;
use axum::routing::{get, post};
use futures_util::{SinkExt, StreamExt};
use telpora_client::decoder::DecoderRegistry;
use telpora_client::inspector::breakpoints::{
    BreakpointCondition, BreakpointPhase, BreakpointResolution, BreakpointRule, ConditionOperator,
    ConditionTarget, TimeoutAction, WsDirectionFilter,
};
use telpora_client::inspector::export::export_entry;
use telpora_client::inspector::mocks::MockRule;
use telpora_client::inspector::{Inspector, InspectorEvent};
use telpora_client::tunnel::forwarder::{
    HostHeaderMode, LocalPathRoute, LocalTarget, TunnelRouteTable,
};
use telpora_client::tunnel::{ReconnectPolicy, TunnelConfig, connect_with_routing};
use telpora_edge::{Client, DefaultFallback, Error as EdgeError, Memory, Pool, Proxy};
use telpora_protocol::{
    AuthRequest, CONNECT_PATH, CloseReport, Edition, Grant, Limits, Reject, Route, RouteKind,
    RouteRequest, UsageFlush, UsageFlushResponse,
};
use tokio::net::TcpListener;
use uuid::Uuid;

struct MockControl {
    grant: Grant,
}

#[async_trait]
impl Client for MockControl {
    async fn authenticate(&self, _req: AuthRequest) -> Result<Result<Grant, Reject>, EdgeError> {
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
async fn forwarder_enforces_path_routes_mocks_breakpoints_diff_and_7_exporters() {
    // 1. Two real localhost upstream services: frontend (`/`), backend (`/api/*`).
    let fe_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fe_addr = fe_listener.local_addr().unwrap();
    let fe_app = Router::new().route("/hello", get(|| async { "from-frontend" }));
    tokio::spawn(async move {
        let _ = axum::serve(fe_listener, fe_app).await;
    });

    let api_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_addr = api_listener.local_addr().unwrap();
    let api_app = Router::new().route(
        "/api/orders",
        post(|headers: HeaderMap, body: String| async move {
            let injected = headers
                .get("x-mutated-by-bp")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("none");
            let custom = headers
                .get("x-custom-req")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("none");
            format!("api:bp={injected}:custom={custom}:body={body}")
        }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(api_listener, api_app).await;
    });

    // 2. Real `telpora-edge` Proxy.
    let grant = Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_intercept_test".into(),
        grace_hold_secs: 0,
        routes: vec![Route {
            id: "rt_main".into(),
            kind: RouteKind::Http,
            host: Some("intercept.local.test".into()),
            region: None,
            port: None,
            target: fe_addr.to_string(),
            policy: None,
            extra: None,
        }],
        limits: Limits::default(),
        update_notice: None,
        extra: None,
    };
    let pool = Pool::new("edge-1", Arc::new(Memory::new()));
    let proxy = Proxy::new(
        pool,
        Arc::new(MockControl {
            grant: grant.clone(),
        }),
        Arc::new(DefaultFallback),
    );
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

    // 3. Connect client with local path-prefix routing, custom headers, CORS, and Inspector.
    let inspector = Inspector::new(64);
    let fe_target = Arc::new(
        LocalTarget::parse_with_options(
            &fe_addr.to_string(),
            HostHeaderMode::Rewrite,
            vec![("x-custom-req".into(), "ok".into())],
            vec![("x-custom-resp".into(), "added".into())],
            true,
        )
        .unwrap(),
    );
    let api_target = Arc::new(
        LocalTarget::parse_with_options(
            &api_addr.to_string(),
            HostHeaderMode::Rewrite,
            vec![("x-custom-req".into(), "ok".into())],
            vec![("x-custom-resp".into(), "added".into())],
            true,
        )
        .unwrap(),
    );
    let mut routing = HashMap::new();
    routing.insert(
        "rt_main".into(),
        TunnelRouteTable {
            scope_key: "local:intercept".into(),
            default_target: fe_target,
            path_routes: vec![LocalPathRoute {
                prefix: "/api".into(),
                target: api_target,
            }],
            tunnel_id: "rt_main".into(),
            cwd: None,
            warning_sink: None,
        },
    );

    let handle = connect_with_routing(
        TunnelConfig {
            edge_ws_url: format!("ws://{edge_addr}{CONNECT_PATH}"),
            token: "tlp_srv_intercept".into(),
            token_provider: None,
            workspace_id: None,
            client_version: "0.1.0".into(),
            requested_region: None,
            routes: vec![RouteRequest {
                id: "rt_main".into(),
                kind: RouteKind::Http,
                subdomain: Some("intercept".into()),
                domain: None,
                port: None,
                target: fe_addr.to_string(),
                policy: None,
                extra: None,
            }],
            reconnect: ReconnectPolicy {
                enabled: false,
                ..ReconnectPolicy::default()
            },
            inspector: Some(inspector.clone()),
        },
        routing,
    )
    .await
    .unwrap();

    let http = reqwest::Client::new();

    // 4. Verify `/` hits frontend and receives injected response header & CORS.
    let r1 = http
        .get(format!("http://{edge_addr}/hello"))
        .header("host", "intercept.local.test")
        .header("origin", "https://app.example.com")
        .send()
        .await
        .unwrap();
    assert_eq!(r1.status(), 200);
    assert_eq!(r1.headers().get("x-custom-resp").unwrap(), "added");
    assert_eq!(
        r1.headers().get("access-control-allow-origin").unwrap(),
        "https://app.example.com"
    );
    assert_eq!(r1.text().await.unwrap(), "from-frontend");

    // 5. Verify Local Mock short-circuits upstream.
    inspector.mocks().upsert(MockRule {
        id: "m1".into(),
        name: "Stub status".into(),
        enabled: true,
        scope_key: Some("local:intercept".into()),
        method: Some("GET".into()),
        path_pattern: "/stub/*".into(),
        status: 202,
        headers: vec![("x-stub".into(), "true".into())],
        body: r#"{"stubbed":true}"#.into(),
        delay_ms: 0,
    });
    let r_mock = http
        .get(format!("http://{edge_addr}/stub/123"))
        .header("host", "intercept.local.test")
        .send()
        .await
        .unwrap();
    assert_eq!(r_mock.status(), 202);
    assert_eq!(r_mock.headers().get("x-stub").unwrap(), "true");
    assert_eq!(r_mock.text().await.unwrap(), r#"{"stubbed":true}"#);

    // 6. Verify Mid-Flight Breakpoint pauses `/api/orders`, mutates header & body, and forwards!
    inspector.breakpoints().upsert_rule(BreakpointRule {
        id: "bp1".into(),
        name: "Pause orders".into(),
        enabled: true,
        scope_key: Some("local:intercept".into()),
        method: Some("POST".into()),
        path_pattern: "/api/*".into(),
        ..Default::default()
    });
    let mut evt_rx = inspector.subscribe_events();

    let http_bp = http.clone();
    let req_task = tokio::spawn(async move {
        http_bp
            .post(format!("http://{edge_addr}/api/orders"))
            .header("host", "intercept.local.test")
            .header("authorization", "Bearer tlp_usr_never_leak_me")
            .body("original-body")
            .send()
            .await
            .unwrap()
    });

    // Wait for BreakpointHit push event (zero polling).
    let paused = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(InspectorEvent::BreakpointHit { paused }) = evt_rx.recv().await {
                return *paused;
            }
        }
    })
    .await
    .expect("should receive BreakpointHit event");
    assert_eq!(paused.path, "/api/orders");

    let mut mutated_headers = paused.headers.clone();
    mutated_headers.push(("x-mutated-by-bp".into(), "yes".into()));
    assert!(inspector.breakpoints().resolve(
        &paused.id,
        BreakpointResolution::Continue {
            method: None,
            path: None,
            headers: Some(mutated_headers),
            body: Some(b"mutated-body".to_vec()),
            break_on_response: false,
            delay_ms: None,
        },
    ));

    let bp_resp = req_task.await.unwrap();
    assert_eq!(bp_resp.status(), 200);
    assert_eq!(
        bp_resp.text().await.unwrap(),
        "api:bp=yes:custom=ok:body=mutated-body"
    );

    // 7. Verify Diff + all 7 Exporters + strict AI secret redaction!
    let entries = inspector.list();
    assert!(entries.len() >= 3);
    let diff = inspector.diff(entries[0].id, entries[1].id).unwrap();
    assert!(diff.path_changed);

    let api_entry = entries.iter().find(|e| e.path == "/api/orders").unwrap();
    for fmt in [
        "curl",
        "httpie",
        "fetch",
        "har",
        "pest",
        "reqwest",
        "ai_markdown",
    ] {
        let (_ct, body) = export_entry(api_entry, fmt).unwrap();
        assert!(!body.is_empty(), "exporter {fmt} must produce output");
        if fmt == "ai_markdown" {
            assert!(!body.contains("tlp_usr_never_leak_me"));
            assert!(body.contains("<untrusted_http_data"));
        }
    }

    handle.shutdown();
}

#[test]
fn all_16_builtin_decoders_including_ai_protocols_match() {
    let reg = DecoderRegistry::with_builtins();
    assert_eq!(reg.specs().len(), 16);

    let openai = reg
        .decode_with_path(
            "/v1/chat/completions",
            &[("x-request-id".into(), "req_oai_1".into())],
            br#"{"model":"gpt-4o","stream":true,"usage":{"total_tokens":42}}"#,
        )
        .unwrap();
    assert_eq!(openai.provider, "openai");
    assert_eq!(openai.category, "ai");

    let anthropic = reg
        .decode_with_path(
            "/v1/messages",
            &[("anthropic-version".into(), "2023-06-01".into())],
            br#"{"model":"claude-sonnet-4","max_tokens":1024}"#,
        )
        .unwrap();
    assert_eq!(anthropic.provider, "anthropic");

    let gemini = reg
        .decode_with_path(
            "/v1beta/models/gemini-2.5-pro:generateContent",
            &[],
            br#"{"modelVersion":"gemini-2.5-pro","usageMetadata":{"totalTokenCount":120}}"#,
        )
        .unwrap();
    assert_eq!(gemini.provider, "gemini");

    let mcp = reg
        .decode_with_path(
            "/mcp",
            &[],
            br#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"tunnels_list"}}"#,
        )
        .unwrap();
    assert_eq!(mcp.provider, "mcp");

    let a2a = reg
        .decode_with_path(
            "/.well-known/agent.json",
            &[],
            br#"{"name":"telpora-agent","version":"1.0"}"#,
        )
        .unwrap();
    assert_eq!(a2a.provider, "a2a");
}

#[tokio::test]
async fn proxy_forwards_forwarded_headers_rewrites_local_redirects_cookies_and_ws() {
    // 1. Upstream local app echoing Host/X-Forwarded-* and returning local redirect, external redirect, Set-Cookie, and WS.
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    let upstream_port = upstream_addr.port();

    let upstream_app = Router::new()
        .route(
            "/headers",
            get(|headers: HeaderMap| async move {
                let get = |k: &str| {
                    headers
                        .get(k)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_owned()
                };
                format!(
                    "host={};xfh={};xfp={};xfport={}",
                    get("host"),
                    get("x-forwarded-host"),
                    get("x-forwarded-proto"),
                    get("x-forwarded-port"),
                )
            }),
        )
        .route(
            "/login",
            get(move || async move {
                (
                    axum::http::StatusCode::FOUND,
                    [
                        (
                            axum::http::header::LOCATION,
                            format!("http://127.0.0.1:{upstream_port}/dashboard?tab=1#top"),
                        ),
                        (
                            axum::http::header::SET_COOKIE,
                            "sid=abc123; Path=/; Domain=127.0.0.1; HttpOnly".to_owned(),
                        ),
                    ],
                )
            }),
        )
        .route(
            "/oauth",
            get(|| async {
                (
                    axum::http::StatusCode::FOUND,
                    [(
                        axum::http::header::LOCATION,
                        "https://accounts.google.com/o/oauth2/v2/auth".to_owned(),
                    )],
                )
            }),
        )
        .route(
            "/ws",
            get(|headers: HeaderMap, ws: WebSocketUpgrade| async move {
                let xfh = headers
                    .get("x-forwarded-host")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_owned();
                ws.on_upgrade(move |mut socket| async move {
                    if let Some(Ok(msg)) = socket.recv().await {
                        let _ = socket
                            .send(axum::extract::ws::Message::Text(
                                format!("xfh={xfh};echo={}", msg.into_text().unwrap_or_default())
                                    .into(),
                            ))
                            .await;
                    }
                })
            }),
        );

    tokio::spawn(async move {
        let _ = axum::serve(upstream_listener, upstream_app).await;
    });

    // 2. Spawn telpora-edge Proxy
    let grant = Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_proxy_rewrite".into(),
        grace_hold_secs: 15,
        routes: vec![Route {
            id: "rt_app".into(),
            kind: RouteKind::Http,
            host: Some("app.example.test".into()),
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
    let pool = Pool::new("edge-rewrite", Arc::new(Memory::new()));
    let proxy = Proxy::new(
        pool,
        Arc::new(MockControl { grant }),
        Arc::new(DefaultFallback),
    );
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

    let inspector = Inspector::new(32);
    let mut routing = HashMap::new();
    routing.insert(
        "rt_app".into(),
        TunnelRouteTable::single(
            "local:app",
            Arc::new(LocalTarget::parse(&upstream_addr.to_string(), false).unwrap()),
        ),
    );

    let handle = connect_with_routing(
        TunnelConfig {
            edge_ws_url: format!("ws://{edge_addr}{CONNECT_PATH}"),
            token: "tlp_srv_rewrite".into(),
            token_provider: None,
            workspace_id: None,
            client_version: "0.1.0".into(),
            requested_region: None,
            routes: vec![RouteRequest {
                id: "rt_app".into(),
                kind: RouteKind::Http,
                subdomain: Some("app".into()),
                domain: None,
                port: None,
                target: upstream_addr.to_string(),
                policy: None,
                extra: None,
            }],
            reconnect: ReconnectPolicy {
                enabled: false,
                ..ReconnectPolicy::default()
            },
            inspector: Some(inspector.clone()),
        },
        routing,
    )
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while handle.current_grant().is_none() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("timed out waiting for tunnel grant");

    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    // Verify Host rewrite + X-Forwarded-* headers arrive at local upstream
    let hdr_body = http
        .get(format!("http://{edge_addr}/headers"))
        .header("host", "app.example.test")
        .header("x-forwarded-proto", "https")
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(
        hdr_body,
        format!("host={upstream_addr};xfh=app.example.test;xfp=https;xfport=443")
    );

    // Verify local redirect Location is rewritten to public origin and local Set-Cookie Domain is stripped
    let login_resp = http
        .get(format!("http://{edge_addr}/login"))
        .header("host", "app.example.test")
        .header("x-forwarded-proto", "https")
        .send()
        .await
        .unwrap();
    assert_eq!(login_resp.status(), 302);
    assert_eq!(
        login_resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok()),
        Some("https://app.example.test/dashboard?tab=1#top")
    );
    let cookie = login_resp
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .unwrap();
    assert!(cookie.contains("sid=abc123"));
    assert!(!cookie.to_ascii_lowercase().contains("domain="));

    // Verify external OAuth redirect stays untouched
    let oauth_resp = http
        .get(format!("http://{edge_addr}/oauth"))
        .header("host", "app.example.test")
        .header("x-forwarded-proto", "https")
        .send()
        .await
        .unwrap();
    assert_eq!(
        oauth_resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok()),
        Some("https://accounts.google.com/o/oauth2/v2/auth")
    );

    // Verify WebSocket upgrade carries X-Forwarded-Host and proxies frames cleanly
    let ws_req = tokio_tungstenite::tungstenite::http::Request::builder()
        .uri(format!("ws://{edge_addr}/ws"))
        .header("Host", "app.example.test")
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
        .body(())
        .unwrap();
    let (mut ws_stream, _) = tokio_tungstenite::connect_async(ws_req).await.unwrap();
    ws_stream
        .send(tokio_tungstenite::tungstenite::Message::Text(
            "hello".into(),
        ))
        .await
        .unwrap();
    let reply = ws_stream
        .next()
        .await
        .unwrap()
        .unwrap()
        .into_text()
        .unwrap();
    assert_eq!(reply, "xfh=app.example.test;echo=hello");

    handle.shutdown();
}

#[tokio::test]
async fn advanced_breakpoints_response_gzip_stepthrough_oneshot_timeout_binary_and_ws() {
    use axum::body::Body;
    use axum::http::{Response, StatusCode, header};
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write as _;
    use telpora_client::inspector::WsDirection;
    use tokio::io::AsyncWriteExt as _;

    // 300 KiB deterministic binary payload (> 256 KiB inline preview cap).
    let binary_payload: Vec<u8> = (0..(300 * 1024))
        .map(|i| {
            if i % 7 == 0 {
                0u8
            } else {
                ((i * 31) % 251) as u8
            }
        })
        .collect();
    let binary_payload_server = binary_payload.clone();

    let up_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up_addr = up_listener.local_addr().unwrap();
    let up_app = Router::new()
        .route(
            "/gzip-json",
            get(|| async {
                let mut enc = GzEncoder::new(Vec::new(), Compression::default());
                enc.write_all(br#"{"ok":true,"nested":{"id":42}}"#).unwrap();
                let gz = enc.finish().unwrap();
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::CONTENT_ENCODING, "gzip")
                    .body(Body::from(gz))
                    .unwrap()
            }),
        )
        .route(
            "/step",
            post(|body: String| async move {
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(format!(r#"{{"echo":"{body}"}}"#)))
                    .unwrap()
            }),
        )
        .route(
            "/binary",
            get(move || {
                let bytes = binary_payload_server.clone();
                async move {
                    Response::builder()
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, "application/octet-stream")
                        .body(Body::from(bytes))
                        .unwrap()
                }
            }),
        )
        .route("/oneshot", get(|| async { "oneshot-ok" }))
        .route("/timeout-check", get(|| async { "timeout-ok" }))
        .route("/batch", get(|| async { "batch-ok" }))
        .route(
            "/ws-echo",
            get(|ws: WebSocketUpgrade| async move {
                ws.on_upgrade(|mut socket| async move {
                    while let Some(Ok(msg)) = socket.next().await {
                        match msg {
                            axum::extract::ws::Message::Text(txt) => {
                                if socket
                                    .send(axum::extract::ws::Message::Text(txt))
                                    .await
                                    .is_err()
                                {
                                    break;
                                }
                            }
                            axum::extract::ws::Message::Binary(bin) => {
                                if socket
                                    .send(axum::extract::ws::Message::Binary(bin))
                                    .await
                                    .is_err()
                                {
                                    break;
                                }
                            }
                            axum::extract::ws::Message::Close(_) => break,
                            _ => {}
                        }
                    }
                })
            }),
        );
    tokio::spawn(async move {
        let _ = axum::serve(up_listener, up_app).await;
    });

    // Real telpora-edge proxy.
    let grant = Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_bp_v2".into(),
        grace_hold_secs: 0,
        routes: vec![Route {
            id: "rt_v2".into(),
            kind: RouteKind::Http,
            host: Some("bpv2.local.test".into()),
            region: None,
            port: None,
            target: up_addr.to_string(),
            policy: None,
            extra: None,
        }],
        limits: Limits::default(),
        update_notice: None,
        extra: None,
    };
    let pool = Pool::new("edge-bp-v2", Arc::new(Memory::new()));
    let proxy = Proxy::new(
        pool,
        Arc::new(MockControl {
            grant: grant.clone(),
        }),
        Arc::new(DefaultFallback),
    );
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

    let inspector = Inspector::new(128);
    let mut routing = HashMap::new();
    routing.insert(
        "rt_v2".into(),
        TunnelRouteTable::single(
            "local:bpv2",
            Arc::new(LocalTarget::parse(&up_addr.to_string(), false).unwrap()),
        ),
    );
    let handle = connect_with_routing(
        TunnelConfig {
            edge_ws_url: format!("ws://{edge_addr}{CONNECT_PATH}"),
            token: "tlp_srv_bpv2".into(),
            token_provider: None,
            workspace_id: None,
            client_version: "0.1.0".into(),
            requested_region: None,
            routes: vec![RouteRequest {
                id: "rt_v2".into(),
                kind: RouteKind::Http,
                subdomain: Some("bpv2".into()),
                domain: None,
                port: None,
                target: up_addr.to_string(),
                policy: None,
                extra: None,
            }],
            reconnect: ReconnectPolicy {
                enabled: false,
                ..ReconnectPolicy::default()
            },
            inspector: Some(inspector.clone()),
        },
        routing,
    )
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while handle.current_grant().is_none() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("timed out waiting for tunnel grant");

    let http = reqwest::Client::new();
    let mut evt_rx = inspector.subscribe_events();

    // Helper: wait for next BreakpointHit event.
    async fn next_hit(
        rx: &mut tokio::sync::broadcast::Receiver<InspectorEvent>,
    ) -> telpora_client::inspector::breakpoints::PausedRequest {
        tokio::time::timeout(Duration::from_secs(4), async {
            loop {
                match rx.recv().await {
                    Ok(InspectorEvent::BreakpointHit { paused }) => return *paused,
                    Ok(_) => continue,
                    Err(e) => panic!("event channel error waiting for BreakpointHit: {e}"),
                }
            }
        })
        .await
        .expect("timed out waiting for BreakpointHit")
    }

    // ------------------------------------------------------------------
    // 1. Response Breakpoint + Gzip upstream + JsonPath condition + Content-Length recalc
    // ------------------------------------------------------------------
    inspector
        .breakpoints()
        .upsert_rule_validated(BreakpointRule {
            id: "bp_gzip".into(),
            name: "Gzip Res".into(),
            enabled: true,
            scope_key: Some("local:bpv2".into()),
            method: Some("GET".into()),
            path_pattern: "/gzip-json".into(),
            phase: BreakpointPhase::Response,
            conditions: vec![BreakpointCondition {
                target: ConditionTarget::JsonPath,
                name: Some("$.nested.id".into()),
                operator: ConditionOperator::Equals,
                value: Some("42".into()),
                case_sensitive: false,
            }],
            ..Default::default()
        })
        .unwrap();

    let http_gz = http.clone();
    let gz_task = tokio::spawn(async move {
        http_gz
            .get(format!("http://{edge_addr}/gzip-json"))
            .header("host", "bpv2.local.test")
            .header("accept-encoding", "gzip")
            .send()
            .await
            .unwrap()
    });

    let paused_gz = next_hit(&mut evt_rx).await;
    assert_eq!(paused_gz.phase, BreakpointPhase::Response);
    assert_eq!(paused_gz.response_status, Some(200));
    let decompressed = String::from_utf8(paused_gz.response_body.clone()).unwrap();
    assert_eq!(decompressed, r#"{"ok":true,"nested":{"id":42}}"#);

    let mutated_res_body = br#"{"error":"validation"}"#.to_vec();
    assert!(inspector.breakpoints().resolve(
        &paused_gz.id,
        BreakpointResolution::ContinueResponse {
            status: Some(422),
            headers: Some(paused_gz.response_headers.clone()),
            body: Some(mutated_res_body.clone()),
            delay_ms: None,
        },
    ));

    let gz_resp = gz_task.await.unwrap();
    assert_eq!(gz_resp.status(), 422);
    assert!(gz_resp.headers().get("content-encoding").is_none());
    assert_eq!(
        gz_resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok()),
        Some(mutated_res_body.len().to_string().as_str())
    );
    assert_eq!(
        gz_resp.bytes().await.unwrap().as_ref(),
        mutated_res_body.as_slice()
    );
    let gz_entry = inspector
        .list()
        .into_iter()
        .find(|e| e.path == "/gzip-json")
        .unwrap();
    assert!(gz_entry.intercepted);
    assert_eq!(gz_entry.breakpoint_rule.as_deref(), Some("Gzip Res"));
    inspector.breakpoints().delete_rule("bp_gzip");

    // ------------------------------------------------------------------
    // 2. Two-Phase Step-Through (`break_on_response: true`)
    // ------------------------------------------------------------------
    inspector
        .breakpoints()
        .upsert_rule_validated(BreakpointRule {
            id: "bp_step".into(),
            name: "Step Req".into(),
            enabled: true,
            scope_key: Some("local:bpv2".into()),
            method: Some("POST".into()),
            path_pattern: "/step".into(),
            phase: BreakpointPhase::Request,
            ..Default::default()
        })
        .unwrap();

    let http_step = http.clone();
    let step_task = tokio::spawn(async move {
        http_step
            .post(format!("http://{edge_addr}/step"))
            .header("host", "bpv2.local.test")
            .body("initial")
            .send()
            .await
            .unwrap()
    });

    let paused_req = next_hit(&mut evt_rx).await;
    assert_eq!(paused_req.phase, BreakpointPhase::Request);
    assert!(inspector.breakpoints().resolve(
        &paused_req.id,
        BreakpointResolution::Continue {
            method: None,
            path: None,
            headers: None,
            body: Some(b"step1".to_vec()),
            break_on_response: true,
            delay_ms: None,
        },
    ));

    let paused_step_res = next_hit(&mut evt_rx).await;
    assert_eq!(paused_step_res.phase, BreakpointPhase::Response);
    assert_eq!(
        String::from_utf8(paused_step_res.response_body.clone()).unwrap(),
        r#"{"echo":"step1"}"#
    );
    assert!(inspector.breakpoints().resolve(
        &paused_step_res.id,
        BreakpointResolution::ContinueResponse {
            status: Some(201),
            headers: None,
            body: Some(br#"{"echo":"step2"}"#.to_vec()),
            delay_ms: None,
        },
    ));

    let step_resp = step_task.await.unwrap();
    assert_eq!(step_resp.status(), 201);
    assert_eq!(step_resp.text().await.unwrap(), r#"{"echo":"step2"}"#);
    inspector.breakpoints().delete_rule("bp_step");

    // ------------------------------------------------------------------
    // 3. Large / Binary Body Preservation (> 256 KiB untouched)
    // ------------------------------------------------------------------
    inspector
        .breakpoints()
        .upsert_rule_validated(BreakpointRule {
            id: "bp_bin".into(),
            name: "Binary Res".into(),
            enabled: true,
            scope_key: Some("local:bpv2".into()),
            method: Some("GET".into()),
            path_pattern: "/binary".into(),
            phase: BreakpointPhase::Response,
            skip_binary_assets: false,
            ..Default::default()
        })
        .unwrap();

    let http_bin = http.clone();
    let bin_task = tokio::spawn(async move {
        http_bin
            .get(format!("http://{edge_addr}/binary"))
            .header("host", "bpv2.local.test")
            .send()
            .await
            .unwrap()
    });

    let paused_bin = next_hit(&mut evt_rx).await;
    assert_eq!(paused_bin.phase, BreakpointPhase::Response);
    assert!(paused_bin.response_body_truncated);
    assert!(paused_bin.response_body_is_binary);
    assert_eq!(paused_bin.response_body_size_bytes, binary_payload.len());

    let mut bin_headers = paused_bin.response_headers.clone();
    bin_headers.push(("x-tag".into(), "kept-binary".into()));
    assert!(inspector.breakpoints().resolve(
        &paused_bin.id,
        BreakpointResolution::ContinueResponse {
            status: None,
            headers: Some(bin_headers),
            body: None,
            delay_ms: None,
        },
    ));

    let bin_resp = bin_task.await.unwrap();
    assert_eq!(bin_resp.status(), 200);
    assert_eq!(
        bin_resp
            .headers()
            .get("x-tag")
            .and_then(|v| v.to_str().ok()),
        Some("kept-binary")
    );
    let received_bin = bin_resp.bytes().await.unwrap();
    assert_eq!(received_bin.len(), binary_payload.len());
    assert_eq!(received_bin.as_ref(), binary_payload.as_slice());
    inspector.breakpoints().delete_rule("bp_bin");

    // ------------------------------------------------------------------
    // 4. One-Shot (`max_hits: Some(1)`) Auto-Disable + RulesChanged Event
    // ------------------------------------------------------------------
    inspector
        .breakpoints()
        .upsert_rule_validated(BreakpointRule {
            id: "bp_once".into(),
            name: "One Shot".into(),
            enabled: true,
            scope_key: Some("local:bpv2".into()),
            method: Some("GET".into()),
            path_pattern: "/oneshot".into(),
            phase: BreakpointPhase::Request,
            max_hits: Some(1),
            ..Default::default()
        })
        .unwrap();

    let http_once = http.clone();
    let once_task = tokio::spawn(async move {
        http_once
            .get(format!("http://{edge_addr}/oneshot"))
            .header("host", "bpv2.local.test")
            .send()
            .await
            .unwrap()
    });

    let mut saw_rules_changed = false;
    let paused_once = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            match evt_rx.recv().await {
                Ok(InspectorEvent::RulesChanged) => saw_rules_changed = true,
                Ok(InspectorEvent::BreakpointHit { paused }) => return *paused,
                Ok(_) => continue,
                Err(e) => panic!("event channel error: {e}"),
            }
        }
    })
    .await
    .unwrap();
    if !saw_rules_changed {
        // RulesChanged may arrive immediately after BreakpointHit.
        let _ = tokio::time::timeout(Duration::from_millis(200), async {
            while let Ok(evt) = evt_rx.recv().await {
                if matches!(evt, InspectorEvent::RulesChanged) {
                    saw_rules_changed = true;
                    break;
                }
            }
        })
        .await;
    }
    assert!(
        saw_rules_changed,
        "one-shot auto-disable must emit RulesChanged"
    );

    let rules_after = inspector.breakpoints().list_rules();
    let once_rule = rules_after.iter().find(|r| r.id == "bp_once").unwrap();
    assert!(!once_rule.enabled);
    assert_eq!(once_rule.hit_count, 1);

    assert!(inspector.breakpoints().resolve(
        &paused_once.id,
        BreakpointResolution::Continue {
            method: None,
            path: None,
            headers: None,
            body: None,
            break_on_response: false,
            delay_ms: None,
        },
    ));
    assert_eq!(once_task.await.unwrap().text().await.unwrap(), "oneshot-ok");

    // Second request passes straight through without pausing!
    let pass_resp = tokio::time::timeout(
        Duration::from_secs(2),
        http.get(format!("http://{edge_addr}/oneshot"))
            .header("host", "bpv2.local.test")
            .send(),
    )
    .await
    .expect("auto-disabled one-shot rule must not pause second request")
    .unwrap();
    assert_eq!(pass_resp.text().await.unwrap(), "oneshot-ok");

    // ------------------------------------------------------------------
    // 5. RAII Future-Drop Zombie Cleanup (disconnect visitor mid-pause)
    // ------------------------------------------------------------------
    assert!(inspector.breakpoints().reset_rule_hits("bp_once").is_some());
    {
        let mut raw = tokio::net::TcpStream::connect(edge_addr).await.unwrap();
        raw.write_all(
            b"GET /oneshot HTTP/1.1\r\nHost: bpv2.local.test\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
        let paused_zombie = next_hit(&mut evt_rx).await;
        assert_eq!(inspector.breakpoints().list_paused().len(), 1);
        // Abruptly disconnect visitor TCP socket!
        drop(raw);
        // Wait for BreakpointResolved emitted by PauseCleanupGuard::drop
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                match evt_rx.recv().await {
                    Ok(InspectorEvent::BreakpointResolved { pause_id })
                        if pause_id == paused_zombie.id =>
                    {
                        break;
                    }
                    Ok(_) => continue,
                    Err(e) => panic!("event error waiting for RAII cleanup: {e}"),
                }
            }
        })
        .await
        .expect("RAII PauseCleanupGuard must clean up paused entry on visitor disconnect");
        assert!(inspector.breakpoints().list_paused().is_empty());
    }
    inspector.breakpoints().delete_rule("bp_once");

    // ------------------------------------------------------------------
    // 6. Per-Rule Timeout with `TimeoutAction::Abort`
    // ------------------------------------------------------------------
    inspector
        .breakpoints()
        .upsert_rule_validated(BreakpointRule {
            id: "bp_timeout".into(),
            name: "Short Abort Timeout".into(),
            enabled: true,
            scope_key: Some("local:bpv2".into()),
            method: Some("GET".into()),
            path_pattern: "/timeout-check".into(),
            phase: BreakpointPhase::Request,
            timeout_secs: Some(1),
            timeout_action: TimeoutAction::Abort,
            ..Default::default()
        })
        .unwrap();

    let to_resp = tokio::time::timeout(
        Duration::from_secs(4),
        http.get(format!("http://{edge_addr}/timeout-check"))
            .header("host", "bpv2.local.test")
            .send(),
    )
    .await
    .expect("timeout rule should resolve within ~1s")
    .unwrap();
    assert_eq!(to_resp.status(), 504);
    assert!(inspector.breakpoints().list_paused().is_empty());
    inspector.breakpoints().delete_rule("bp_timeout");

    // ------------------------------------------------------------------
    // 7. Batch `resolve_all` & Global Mute Toggle
    // ------------------------------------------------------------------
    inspector
        .breakpoints()
        .upsert_rule_validated(BreakpointRule {
            id: "bp_batch".into(),
            name: "Batch Rule".into(),
            enabled: true,
            scope_key: Some("local:bpv2".into()),
            method: Some("GET".into()),
            path_pattern: "/batch".into(),
            phase: BreakpointPhase::Request,
            ..Default::default()
        })
        .unwrap();

    let http_b1 = http.clone();
    let b1 = tokio::spawn(async move {
        http_b1
            .get(format!("http://{edge_addr}/batch"))
            .header("host", "bpv2.local.test")
            .send()
            .await
            .unwrap()
    });
    let http_b2 = http.clone();
    let b2 = tokio::spawn(async move {
        http_b2
            .get(format!("http://{edge_addr}/batch"))
            .header("host", "bpv2.local.test")
            .send()
            .await
            .unwrap()
    });

    // Wait until both are paused.
    tokio::time::timeout(Duration::from_secs(3), async {
        while inspector.breakpoints().list_paused().len() < 2 {
            let _ = evt_rx.recv().await;
        }
    })
    .await
    .expect("both batch requests should pause");

    let resolved_ids = inspector.breakpoints().resolve_all(false);
    assert_eq!(resolved_ids.len(), 2);
    assert_eq!(b1.await.unwrap().status(), 200);
    assert_eq!(b2.await.unwrap().status(), 200);

    // Global Mute bypasses active rules!
    inspector.breakpoints().set_global_enabled(false);
    let muted_resp = tokio::time::timeout(
        Duration::from_secs(2),
        http.get(format!("http://{edge_addr}/batch"))
            .header("host", "bpv2.local.test")
            .send(),
    )
    .await
    .expect("globally muted breakpoints must pass traffic through")
    .unwrap();
    assert_eq!(muted_resp.status(), 200);
    inspector.breakpoints().set_global_enabled(true);
    inspector.breakpoints().delete_rule("bp_batch");
    while evt_rx.try_recv().is_ok() {}

    // ------------------------------------------------------------------
    // 8. WebSocket Bidirectional Interception + Ping/Pong Keepalive + DropWsFrame
    // ------------------------------------------------------------------
    inspector
        .breakpoints()
        .upsert_rule_validated(BreakpointRule {
            id: "bp_ws".into(),
            name: "WS Intercept".into(),
            enabled: true,
            scope_key: Some("local:bpv2".into()),
            method: None,
            path_pattern: "/ws-echo".into(),
            phase: BreakpointPhase::WebSocket,
            ws_direction: WsDirectionFilter::Both,
            ..Default::default()
        })
        .unwrap();

    let ws_req = tokio_tungstenite::tungstenite::http::Request::builder()
        .uri(format!("ws://{edge_addr}/ws-echo"))
        .header("Host", "bpv2.local.test")
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
        .header(
            "Sec-WebSocket-Extensions",
            "permessage-deflate; client_max_window_bits",
        )
        .body(())
        .unwrap();
    let (mut ws_stream, ws_http_resp) = tokio_tungstenite::connect_async(ws_req).await.unwrap();
    // Forwarder MUST strip `sec-websocket-extensions` so frames arrive uncompressed.
    assert!(
        ws_http_resp
            .headers()
            .get("sec-websocket-extensions")
            .is_none()
    );

    // Send C2S text frame -> pauses in WebSocket phase.
    ws_stream
        .send(tokio_tungstenite::tungstenite::Message::Text(
            "ping-msg".into(),
        ))
        .await
        .unwrap();
    let paused_c2s = next_hit(&mut evt_rx).await;
    assert_eq!(paused_c2s.phase, BreakpointPhase::WebSocket);
    assert_eq!(paused_c2s.ws_direction, Some(WsDirection::ClientToServer));
    assert_eq!(paused_c2s.body.as_slice(), b"ping-msg");

    // WHILE data frame is paused, send WS Ping -> MUST receive Pong immediately!
    ws_stream
        .send(tokio_tungstenite::tungstenite::Message::Ping(
            b"alive".to_vec().into(),
        ))
        .await
        .unwrap();
    let pong_msg = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .expect("WS Ping must receive Pong even while data frame is paused")
        .unwrap()
        .unwrap();
    assert!(matches!(
        pong_msg,
        tokio_tungstenite::tungstenite::Message::Pong(ref p) if p.as_ref() == b"alive"
    ));

    // Mutate C2S frame -> upstream echoes mutated text -> pauses S2C -> mutate again!
    assert!(inspector.breakpoints().resolve(
        &paused_c2s.id,
        BreakpointResolution::ContinueWsFrame {
            payload: Some(b"mutated-msg".to_vec()),
            is_binary: Some(false),
            delay_ms: None,
        },
    ));
    let paused_s2c = next_hit(&mut evt_rx).await;
    assert_eq!(paused_s2c.phase, BreakpointPhase::WebSocket);
    assert_eq!(paused_s2c.ws_direction, Some(WsDirection::ServerToClient));
    assert_eq!(paused_s2c.body.as_slice(), b"mutated-msg");
    assert!(inspector.breakpoints().resolve(
        &paused_s2c.id,
        BreakpointResolution::ContinueWsFrame {
            payload: Some(b"final-echo".to_vec()),
            is_binary: Some(false),
            delay_ms: None,
        },
    ));
    let echo_msg = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(echo_msg.into_text().unwrap(), "final-echo");

    // Verify DropWsFrame drops a frame silently without closing the WebSocket!
    ws_stream
        .send(tokio_tungstenite::tungstenite::Message::Text(
            "drop-me".into(),
        ))
        .await
        .unwrap();
    let p_drop_c2s = next_hit(&mut evt_rx).await;
    assert!(inspector.breakpoints().resolve(
        &p_drop_c2s.id,
        BreakpointResolution::ContinueWsFrame {
            payload: None,
            is_binary: Some(false),
            delay_ms: None,
        },
    ));
    let p_drop_s2c = next_hit(&mut evt_rx).await;
    assert_eq!(p_drop_s2c.ws_direction, Some(WsDirection::ServerToClient));
    assert!(
        inspector
            .breakpoints()
            .resolve(&p_drop_s2c.id, BreakpointResolution::DropWsFrame,)
    );

    // Send another frame right after the drop -> verify socket is still healthy!
    ws_stream
        .send(tokio_tungstenite::tungstenite::Message::Text(
            "after-drop".into(),
        ))
        .await
        .unwrap();
    let p_after_c2s = next_hit(&mut evt_rx).await;
    assert!(inspector.breakpoints().resolve(
        &p_after_c2s.id,
        BreakpointResolution::ContinueWsFrame {
            payload: None,
            is_binary: Some(false),
            delay_ms: None,
        },
    ));
    let p_after_s2c = next_hit(&mut evt_rx).await;
    assert!(inspector.breakpoints().resolve(
        &p_after_s2c.id,
        BreakpointResolution::ContinueWsFrame {
            payload: None,
            is_binary: Some(false),
            delay_ms: None,
        },
    ));
    let after_msg = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(after_msg.into_text().unwrap(), "after-drop");

    handle.shutdown();
}
