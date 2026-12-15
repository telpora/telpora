//! Embedded local HTTP static directory server for `telpora share ./dist [--spa] [--dir-listing]`.

use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use tokio::fs;
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

/// Configuration for the embedded local static directory server.
#[derive(Debug, Clone)]
pub struct StaticServerOptions {
    pub root: PathBuf,
    pub spa: bool,
    pub dir_listing: bool,
}

/// Running handle for an embedded static directory server. Dropping or calling `shutdown` stops it.
pub struct StaticServerHandle {
    addr: SocketAddr,
    cancel: CancellationToken,
}

impl StaticServerHandle {
    /// Returns the local HTTP URL (`http://127.0.0.1:<port>`).
    #[must_use]
    pub fn local_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Returns the bound loopback socket address.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Gracefully shuts down the static directory server.
    pub fn shutdown(&self) {
        self.cancel.cancel();
    }
}

impl Drop for StaticServerHandle {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

struct StaticState {
    root: PathBuf,
    spa: bool,
    dir_listing: bool,
}

/// Starts a local loopback static file server for `opts.root`.
pub async fn start_static_server(opts: StaticServerOptions) -> std::io::Result<StaticServerHandle> {
    let canonical_root = fs::canonicalize(&opts.root).await?;
    if !canonical_root.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{} is not a directory", opts.root.display()),
        ));
    }

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let cancel = CancellationToken::new();
    let shutdown_token = cancel.clone();

    let state = Arc::new(StaticState {
        root: canonical_root,
        spa: opts.spa,
        dir_listing: opts.dir_listing,
    });

    let app = Router::new()
        .fallback(serve_static_request)
        .with_state(state);

    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                shutdown_token.cancelled().await;
            })
            .await;
    });

    Ok(StaticServerHandle { addr, cancel })
}

async fn serve_static_request(State(state): State<Arc<StaticState>>, req: Request) -> Response {
    let raw_path = req.uri().path();
    let Some(rel_path) = sanitize_url_path(raw_path) else {
        return (StatusCode::BAD_REQUEST, "invalid path").into_response();
    };

    let candidate = state.root.join(&rel_path);

    if candidate.is_file() {
        return serve_file(&state.root, &candidate).await;
    }

    if candidate.is_dir() {
        let index = candidate.join("index.html");
        if index.is_file() {
            return serve_file(&state.root, &index).await;
        }
        if state.dir_listing {
            return render_dir_listing(&state.root, raw_path, &candidate).await;
        }
    }

    if state.spa {
        let spa_index = state.root.join("index.html");
        if spa_index.is_file() {
            return serve_file(&state.root, &spa_index).await;
        }
    }

    (StatusCode::NOT_FOUND, "not found").into_response()
}

fn percent_decode_utf8(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(u8::try_from((hi << 4) | lo).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn percent_encode_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(b));
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn sanitize_url_path(raw_path: &str) -> Option<PathBuf> {
    let decoded = percent_decode_utf8(raw_path)?;
    if decoded.contains('\0') || decoded.contains('\\') {
        return None;
    }
    let trimmed = decoded.trim_start_matches('/');
    let mut out = PathBuf::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains('\0') || seg.contains('\\') {
            return None;
        }
        for comp in Path::new(seg).components() {
            match comp {
                Component::Normal(s) => out.push(s),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
            }
        }
    }
    Some(out)
}

/// Defense-in-depth sensitive path check (`POST-C5`): refuses dotfiles (except `.well-known`)
/// and credential/key files at any depth under the static root.
fn is_sensitive_relative_path(root: &Path, canon: &Path) -> bool {
    let Ok(rel) = canon.strip_prefix(root) else {
        return true;
    };
    for comp in rel.components() {
        if let Component::Normal(os_name) = comp {
            let name = os_name.to_string_lossy();
            let lower = name.to_ascii_lowercase();
            if lower.starts_with('.') && lower != ".well-known" {
                return true;
            }
            if matches!(
                lower.as_str(),
                "credentials.toml"
                    | "mcp-oob.secret"
                    | "profiles.toml"
                    | "mcp-allowlist.toml"
                    | "id_rsa"
                    | "id_ed25519"
                    | "id_ecdsa"
                    | "id_dsa"
            ) || lower.ends_with(".pem")
                || lower.ends_with(".key")
                || lower.ends_with(".p12")
                || lower.ends_with(".pfx")
            {
                return true;
            }
        }
    }
    false
}

