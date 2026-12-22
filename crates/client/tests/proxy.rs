//! Integration tests for Telpora's transparent, developer-controlled local proxy pipeline (`D32`):
//! - Partial `ProxyConfigOverride` inheritance & CLI > tunnel > project > default precedence
//! - `toml_lint` validation of `[proxy]` and `[tunnels.<name>.proxy]`
//! - Explicit `http://` preservation & local HTTPS `auto`/`always`/`never` probe behavior
//! - Spoof-stripped `Forwarded` / `X-Forwarded-*` (including IPv6 RFC 7239 quoting & XFF replacement)
//! - Same-host `Location`/`Link` + `Set-Cookie: Secure` rewrites (even when `host_header = preserve`)
//! - Change-only Inspector `proxy_rewrites` provenance (zero no-op records)
//! - `proxy.mode = "passthrough"` verbatim forwarding + explicit `--host-header` override
//! - Opt-in `rewrite_html` (plain + gzip + ETag strip + clean skip on `br`) & `upgrade_insecure` CSP
//! - Query-stripped, loopback-only, persistently dismissible mixed-content warnings

use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use flate2::Compression;
use flate2::write::GzEncoder;
use telpora_client::daemon::store::DaemonStateStore;
use telpora_client::inspector::{Inspector, ProxyRewritePhase, ProxyRewriteTarget};
use telpora_client::toml_lint::{TomlSchemaKind, TomlSeverity, validate_toml};
use telpora_client::tunnel::config::{
    LocalHttpsMode, ProjectConfig, ProxyConfig, ProxyConfigOverride, ProxyMode,
};
use telpora_client::tunnel::forwarder::{
    HostHeaderMode, LocalTarget, TunnelRouteTable, build_local_http_client,
    format_rfc7239_forwarded, handle_stream,
};
use telpora_client::tunnel::proxy_warnings::{ProxyWarningPayload, framework_proxy_fix};
use telpora_protocol::{StreamHeader, StreamKind};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;

async fn send_through_forwarder(
    raw_http_req: &str,
    stream_header: StreamHeader,
    table: TunnelRouteTable,
    inspector: Option<Inspector>,
) -> String {
    let (mut client_io, server_io) = tokio::io::duplex(64 * 1024);
    let http_client = build_local_http_client();
    let handle = tokio::spawn(async move {
        handle_stream(server_io, stream_header, table, inspector, http_client).await;
    });

    client_io.write_all(raw_http_req.as_bytes()).await.unwrap();
    client_io.flush().await.unwrap();

    let mut resp_bytes = Vec::new();
    client_io.read_to_end(&mut resp_bytes).await.unwrap();
    let _ = handle.await;
    String::from_utf8_lossy(&resp_bytes).into_owned()
}

fn https_stream_header(client_ip: &str, host: &str) -> StreamHeader {
    StreamHeader {
        route_id: "rt_proxy".to_owned(),
        kind: StreamKind::Http,
        host: Some(host.to_owned()),
        client_ip: client_ip.to_owned(),
        tls_sni: Some(host.to_owned()),
        trace_id: Uuid::new_v4(),
    }
}

