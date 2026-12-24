use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;
use telpora_client::discovery::{DevicePollStatus, DiscoveryClient, RegionInfo};
use telpora_client::profile::Profile;
use telpora_protocol::{AuthMethod, Capabilities, Edition, TokenPrefix, VERSION, Whoami};
use tokio::net::TcpListener;

#[derive(Clone)]
struct MockState {
    poll_count: Arc<AtomicU32>,
    base_url: String,
}

async fn spawn_mock_discovery() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");

    let state = MockState {
        poll_count: Arc::new(AtomicU32::new(0)),
        base_url: base_url.clone(),
    };

    let router = Router::new()
        .route("/api/v1/capabilities", get(handle_capabilities))
        .route("/api/v1/whoami", get(handle_whoami))
        .route("/api/v1/regions", get(handle_regions))
        .route("/probe/fast", get(handle_probe_fast))
        .route("/probe/slow", get(handle_probe_slow))
        .route(
            "/probe/down",
            get(|| async { StatusCode::SERVICE_UNAVAILABLE }),
        )
        .route("/api/v1/auth/device/code", post(handle_device_code))
        .route("/api/v1/auth/device/poll", post(handle_device_poll))
        .with_state(state);

    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    base_url
}

async fn handle_capabilities() -> Json<Capabilities> {
    let mut features = BTreeMap::new();
    features.insert("multi_region".into(), true);
    features.insert("custom_domains".into(), true);
    Json(Capabilities {
        edition: Edition::Cloud,
        protocol_version: VERSION,
        minimum_client_version: "0.1.0".into(),
        recommended_client_version: "0.1.0".into(),
        auth_methods: vec![AuthMethod::Device, AuthMethod::Oauth],
        features,
    })
}

async fn handle_whoami(headers: HeaderMap) -> Response {
    let Some(auth) = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return (StatusCode::UNAUTHORIZED, "missing auth").into_response();
    };
    if auth != "Bearer tlp_usr_valid_token" {
        return (StatusCode::UNAUTHORIZED, "bad token").into_response();
    }
    Json(Whoami {
        edition: Edition::Cloud,
        user_id: "usr_42".into(),
        email: "dev@example.test".into(),
        workspace_id: None,
        workspace_slug: Some("acme".into()),
        plan: Some("pro".into()),
        token_prefix: TokenPrefix::User,
        scopes: vec!["tunnel:http".into(), "tunnel:tcp".into()],
        features: BTreeMap::new(),
        motd: Some("Welcome!".into()),
    })
    .into_response()
}

async fn handle_regions(State(state): State<MockState>) -> Json<Vec<RegionInfo>> {
    Json(vec![
        RegionInfo {
            slug: "iad".into(),
            name: "US East".into(),
            ws_url: "wss://iad.example.test/_telpora/connect".into(),
            probe_url: format!("{}/probe/slow", state.base_url),
            healthy: true,
            load_factor: 0.9,
        },
        RegionInfo {
            slug: "fra".into(),
            name: "EU Central".into(),
            ws_url: "wss://fra.example.test/_telpora/connect".into(),
            probe_url: format!("{}/probe/fast", state.base_url),
            healthy: true,
            load_factor: 0.1,
        },
        RegionInfo {
            slug: "sin".into(),
            name: "AP Southeast".into(),
            ws_url: "wss://sin.example.test/_telpora/connect".into(),
            probe_url: format!("{}/probe/down", state.base_url),
            healthy: true,
            load_factor: 0.0,
        },
        RegionInfo {
            slug: "syd".into(),
            name: "AP Sydney".into(),
            ws_url: "wss://syd.example.test/_telpora/connect".into(),
            probe_url: format!("{}/probe/fast", state.base_url),
            healthy: false,
            load_factor: 0.0,
        },
    ])
}

async fn handle_probe_fast() -> StatusCode {
    StatusCode::OK
}

async fn handle_probe_slow() -> StatusCode {
    tokio::time::sleep(Duration::from_millis(40)).await;
    StatusCode::OK
}

async fn handle_device_code() -> Json<serde_json::Value> {
    Json(json!({
        "device_code": "dev_code_123",
        "user_code": "ABCD-1234",
        "verification_uri": "https://example.test/device",
        "expires_in": 600,
        "interval": 1
    }))
}