async fn serve_file(root: &Path, path: &Path) -> Response {
    let Ok(canon) = fs::canonicalize(path).await else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    if !canon.starts_with(root) || is_sensitive_relative_path(root, &canon) {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    let Ok(file) = fs::File::open(&canon).await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "failed opening file").into_response();
    };
    let content_len = file.metadata().await.ok().map(|m| m.len());
    // Stream file in 64 KiB chunks instead of buffering the entire file in RAM.
    let stream = futures_util::stream::try_unfold(file, |mut f| async move {
        let mut buf = vec![0u8; 64 * 1024];
        match f.read(&mut buf).await {
            Ok(0) => Ok(None),
            Ok(n) => {
                buf.truncate(n);
                Ok(Some((Bytes::from(buf), f)))
            }
            Err(err) => Err(err),
        }
    });
    let mime = mime_guess::from_path(&canon).first_or_octet_stream();
    let mut resp = Response::new(Body::from_stream(stream));
    *resp.status_mut() = StatusCode::OK;
    if let Ok(val) = HeaderValue::from_str(mime.as_ref()) {
        resp.headers_mut().insert(header::CONTENT_TYPE, val);
    }
    if let Some(len) = content_len
        && let Ok(val) = HeaderValue::from_str(&len.to_string())
    {
        resp.headers_mut().insert(header::CONTENT_LENGTH, val);
    }
    resp
}

async fn render_dir_listing(root: &Path, url_path: &str, dir: &Path) -> Response {
    let Ok(canon) = fs::canonicalize(dir).await else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    if !canon.starts_with(root) {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    let Ok(mut rd) = fs::read_dir(&canon).await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "failed reading dir").into_response();
    };
    let mut entries = Vec::new();
    while let Ok(Some(entry)) = rd.next_entry().await {
        let Ok(entry_canon) = fs::canonicalize(entry.path()).await else {
            continue;
        };
        if !entry_canon.starts_with(root) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let is_dir = fs::metadata(&entry_canon)
            .await
            .map(|m| m.is_dir())
            .unwrap_or(false);
        entries.push((name, is_dir));
    }
    entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    // Normalize leading slashes so protocol-relative paths (`//evil.com/`) never generate
    // external links in the directory listing.
    let normalized_url_path = format!("/{}", url_path.trim_start_matches('/'));
    let decoded_base =
        percent_decode_utf8(&normalized_url_path).unwrap_or_else(|| normalized_url_path.clone());
    let base_display = if decoded_base.ends_with('/') {
        decoded_base
    } else {
        format!("{decoded_base}/")
    };
    let base_href = if normalized_url_path.ends_with('/') {
        normalized_url_path
    } else {
        format!("{normalized_url_path}/")
    };

    let mut html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Index of {escaped_base}</title>\
         <style>body{{font-family:ui-monospace,monospace;padding:24px;background:#101010;color:#f9f9f9}}\
         a{{color:#c4e58a;text-decoration:none}}li{{margin:6px 0}}</style></head><body>\
         <h1>Index of {escaped_base}</h1><ul>",
        escaped_base = escape_html(&base_display)
    );
    if base_href != "/" {
        html.push_str("<li><a href=\"../\">../</a></li>");
    }
    for (name, is_dir) in entries {
        let suffix = if is_dir { "/" } else { "" };
        let label = format!("{name}{suffix}");
        let encoded = format!("{}{suffix}", percent_encode_segment(&name));
        html.push_str(&format!(
            "<li><a href=\"{href}\">{text}</a></li>",
            href = escape_html(&format!("{base_href}{encoded}")),
            text = escape_html(&label)
        ));
    }
    html.push_str("</ul></body></html>");

    let mut resp = Response::new(Body::from(html));
    *resp.status_mut() = StatusCode::OK;
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    resp
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
