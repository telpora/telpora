//! Shared Telpora client engine: unified `telporad` daemon, multi-profile Keychain,
//! discovery, local HTTP/WS/SSE forwarder, Inspector & Intercept (Breakpoints/Mocks/Diff/Exporters),
//! 16 TOML decoders, auto-detection, static server, CLI installer, verified updater,
//! BYOK AI Copilot, and Local MCP v2.

pub mod ai_copilot;
pub mod api_client;
pub mod cli_installer;
pub mod daemon;
pub mod decoder;
pub mod detect;
pub mod discovery;
pub mod inspector;
pub mod keychain;
pub mod mcp;
pub mod oauth;
pub mod profile;
pub mod stacks;
pub mod static_server;
pub mod targets;
pub mod toml_lint;
pub mod tunnel;
pub mod updater;

pub use telpora_protocol as protocol;

/// Effective release version reported by CLI, daemon, MCP, and Desktop diagnostics.
///
/// Honors compile-time `TELPORA_BUILD_VERSION` (injected by CI from the Git tag) without
/// mutating `Cargo.lock`, falling back to `CARGO_PKG_VERSION`.
pub const BUILD_VERSION: &str = match option_env!("TELPORA_BUILD_VERSION") {
    Some(v) if !v.is_empty() => v,
    _ => env!("CARGO_PKG_VERSION"),
};

/// Version of the wire protocol spoken by this client library.
#[must_use]
pub const fn protocol_version() -> u16 {
    protocol::VERSION
}