#[test]
fn proxy_config_partial_override_precedence_and_toml_lint() {
    let toml_src = r#"
name = "demo"

[proxy]
local_https = "never"
rewrite_headers = false
warnings = false

[tunnels.app]
target = "8000"

[tunnels.app.proxy]
rewrite_html = true
"#;

    // 1. Partial tunnel override must inherit unset fields from [proxy], not reset them to defaults.
    let cfg = ProjectConfig::parse_toml(toml_src).expect("valid telpora.toml");
    let app = cfg.tunnels.get("app").unwrap();
    let resolved_tunnel = ProxyConfig::resolve(&cfg.proxy, app.proxy.as_ref(), None);
    assert_eq!(resolved_tunnel.mode, ProxyMode::Smart);
    assert_eq!(resolved_tunnel.local_https, LocalHttpsMode::Never);
    assert!(!resolved_tunnel.rewrite_headers);
    assert!(resolved_tunnel.rewrite_html);
    assert!(!resolved_tunnel.upgrade_insecure);
    assert!(!resolved_tunnel.warnings);

    // 2. CLI override beats tunnel > project > defaults.
    let cli = ProxyConfigOverride {
        rewrite_headers: Some(true),
        upgrade_insecure: Some(true),
        ..Default::default()
    };
    let resolved_cli = ProxyConfig::resolve(&cfg.proxy, app.proxy.as_ref(), Some(&cli));
    assert!(resolved_cli.rewrite_headers);
    assert!(resolved_cli.rewrite_html);
    assert!(resolved_cli.upgrade_insecure);
    assert_eq!(resolved_cli.local_https, LocalHttpsMode::Never);

    // 3. toml_lint accepts valid [proxy] & [tunnels.<name>.proxy] with zero errors.
    let lint_ok = validate_toml(TomlSchemaKind::Stack, toml_src);
    assert!(
        lint_ok.iter().all(|d| d.severity != TomlSeverity::Error),
        "unexpected lint errors: {lint_ok:?}"
    );

    // 4. toml_lint rejects unknown keys & invalid enum values in [proxy].
    let bad_toml = r#"
[proxy]
mode = "bogus"
unknown_flag = true

[tunnels.app]
target = "8000"
"#;
    let lint_bad = validate_toml(TomlSchemaKind::Stack, bad_toml);
    assert!(
        lint_bad.iter().any(|d| d.severity == TomlSeverity::Error),
        "expected lint errors for invalid [proxy] config"
    );
}

