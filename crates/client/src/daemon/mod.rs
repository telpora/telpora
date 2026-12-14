//! Unified always-external local daemon (`telporad`) shared by CLI, Desktop Workbench,
//! Embedded Local Web Inspector, and Local MCP Server (`D19`).

pub mod client;
pub mod protocol;
pub mod refresh;
pub mod server;
pub mod service;
pub mod store;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
static LOG_WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Returns the platform directory used to store `telporad.sock`, metadata, persisted state,
/// Vite crash-recovery journal, and rotating runtime logs.
pub fn daemon_dir() -> Result<PathBuf, String> {
    if let Ok(override_dir) = std::env::var("TELPORA_DAEMON_DIR")
        && !override_dir.trim().is_empty()
    {
        return Ok(PathBuf::from(override_dir));
    }

    if let Ok(config_dir) = std::env::var("TELPORA_CONFIG_DIR")
        && !config_dir.trim().is_empty()
    {
        return Ok(PathBuf::from(config_dir));
    }

    let base = dirs::config_dir()
        .or_else(dirs::data_local_dir)
        .or_else(dirs::state_dir)
        .ok_or_else(|| "Unable to determine local state directory.".to_owned())?;

    Ok(base.join("telpora"))
}

/// Returns the Unix domain socket path for `dir` (stays safely below macOS's 104-byte `sun_path` cap).
#[must_use]
pub fn socket_path_in(dir: &Path) -> PathBuf {
    let candidate = dir.join("telporad.sock");
    #[cfg(unix)]
    {
        if candidate.as_os_str().len() > 96 {
            use sha2::{Digest, Sha256};
            let user_tag = std::env::var("USER")
                .or_else(|_| std::env::var("LOGNAME"))
                .unwrap_or_else(|_| "user".to_owned());
            let mut hasher = Sha256::new();
            hasher.update(dir.to_string_lossy().as_bytes());
            hasher.update(b":");
            hasher.update(user_tag.as_bytes());
            let hash = hex::encode(hasher.finalize());
            let short = &hash[..12];
            let runtime_base = std::env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(dirs::runtime_dir)
                .unwrap_or_else(std::env::temp_dir);
            let subdir = runtime_base.join(format!("telpora-{short}"));
            let sock = subdir.join("t.sock");
            if sock.as_os_str().len() <= 96 {
                return sock;
            }
            // Always use a per-user private subdirectory under /tmp (never directly in /tmp
            // so `ensure_private_dir` never attempts `chmod 0700 /tmp`).
            return PathBuf::from(format!("/tmp/tlp-{short}/t.sock"));
        }
    }
    candidate
}

/// Returns the default Unix domain socket path.
pub fn socket_path() -> Result<PathBuf, String> {
    Ok(socket_path_in(&daemon_dir()?))
}

/// Returns the daemon runtime metadata file path (`telporad.json`).
pub fn meta_path() -> Result<PathBuf, String> {
    Ok(daemon_dir()?.join("telporad.json"))
}

/// Returns the persisted daemon state file path (`state.json`).
pub fn state_path() -> Result<PathBuf, String> {
    Ok(daemon_dir()?.join("state.json"))
}

/// Returns the Vite `public/hot` crash-recovery journal path.
pub fn vite_journal_path() -> Result<PathBuf, String> {
    Ok(daemon_dir()?.join("vite-hot-journal.json"))
}

/// Returns the rotating daemon log file path (`logs/telporad.log`).
pub fn log_file_path() -> Result<PathBuf, String> {
    Ok(daemon_dir()?.join("logs").join("telporad.log"))
}

/// Creates `dir` and restricts Unix permissions to `0o700`.
/// Never modifies permissions on shared system temp roots (`/tmp`, `/var/tmp`).
pub fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    if dir == Path::new("/tmp") || dir == Path::new("/var/tmp") || dir == Path::new("/private/tmp")
    {
        return Err(format!(
            "Refusing to chmod shared system temp directory {}",
            dir.display()
        ));
    }
    fs::create_dir_all(dir).map_err(|e| format!("Failed creating {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("Failed setting permissions on {}: {e}", dir.display()))?;
    }
    Ok(())
}

/// Atomically writes a sensitive file with `0o600` permissions on Unix via
/// create-temp -> write -> `sync_all` -> rename.
pub fn write_private_file_atomic(path: &Path, content: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("Path {} has no parent directory.", path.display()))?;
    ensure_private_dir(parent)?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("telpora-tmp");
    let tmp_name = format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    );
    let tmp_path = parent.join(tmp_name);

    let write_res: Result<(), String> = (|| {
        #[cfg(unix)]
        let mut file = {
            use std::os::unix::fs::OpenOptionsExt;
            OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&tmp_path)
                .map_err(|e| format!("Failed creating temp file {}: {e}", tmp_path.display()))?
        };
        #[cfg(not(unix))]
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp_path)
            .map_err(|e| format!("Failed creating temp file {}: {e}", tmp_path.display()))?;

        file.write_all(content)
            .map_err(|e| format!("Failed writing {}: {e}", tmp_path.display()))?;
        file.sync_all()
            .map_err(|e| format!("Failed syncing {}: {e}", tmp_path.display()))?;
        drop(file);

        crate::rename_with_retry(&tmp_path, path)
            .map_err(|e| format!("Failed replacing {}: {e}", path.display()))?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

/// Appends a single timestamped line to the bounded 5 MiB × 3 rotating daemon log file.
pub fn append_daemon_log(level: &str, message: &str) {
    let Ok(path) = log_file_path() else {
        return;
    };
    append_log_to(&path, level, message);
}

/// Appends a single timestamped line to an explicit rotating log path.
pub fn append_log_to(path: &Path, level: &str, message: &str) {
    let Ok(_guard) = LOG_WRITE_LOCK.lock() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = ensure_private_dir(parent);
    }

    if let Ok(meta) = fs::metadata(path)
        && meta.len() >= MAX_LOG_BYTES
    {
        let backup2 = path.with_extension("log.2");
        let backup1 = path.with_extension("log.1");
        let _ = fs::remove_file(&backup2);
        let _ = fs::rename(&backup1, &backup2);
        let _ = fs::rename(path, &backup1);
    }

    let ts_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    #[cfg(unix)]
    let file_res = {
        use std::os::unix::fs::OpenOptionsExt;
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
    };
    #[cfg(not(unix))]
    let file_res = OpenOptions::new().create(true).append(true).open(path);

    if let Ok(mut f) = file_res {
        let clean = message.replace('\n', " ");
        let _ = writeln!(f, "[{ts_secs}] [{level}] {clean}");
    }
}

/// Generates a CSPRNG hex-encoded secret of `bytes_len` random bytes.
#[must_use]
pub fn generate_hex_secret(bytes_len: usize) -> String {
    use rand::Rng;
    let mut buf = vec![0u8; bytes_len];
    rand::rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

/// Loads or creates the 32-byte out-of-band HMAC secret used to sign MCP port overrides.
#[must_use]
pub fn load_or_create_oob_secret(path: &Path) -> Vec<u8> {
    if let Ok(bytes) = fs::read(path)
        && bytes.len() >= 32
    {
        return bytes;
    }
    let hex_secret = generate_hex_secret(32);
    let raw = hex::decode(&hex_secret).unwrap_or_else(|_| hex_secret.into_bytes());
    let _ = write_private_file_atomic(path, &raw);
    raw
}
