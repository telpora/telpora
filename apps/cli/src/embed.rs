//! Embedded `@telpora/inspector` Preact SPA (`rust-embed`) merged with the live
//! `telpora_client::inspector::Inspector` JSON API router.

use axum::Router;
use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use rust_embed::RustEmbed;
use telpora_client::inspector::Inspector;

#[derive(RustEmbed)]
#[folder = "../inspector/dist"]
#[allow_missing = true]
struct InspectorAssets;

const FALLBACK_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <title>Telpora Inspector</title>
</head>
<body style="font-family: system-ui, sans-serif; background: #101010; color: #f9f9f9; padding: 2rem;">
  <h1 style="color: #c4e58a;">Telpora Inspector</h1>
  <p>Inspector API is running at <code>/_inspector/api/requests</code>.</p>
</body>
</html>
"#;

/// Returns just the embedded SPA fallback router (merged into `telporad`'s Inspector HTTP listener).
pub fn inspector_spa_router() -> Router {
    Router::new().fallback(serve_embedded_spa)
}

/// Builds the full local Inspector Axum router serving both `/_inspector/api/*`
/// and the embedded `@telpora/inspector` Preact SPA.
pub fn inspector_router(inspector: &Inspector, default_replay_target: Option<String>) -> Router {
    inspector
        .router(default_replay_target)
        .fallback(serve_embedded_spa)
}

async fn serve_embedded_spa(uri: Uri) -> Response {
    let raw_path = uri.path().trim_start_matches('/');
    let requested = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    if let Some(asset) = InspectorAssets::get(requested) {
        return asset_response(requested, asset.data.into_owned());
    }

    // SPA client-side route fallback to `index.html`.
    if let Some(index) = InspectorAssets::get("index.html") {
        return asset_response("index.html", index.data.into_owned());
    }

    (StatusCode::OK, Html(FALLBACK_HTML)).into_response()
}

fn asset_response(path: &str, bytes: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mut resp = Response::new(Body::from(bytes));
    *resp.status_mut() = StatusCode::OK;
    if let Ok(ct) = HeaderValue::from_str(mime.as_ref()) {
        resp.headers_mut().insert(CONTENT_TYPE, ct);
    }
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    resp.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static(cache));
    resp
}