/// Unified client library error type.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid URL: {0}")]
    InvalidUrl(String),

    #[error("profile '{0}' not found")]
    ProfileNotFound(String),

    #[error(
        "token host mismatch: profile is bound to '{expected}', refusing to send to '{actual}'"
    )]
    ServerMismatch { expected: String, actual: String },

    #[error("keychain error: {0}")]
    Keychain(String),

    #[error("token policy violation: {0}")]
    TokenPolicy(String),

    #[error("MCP security policy violation: {0}")]
    McpPolicy(String),

    #[error("discovery HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("unexpected server response (HTTP {status}): {body}")]
    ServerResponse { status: u16, body: String },

    #[error("device flow error: {0}")]
    DeviceFlow(String),

    #[error("tunnel connection error: {0}")]
    Tunnel(String),

    #[error("tunnel session rejected ({code:?}): {message}")]
    Rejected {
        code: telpora_protocol::RejectCode,
        message: String,
        retry_after_secs: Option<u32>,
    },

    #[error("inspector error: {0}")]
    Inspector(String),

    #[error("webhook decoder error: {0}")]
    Decoder(String),

    #[error("daemon error: {0}")]
    Daemon(String),

    #[error("protocol error: {0}")]
    Protocol(#[from] telpora_protocol::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("toml serialization error: {0}")]
    TomlSer(#[from] toml::ser::Error),

    #[error("toml deserialization error: {0}")]
    TomlDe(#[from] toml::de::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Convenience result alias for `telpora-client`.
pub type Result<T> = std::result::Result<T, Error>;

/// Resolves the canonical Telpora configuration directory, honoring `TELPORA_CONFIG_DIR`
/// before falling back to `<OS config_dir>/telpora`.
pub fn resolve_config_dir() -> Result<std::path::PathBuf> {
    if let Ok(override_dir) = std::env::var("TELPORA_CONFIG_DIR")
        && !override_dir.trim().is_empty()
    {
        return Ok(std::path::PathBuf::from(override_dir.trim()));
    }
    let base = dirs::config_dir()
        .ok_or_else(|| Error::Io(std::io::Error::other("could not resolve OS config dir")))?;
    Ok(base.join(profile::CONFIG_DIR_NAME))
}

/// Strips Windows' verbatim `\\?\` or `\\?\UNC\` prefix from a string path if present.
#[must_use]
pub fn clean_path_str(raw: &str) -> String {
    #[cfg(windows)]
    {
        if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{unc}");
        }
        if let Some(stripped) = raw.strip_prefix(r"\\?\") {
            return stripped.to_owned();
        }
    }
    raw.to_owned()
}

/// Canonicalizes `path` while stripping Windows' verbatim `\\?\` / `\\?\UNC\` prefix so paths
/// remain compatible with external tools, IPC payloads, `schtasks`, and UI display.
#[must_use]
pub fn clean_canonical(path: std::path::PathBuf) -> std::path::PathBuf {
    let resolved = path.canonicalize().unwrap_or(path);
    #[cfg(windows)]
    {
        let cleaned = clean_path_str(&resolved.to_string_lossy());
        std::path::PathBuf::from(cleaned)
    }
    #[cfg(not(windows))]
    resolved
}

/// Returns `true` when `raw` appears to be a filesystem path (relative, POSIX root,
/// Windows drive prefix like `C:\` or `C:/`, or UNC `\\server\share`) rather than a port or URL.
#[must_use]
pub fn looks_like_filesystem_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains("://") {
        return false;
    }
    if trimmed.starts_with('.')
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.starts_with("~/")
        || trimmed.starts_with(r"~\")
        || trimmed.contains('\\')
    {
        return true;
    }
    let bytes = trimmed.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
}

/// Normalizes a filesystem path for cross-platform equality checks (resolves symlinks where
/// possible, strips Windows `\\?\` prefix, and folds ASCII case on Windows).
#[must_use]
pub fn normalize_path_for_cmp(path: &std::path::Path) -> String {
    let cleaned = clean_canonical(path.to_path_buf());
    let s = cleaned.to_string_lossy().into_owned();
    #[cfg(windows)]
    {
        s.trim_end_matches(['\\', '/']).to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        if s == "/" {
            s
        } else {
            s.trim_end_matches('/').to_owned()
        }
    }
}

/// Returns the local machine's hostname via OS syscall, with env fallbacks.
#[must_use]
pub fn os_hostname() -> Option<String> {
    let raw = gethostname::gethostname();
    if let Some(name) = raw.to_str().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(name.to_owned());
    }
    std::env::var("HOSTNAME")
        .ok()
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// Renames `src` to `dst`, retrying briefly on Windows transient `PermissionDenied`
/// / sharing violations caused by antivirus scanners or concurrent file readers.
pub fn rename_with_retry(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        for attempt in 0..10 {
            match std::fs::rename(src, dst) {
                Ok(()) => return Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied && attempt < 9 => {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
                Err(err) => return Err(err),
            }
        }
    }
    std::fs::rename(src, dst)
}

/// Atomically writes a configuration file via same-directory temp file + `sync_all` + rename.
pub fn write_config_file_atomic(path: &std::path::Path, content: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| Error::Io(std::io::Error::other("config path has no parent directory")))?;
    std::fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("telpora-cfg");
    let tmp_name = format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    );
    let tmp_path = parent.join(tmp_name);

    let write_res: std::io::Result<()> = (|| {
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp_path)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        rename_with_retry(&tmp_path, path)?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    write_res.map_err(Error::from)
}

/// Awaits OS termination signals (`SIGINT` / `Ctrl+C`, plus `SIGTERM` on Unix and
/// console close/logoff/shutdown on Windows).
/// Scrubs Telpora API/OAuth/MCP/refresh tokens from strings before telemetry export.
#[must_use]
pub fn redact_secrets_for_sentry(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while !rest.is_empty() {
        let next_pos = ["tlp_usr_", "tlp_ci_", "tlp_mcp_", "tlp_srv_", "tlp_rfr_"]
            .iter()
            .filter_map(|p| rest.find(p))
            .min();
        match next_pos {
            Some(idx) => {
                out.push_str(&rest[..idx]);
                out.push_str("[REDACTED_TOKEN]");
                let after = &rest[idx..];
                let end = after
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                    .unwrap_or(after.len());
                rest = &after[end..];
            }
            None => {
                out.push_str(rest);
                break;
            }
        }
    }
    out
}

pub async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = signal(SignalKind::terminate()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async {
                if let Some(ref mut sig) = sigterm {
                    sig.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }

    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_c, ctrl_close, ctrl_logoff, ctrl_shutdown};
        let mut sig_c = ctrl_c().ok();
        let mut sig_close = ctrl_close().ok();
        let mut sig_logoff = ctrl_logoff().ok();
        let mut sig_shutdown = ctrl_shutdown().ok();
        tokio::select! {
            _ = async {
                if let Some(ref mut s) = sig_c {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
            _ = async {
                if let Some(ref mut s) = sig_close {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
            _ = async {
                if let Some(ref mut s) = sig_logoff {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
            _ = async {
                if let Some(ref mut s) = sig_shutdown {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