async fn handle_device_poll(
    State(state): State<MockState>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let code = body
        .get("device_code")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    if code == "denied_code" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "access_denied" })),
        )
            .into_response();
    }
    let attempt = state.poll_count.fetch_add(1, Ordering::SeqCst);
    if attempt == 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "authorization_pending" })),
        )
            .into_response();
    }
    (
        StatusCode::OK,
        Json(json!({
            "access_token": "tlp_usr_device_approved",
            "token_type": "Bearer",
            "scopes": ["tunnel:http", "tunnel:tcp"]
        })),
    )
        .into_response()
}

#[tokio::test]
async fn discovery_capabilities_whoami_regions_and_device_flow() {
    let base_url = spawn_mock_discovery().await;
    let client = DiscoveryClient::new().unwrap();

    // 1. Pre-auth capabilities
    let caps = client.capabilities(&base_url).await.unwrap();
    assert_eq!(caps.edition, Edition::Cloud);
    assert_eq!(caps.protocol_version, VERSION);
    assert_eq!(caps.features.get("multi_region"), Some(&true));

    // 2. Authenticated whoami
    let profile =
        Profile::new("test", &base_url, Edition::Cloud, None, Some("auto".into())).unwrap();
    let me = client
        .whoami(&profile, "tlp_usr_valid_token")
        .await
        .unwrap();
    assert_eq!(me.email, "dev@example.test");
    assert_eq!(me.token_prefix, TokenPrefix::User);

    // Wrong token fails with 401
    assert!(client.whoami(&profile, "tlp_usr_wrong").await.is_err());

    // 3. Dynamic regions + parallel RTT probe picks fastest healthy region ("fra")
    let regions = client.regions(&base_url, None).await.unwrap();
    assert_eq!(regions.len(), 4);
    let best = client.select_best_region(&regions).await.unwrap();
    assert_eq!(best.region.slug, "fra");

    // 4. RFC 8628 Device Flow: Pending -> Approved
    let code = client
        .start_device_flow(&base_url, Some("telpora-cli"), None)
        .await
        .unwrap();
    assert_eq!(code.user_code, "ABCD-1234");

    let first_poll = client
        .poll_device_flow_once(&base_url, &code.device_code)
        .await
        .unwrap();
    assert_eq!(first_poll, DevicePollStatus::Pending);

    let approved = client
        .poll_device_flow(
            &base_url,
            &code.device_code,
            Duration::from_millis(10),
            Duration::from_secs(2),
        )
        .await
        .unwrap();
    assert_eq!(approved.access_token, "tlp_usr_device_approved");

    // Denied device code surfaces DevicePollStatus::Denied
    let denied = client
        .poll_device_flow_once(&base_url, "denied_code")
        .await
        .unwrap();
    assert_eq!(denied, DevicePollStatus::Denied);
}

#[test]
fn deserializes_cloud_region_payload_with_ws_url_and_no_probe_url() {
    let payload = serde_json::json!({
        "regions": [{
            "id": "01a25286-7dd5-79be-a1c2-586e90413952",
            "slug": "sin",
            "name": "Singapore",
            "ws_url": "wss://sin.ingress.telpora.com/_telpora/connect",
            "drain_status": "active",
            "max_pinned_capacity": 500,
            "active_count": 0,
            "pinned_count": 0,
            "accepting_pins": true
        }]
    });
    let regions: Vec<RegionInfo> =
        serde_json::from_value(payload["regions"].clone()).expect("deserialize cloud regions");
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].slug, "sin");
    assert_eq!(
        regions[0].ws_url,
        "wss://sin.ingress.telpora.com/_telpora/connect"
    );
    assert!(regions[0].healthy);
    assert_eq!(regions[0].probe_url, "");
}

#[test]
fn normalizes_bare_https_region_url_to_wss_connect_path() {
    assert_eq!(
        telpora_client::discovery::normalize_region_ws_url("https://sin.ingress.telpora.com")
            .unwrap(),
        "wss://sin.ingress.telpora.com/_telpora/connect"
    );
    assert_eq!(
        telpora_client::discovery::normalize_region_ws_url(
            "wss://sin.ingress.telpora.com/_telpora/connect"
        )
        .unwrap(),
        "wss://sin.ingress.telpora.com/_telpora/connect"
    );
    assert!(telpora_client::discovery::normalize_region_ws_url("").is_err());
}
