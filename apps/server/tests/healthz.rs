use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use telpora_server::App;
use telpora_server::config::{Config, TlsMode};
use tower::ServiceExt;

#[tokio::test]
async fn healthz_returns_200_with_status_and_version() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cfg = Config {
        base_domain: "tunnel.test".into(),
        data_dir: dir.path().to_path_buf(),
        tls_mode: TlsMode::Proxy,
        bind: "127.0.0.1:0".parse().expect("bind addr"),
        http_bind: None,
        ..Config::default()
    };
    let app = App::build(cfg).await.expect("build server app");
    let resp = app
        .router()
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("oneshot");

    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).expect("json body");
    assert_eq!(json["status"], "ok");
    assert!(
        json["version"].as_str().is_some_and(|v| !v.is_empty()),
        "healthz must report non-empty version"
    );
}
