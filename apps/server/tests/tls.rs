mod common;

use std::collections::HashMap;
use std::net::SocketAddr;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::TestServer;
use serde_json::json;
use telpora_server::config::{Config, TlsMode};
use telpora_server::tls::{INTERNAL_SECRET_HEADER, ManualCertResolver};
use tempfile::TempDir;

#[test]
fn parses_all_three_tls_modes_and_env_overrides() {
    // 1. Auto mode (default)
    let auto_toml = r#"
        base_domain = "TUNNEL.Example.COM."
        tls_mode = "auto"
        ephemeral_slots = 16
        acme_email = "ops@example.com"
        acme_production = true
    "#;
    let cfg = Config::from_toml_and_env(Some(auto_toml), |_| None).unwrap();
    assert_eq!(cfg.tls_mode, TlsMode::Auto);
    assert_eq!(cfg.base_domain, "tunnel.example.com");
    assert_eq!(cfg.ephemeral_slots, 16);
    assert_eq!(cfg.bind.port(), 443);
    assert_eq!(cfg.http_bind.unwrap().port(), 80);

    // 2. Manual mode requires cert_path and key_path
    let bad_manual = r#"tls_mode = "manual""#;
    assert!(Config::from_toml_and_env(Some(bad_manual), |_| None).is_err());

    let manual_toml = r#"
        base_domain = "tunnel.example.com"
        tls_mode = "manual"
        cert_path = "/etc/telpora/cert.pem"
        key_path = "/etc/telpora/key.pem"
    "#;
    let cfg = Config::from_toml_and_env(Some(manual_toml), |_| None).unwrap();
    assert_eq!(cfg.tls_mode, TlsMode::Manual);
    assert!(cfg.http_bind.is_none());

    // 3. Proxy mode via env overrides
    let env: HashMap<&str, &str> = HashMap::from([
        ("TELPORA_TLS_MODE", "proxy"),
        ("TELPORA_BASE_DOMAIN", "edge.local"),
        ("TELPORA_PROXY_CIDRS", "127.0.0.1/32, 10.0.0.0/8"),
        ("TELPORA_INTERNAL_SECRET", "top-secret"),
        ("TELPORA_BIND", "127.0.0.1:9090"),
    ]);
    let cfg = Config::from_toml_and_env(Some(auto_toml), |k| env.get(k).map(|v| (*v).to_owned()))
        .unwrap();
    assert_eq!(cfg.tls_mode, TlsMode::Proxy);
    assert_eq!(cfg.base_domain, "edge.local");
    assert_eq!(cfg.bind, SocketAddr::from(([127, 0, 0, 1], 9090)));
    assert_eq!(cfg.proxy_cidrs.len(), 2);
    assert_eq!(cfg.internal_secret.as_deref(), Some("top-secret"));
}

#[test]
fn manual_cert_resolver_loads_and_hot_reloads_pem_files() {
    let dir = TempDir::new().unwrap();
    let cert_path = dir.path().join("cert.pem");
    let key_path = dir.path().join("key.pem");

    let cert1 = rcgen::generate_simple_self_signed(vec!["tunnel.test".into()]).unwrap();
    std::fs::write(&cert_path, cert1.cert.pem()).unwrap();
    std::fs::write(&key_path, cert1.signing_key.serialize_pem()).unwrap();

    let resolver = ManualCertResolver::load(cert_path.clone(), key_path.clone()).unwrap();
    let server_cfg = resolver.build_server_config().unwrap();
    assert_eq!(
        server_cfg.alpn_protocols,
        vec![b"h2".to_vec(), b"http/1.1".to_vec()]
    );

    // Rotate cert on disk and hot-reload
    let cert2 = rcgen::generate_simple_self_signed(vec!["*.tunnel.test".into()]).unwrap();
    std::fs::write(&cert_path, cert2.cert.pem()).unwrap();
    std::fs::write(&key_path, cert2.signing_key.serialize_pem()).unwrap();
    resolver.reload().unwrap();
}

