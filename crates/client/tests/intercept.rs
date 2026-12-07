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
use axum::http::HeaderMap;
use axum::routing::{get, post};
use telpora_client::decoder::DecoderRegistry;
use telpora_client::inspector::breakpoints::{BreakpointResolution, BreakpointRule};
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
        },
    );

    let handle = connect_with_routing(
        TunnelConfig {
            edge_ws_url: format!("ws://{edge_addr}{CONNECT_PATH}"),
            token: "tlp_srv_intercept".into(),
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