#[tokio::test]
async fn local_https_respects_explicit_http_and_modes() {
    // 1. Explicit http:// is NEVER overridden even if local_https = "always" or "auto".
    for mode in [LocalHttpsMode::Auto, LocalHttpsMode::Always] {
        let mut explicit = LocalTarget::parse_with_proxy(
            "http://kitchen.test",
            HostHeaderMode::Rewrite,
            false,
            Vec::new(),
            Vec::new(),
            false,
            ProxyConfig {
                local_https: mode,
                ..Default::default()
            },
        )
        .unwrap();
        explicit.probe_local_https_if_auto().await;
        assert_eq!(explicit.scheme, "http");
        assert_eq!(explicit.port, 80);
        assert!(explicit.explicit_scheme);
        assert!(!explicit.local_https_detected);
    }

    // 2. Bare hostname with local_https = "always" selects https://.
    let always = LocalTarget::parse_with_proxy(
        "kitchen.test",
        HostHeaderMode::Rewrite,
        false,
        Vec::new(),
        Vec::new(),
        false,
        ProxyConfig {
            local_https: LocalHttpsMode::Always,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(always.scheme, "https");
    assert_eq!(always.port, 443);

    // 3. Bare hostname with local_https = "never" stays on http://.
    let never = LocalTarget::parse_with_proxy(
        "kitchen.test",
        HostHeaderMode::Rewrite,
        false,
        Vec::new(),
        Vec::new(),
        false,
        ProxyConfig {
            local_https: LocalHttpsMode::Never,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(never.scheme, "http");
    assert_eq!(never.port, 80);

    // 4. RFC 7239 IPv6 & port quoting.
    assert_eq!(
        format_rfc7239_forwarded("2001:db8::1", Some("demo.tlpr.cc:8443"), "https"),
        "for=\"[2001:db8::1]\";host=\"demo.tlpr.cc:8443\";proto=https"
    );
}

#[tokio::test]
async fn forwarded_spoof_strip_replaces_xff_and_records_provenance() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let seen_clone = Arc::clone(&seen);

    let app = Router::new().route(
        "/echo",
        get(move |headers: HeaderMap| {
            let seen_inner = Arc::clone(&seen_clone);
            async move {
                let mut guard = seen_inner.lock().unwrap();
                for (k, v) in &headers {
                    guard.push((
                        k.as_str().to_owned(),
                        v.to_str().unwrap_or_default().to_owned(),
                    ));
                }
                "ok"
            }
        }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let target = Arc::new(LocalTarget::parse(&addr.to_string(), false).unwrap());
    let table = TunnelRouteTable::single("scope:spoof", target);
    let inspector = Inspector::new(32);

    let raw_req = concat!(
        "GET /echo HTTP/1.1\r\n",
        "Host: demo.tlpr.cc\r\n",
        "Forwarded: for=1.2.3.4;proto=http;host=evil.example\r\n",
        "X-Forwarded-For: 1.2.3.4, 5.6.7.8\r\n",
        "X-Forwarded-Proto: http\r\n",
        "X-Forwarded-Host: evil.example\r\n",
        "Connection: close\r\n\r\n"
    );
    let resp = send_through_forwarder(
        raw_req,
        https_stream_header("2001:db8::42", "demo.tlpr.cc"),
        table,
        Some(inspector.clone()),
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "resp: {resp}");

    let received = seen.lock().unwrap().clone();
    let get_vals = |name: &str| -> Vec<String> {
        received
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
            .collect()
    };

    // X-Forwarded-For must be REPLACED, never appended to spoofed visitor IPs.
    assert_eq!(get_vals("x-forwarded-for"), vec!["2001:db8::42"]);
    assert_eq!(get_vals("x-forwarded-proto"), vec!["https"]);
    assert_eq!(get_vals("x-forwarded-host"), vec!["demo.tlpr.cc"]);
    assert_eq!(get_vals("x-forwarded-ssl"), vec!["on"]);
    assert_eq!(
        get_vals("forwarded"),
        vec!["for=\"[2001:db8::42]\";host=demo.tlpr.cc;proto=https"]
    );

    // Inspector must record original vs rewritten diffs for the replaced spoofed headers.
    let entries = inspector.list();
    assert_eq!(entries.len(), 1);
    let xff_rw = entries[0]
        .proxy_rewrites
        .iter()
        .find(|r| r.phase == ProxyRewritePhase::Request && r.name == "x-forwarded-for")
        .expect("expected x-forwarded-for rewrite record");
    assert_eq!(xff_rw.original.as_deref(), Some("1.2.3.4, 5.6.7.8"));
    assert_eq!(xff_rw.rewritten.as_deref(), Some("2001:db8::42"));
}

#[tokio::test]
async fn response_headers_upgrade_same_host_even_when_preserve_and_skip_noops() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let app = Router::new().route(
        "/login",
        get(|| async {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::LOCATION,
                HeaderValue::from_static("http://demo.tlpr.cc/dashboard?tab=1"),
            );
            headers.insert(
                header::LINK,
                HeaderValue::from_static(
                    "<http://demo.tlpr.cc/build/app.css>; rel=\"preload\"; as=\"style\", <http://cdn.external.test/font.woff2>; rel=\"preload\"",
                ),
            );
            headers.append(
                header::SET_COOKIE,
                HeaderValue::from_static("session=abc; Path=/; HttpOnly"),
            );
            headers.append(
                header::SET_COOKIE,
                HeaderValue::from_static("already_sec=xyz; Path=/; Secure; HttpOnly"),
            );
            (StatusCode::FOUND, headers, "")
        }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // HostHeaderMode::Preserve makes effective_host == pub_host (the exact bug case we fixed!).
    let target = Arc::new(
        LocalTarget::parse_with_proxy(
            &addr.to_string(),
            HostHeaderMode::Preserve,
            true,
            Vec::new(),
            Vec::new(),
            false,
            ProxyConfig::default(),
        )
        .unwrap(),
    );
    let table = TunnelRouteTable::single("scope:resp", target);
    let inspector = Inspector::new(32);

    let raw_req = "GET /login HTTP/1.1\r\nHost: demo.tlpr.cc\r\nConnection: close\r\n\r\n";
    let resp = send_through_forwarder(
        raw_req,
        https_stream_header("203.0.113.5", "demo.tlpr.cc"),
        table,
        Some(inspector.clone()),
    )
    .await;

    assert!(
        resp.contains("location: https://demo.tlpr.cc/dashboard?tab=1\r\n"),
        "expected upgraded Location: {resp}"
    );
    assert!(
        resp.contains(
            "<https://demo.tlpr.cc/build/app.css>; rel=\"preload\"; as=\"style\", <http://cdn.external.test/font.woff2>; rel=\"preload\""
        ),
        "expected same-host Link upgrade without touching external CDN: {resp}"
    );
    assert!(
        resp.contains("set-cookie: session=abc; Path=/; HttpOnly; Secure\r\n"),
        "expected Secure appended to non-secure cookie: {resp}"
    );

    let entries = inspector.list();
    let resp_rewrites: Vec<_> = entries[0]
        .proxy_rewrites
        .iter()
        .filter(|r| r.phase == ProxyRewritePhase::Response)
        .collect();
    // Exactly 3 response rewrites: location, link, and the 1 non-secure cookie (already_sec cookie is a no-op -> NOT recorded!).
    assert_eq!(resp_rewrites.len(), 3, "resp_rewrites: {resp_rewrites:?}");
    let cookie_rewrites: Vec<_> = resp_rewrites
        .iter()
        .filter(|r| r.name == "set-cookie")
        .collect();
    assert_eq!(cookie_rewrites.len(), 1);
    assert_eq!(
        cookie_rewrites[0].original.as_deref(),
        Some("session=abc; Path=/; HttpOnly")
    );
    assert_eq!(
        cookie_rewrites[0].rewritten.as_deref(),
        Some("session=abc; Path=/; HttpOnly; Secure")
    );
}

#[tokio::test]
async fn passthrough_mode_forwards_verbatim_and_respects_explicit_host_header() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_host = Arc::new(Mutex::new(String::new()));
    let seen_host_clone = Arc::clone(&seen_host);

    let app = Router::new().route(
        "/raw",
        get(move |headers: HeaderMap| {
            let host_out = Arc::clone(&seen_host_clone);
            async move {
                *host_out.lock().unwrap() = headers
                    .get(header::HOST)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_owned();
                let mut rh = HeaderMap::new();
                rh.insert(
                    header::LINK,
                    HeaderValue::from_static("<http://demo.tlpr.cc/a.css>; rel=\"preload\""),
                );
                rh.insert(
                    header::SET_COOKIE,
                    HeaderValue::from_static("raw=1; Path=/"),
                );
                (StatusCode::OK, rh, "raw-body")
            }
        }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // 1. Default passthrough -> Host defaults to Preserve, zero rewrites, zero proxy_rewrites.
    let pt_target = Arc::new(
        LocalTarget::parse_with_proxy(
            &addr.to_string(),
            HostHeaderMode::Rewrite,
            false,
            Vec::new(),
            Vec::new(),
            false,
            ProxyConfig {
                mode: ProxyMode::Passthrough,
                ..Default::default()
            },
        )
        .unwrap(),
    );
    assert_eq!(pt_target.host_header, HostHeaderMode::Preserve);

    let inspector = Inspector::new(32);
    let resp = send_through_forwarder(
        "GET /raw HTTP/1.1\r\nHost: demo.tlpr.cc\r\nConnection: close\r\n\r\n",
        https_stream_header("203.0.113.5", "demo.tlpr.cc"),
        TunnelRouteTable::single("scope:pt", pt_target),
        Some(inspector.clone()),
    )
    .await;
    assert_eq!(*seen_host.lock().unwrap(), "demo.tlpr.cc");
    assert!(resp.contains("<http://demo.tlpr.cc/a.css>"));
    assert!(resp.contains("set-cookie: raw=1; Path=/\r\n"));
    let entries = inspector.list();
    assert!(
        entries[0].proxy_rewrites.is_empty(),
        "passthrough must record zero proxy_rewrites: {:?}",
        entries[0].proxy_rewrites
    );

    // 2. Explicit --host-header wins even in passthrough mode.
    let pt_custom = LocalTarget::parse_with_proxy(
        &addr.to_string(),
        HostHeaderMode::Custom("custom.local".to_owned()),
        true,
        Vec::new(),
        Vec::new(),
        false,
        ProxyConfig {
            mode: ProxyMode::Passthrough,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        pt_custom.host_header,
        HostHeaderMode::Custom("custom.local".to_owned())
    );
}

#[tokio::test]
async fn opt_in_html_rewrite_strips_etag_skips_brotli_and_respects_csp() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let app = Router::new()
        .route(
            "/gzip-page",
            get(|| async {
                let html = r#"<link href="http://demo.tlpr.cc/app.css"><a href="http://external.example/x">x</a><script>ws="ws://demo.tlpr.cc/ws"</script>"#;
                let mut enc = GzEncoder::new(Vec::new(), Compression::default());
                enc.write_all(html.as_bytes()).unwrap();
                let gz = enc.finish().unwrap();
                let mut h = HeaderMap::new();
                h.insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/html; charset=utf-8"),
                );
                h.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
                h.insert(header::ETAG, HeaderValue::from_static("\"v1-etag\""));
                (StatusCode::OK, h, gz).into_response()
            }),
        )
        .route(
            "/br-page",
            get(|| async {
                let fake_br = b"BROTLI_RAW_BYTES_UNTOUCHED".to_vec();
                let mut h = HeaderMap::new();
                h.insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/html; charset=utf-8"),
                );
                h.insert(header::CONTENT_ENCODING, HeaderValue::from_static("br"));
                h.insert(header::ETAG, HeaderValue::from_static("\"br-etag\""));
                h.insert(
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static("default-src 'self'"),
                );
                (StatusCode::OK, h, fake_br).into_response()
            }),
        );
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let target = Arc::new(
        LocalTarget::parse_with_proxy(
            &addr.to_string(),
            HostHeaderMode::Rewrite,
            false,
            Vec::new(),
            Vec::new(),
            false,
            ProxyConfig {
                rewrite_html: true,
                upgrade_insecure: true,
                ..Default::default()
            },
        )
        .unwrap(),
    );
    let inspector = Inspector::new(32);

    // 1. Gzipped HTML -> decompressed, same-host http:// & ws:// rewritten, external untouched, ETag stripped, CSP injected.
    let resp_gz = send_through_forwarder(
        "GET /gzip-page HTTP/1.1\r\nHost: demo.tlpr.cc\r\nConnection: close\r\n\r\n",
        https_stream_header("203.0.113.5", "demo.tlpr.cc"),
        TunnelRouteTable::single("scope:html", Arc::clone(&target)),
        Some(inspector.clone()),
    )
    .await;
    assert!(
        resp_gz.contains("https://demo.tlpr.cc/app.css"),
        "resp: {resp_gz}"
    );
    assert!(resp_gz.contains("wss://demo.tlpr.cc/ws"), "resp: {resp_gz}");
    assert!(
        resp_gz.contains("http://external.example/x"),
        "external must stay http: {resp_gz}"
    );
    assert!(
        !resp_gz.to_ascii_lowercase().contains("etag:"),
        "ETag must be stripped after HTML rewrite: {resp_gz}"
    );
    assert!(
        resp_gz.contains("content-security-policy: upgrade-insecure-requests\r\n"),
        "expected CSP injection when upstream omitted CSP: {resp_gz}"
    );

    // 2. Brotli HTML with existing CSP -> rewrite skipped cleanly (raw bytes + ETag preserved), existing CSP preserved.
    let resp_br = send_through_forwarder(
        "GET /br-page HTTP/1.1\r\nHost: demo.tlpr.cc\r\nConnection: close\r\n\r\n",
        https_stream_header("203.0.113.5", "demo.tlpr.cc"),
        TunnelRouteTable::single("scope:html", target),
        Some(inspector.clone()),
    )
    .await;
    assert!(
        resp_br.contains("BROTLI_RAW_BYTES_UNTOUCHED"),
        "resp: {resp_br}"
    );
    assert!(resp_br.contains("etag: \"br-etag\"\r\n"), "resp: {resp_br}");
    assert!(
        resp_br.contains("content-security-policy: default-src 'self'\r\n"),
        "existing CSP must not be overridden: {resp_br}"
    );
    assert!(
        !resp_br.contains("upgrade-insecure-requests"),
        "must not inject second CSP when upstream sent CSP: {resp_br}"
    );

    // Verify Body rewrite was recorded on the gzipped exchange.
    let entries = inspector.list();
    let gz_entry = entries.iter().find(|e| e.path == "/gzip-page").unwrap();
    assert!(
        gz_entry
            .proxy_rewrites
            .iter()
            .any(|r| r.target == ProxyRewriteTarget::Body)
    );
}

#[tokio::test]
async fn warnings_strip_query_use_loopback_fix_and_persist_dismissal() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let app = Router::new().route(
        "/",
        get(|| async {
            let mut h = HeaderMap::new();
            h.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            h.insert("x-inertia", HeaderValue::from_static("true"));
            let body = r#"<link rel="stylesheet" href="http://demo.tlpr.cc/build/app.css?token=super_secret_123#v1">"#;
            (StatusCode::OK, h, body)
        }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let emitted = Arc::new(Mutex::new(Vec::<ProxyWarningPayload>::new()));
    let emitted_clone = Arc::clone(&emitted);
    let target = Arc::new(LocalTarget::parse(&addr.to_string(), false).unwrap());
    let table = TunnelRouteTable::single("scope:warn", target).with_warning_context(
        "tun_warn_1",
        Some("/tmp/my-laravel-app".to_owned()),
        Some(Arc::new(move |w| {
            emitted_clone.lock().unwrap().push(w);
        })),
    );

    let _ = send_through_forwarder(
        "GET / HTTP/1.1\r\nHost: demo.tlpr.cc\r\nConnection: close\r\n\r\n",
        https_stream_header("203.0.113.5", "demo.tlpr.cc"),
        table,
        None,
    )
    .await;

    let warnings = emitted.lock().unwrap().clone();
    assert_eq!(warnings.len(), 1);
    let w = &warnings[0];
    assert_eq!(w.framework, "laravel");
    assert_eq!(w.sample_url, "http://demo.tlpr.cc/build/app.css");
    assert!(!w.sample_url.contains("super_secret_123"));
    assert!(w.fix_snippet.contains("127.0.0.1"));
    assert!(!w.fix_snippet.contains("'*'"));

    // Verify persistent dismissal across DaemonStateStore reload.
    let tmp = tempfile::tempdir().unwrap();
    let state_path = tmp.path().join("state.json");
    let store = DaemonStateStore::load(&state_path).unwrap();
    assert!(!store.is_warning_dismissed(&w.dismiss_key));
    assert!(store.dismiss_warning(&w.dismiss_key).unwrap());
    assert!(store.is_warning_dismissed(&w.dismiss_key));

    let reloaded = DaemonStateStore::load(&state_path).unwrap();
    assert!(reloaded.is_warning_dismissed(&w.dismiss_key));
    assert_eq!(
        reloaded.list_dismissed_warnings(),
        vec![w.dismiss_key.clone()]
    );

    // Verify all framework fixes never recommend wildcard trustProxies('*').
    for fw in [
        "laravel",
        "symfony",
        "django",
        "rails",
        "wordpress",
        "express",
        "generic",
    ] {
        let fix = framework_proxy_fix(Some(fw));
        assert!(!fix.fix_snippet.contains("'*'") && !fix.fix_snippet.contains("\"*\""));
    }
}