#[tokio::test]
async fn internal_tls_enforces_loopback_or_secret_and_domain_authorization() {
    let srv = TestServer::start_default().await;
    let cookie = srv
        .setup_owner("owner@example.com", "strong-password-123")
        .await;

    // Register a reserved subdomain, an unverified custom domain, and a verified custom domain
    let (s, _, _) = srv
        .json_request(
            Method::POST,
            "/panel/api/subdomains",
            Some(json!({ "name": "demo" })),
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);

    let (s, _, _) = srv
        .json_request(
            Method::POST,
            "/panel/api/domains",
            Some(json!({ "host": "pending.example.org", "verified": false })),
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);

    let (s, _, created_dom) = srv
        .json_request(
            Method::POST,
            "/panel/api/domains",
            Some(json!({ "host": "live.example.org", "verified": false })),
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let dom_id = created_dom["id"].as_str().unwrap();

    let (s, _, _) = srv
        .json_request(
            Method::POST,
            &format!("/panel/api/domains/{dom_id}/verify"),
            None,
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);

    let remote_peer = SocketAddr::from(([203, 0, 113, 55], 40000));
    let loopback_peer = SocketAddr::from(([127, 0, 0, 1], 40000));

    // 1. Remote peer without secret -> 403 Forbidden
    let req = Request::builder()
        .uri("/internal/tls?domain=tunnel.test")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        srv.oneshot_with_peer(req, remote_peer).await.status(),
        StatusCode::FORBIDDEN
    );

    // 2. Remote peer with wrong secret -> 403 Forbidden
    let req = Request::builder()
        .uri("/internal/tls?domain=tunnel.test")
        .header(INTERNAL_SECRET_HEADER, "wrong-secret")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        srv.oneshot_with_peer(req, remote_peer).await.status(),
        StatusCode::FORBIDDEN
    );

    // 3. Remote peer with valid secret + authorized domain -> 200 OK
    let req = Request::builder()
        .uri("/internal/tls?domain=live.example.org")
        .header(INTERNAL_SECRET_HEADER, "test-internal-secret")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        srv.oneshot_with_peer(req, remote_peer).await.status(),
        StatusCode::OK
    );

    // 4. Loopback WITHOUT secret when internal_secret is configured -> 403 Forbidden
    //    (prevents reverse-proxy visitors arriving over 127.0.0.1 from bypassing auth).
    let req = Request::builder()
        .uri("/internal/tls?domain=tunnel.test")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        srv.oneshot_with_peer(req, loopback_peer).await.status(),
        StatusCode::FORBIDDEN
    );

    // 5. Loopback WITH valid secret for authorized domains -> 200 OK
    for allowed in [
        "tunnel.test",
        "t1.tunnel.test",
        "t4.tunnel.test",
        "demo.tunnel.test",
        "live.example.org",
    ] {
        let req = Request::builder()
            .uri(format!("/internal/tls?domain={allowed}"))
            .header(INTERNAL_SECRET_HEADER, "test-internal-secret")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            srv.oneshot_with_peer(req, loopback_peer).await.status(),
            StatusCode::OK,
            "expected 200 OK for authorized domain {allowed}"
        );
    }

    // 6. Loopback WITH valid secret for unauthorized domains -> 404 Not Found
    for denied in [
        "pending.example.org",
        "unknown.tunnel.test",
        "t5.tunnel.test",
        "t0.tunnel.test",
        "evil.com",
        "",
    ] {
        let req = Request::builder()
            .uri(format!("/internal/tls?domain={denied}"))
            .header(INTERNAL_SECRET_HEADER, "test-internal-secret")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            srv.oneshot_with_peer(req, loopback_peer).await.status(),
            StatusCode::NOT_FOUND,
            "expected 404 Not Found for unauthorized domain '{denied}'"
        );
    }
}
