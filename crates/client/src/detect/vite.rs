//! Vite `public/hot` HMR file detector, watcher, and crash-safe restore guard.

use std::fs;
use std::path::{Path, PathBuf};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

/// Detected Vite HMR `public/hot` descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViteHotInfo {
    pub hot_path: PathBuf,
    pub local_vite_url: String,
}

/// Crash-recovery journal entry persisted by `telporad` before rewriting `public/hot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViteHotJournalEntry {
    pub hot_path: String,
    pub original_content: String,
}

/// RAII guard that rewrites `public/hot` to the public tunnel URL and restores the original
/// localhost Vite URL on drop (or explicit [`Self::restore`]).
pub struct ViteHotGuard {
    hot_path: PathBuf,
    original_content: String,
    journal_path: Option<PathBuf>,
}

impl ViteHotGuard {
    /// Rewrites `hot_path` to `public_vite_url` after recording original contents in `journal_path`.
    pub fn rewrite(
        hot_path: PathBuf,
        public_vite_url: &str,
        journal_path: Option<PathBuf>,
    ) -> std::io::Result<Self> {
        let original_content = fs::read_to_string(&hot_path)?;
        if let Some(ref jp) = journal_path {
            append_journal_entry(
                jp,
                ViteHotJournalEntry {
                    hot_path: hot_path.display().to_string(),
                    original_content: original_content.clone(),
                },
            );
        }
        fs::write(
            &hot_path,
            format!("{}\n", public_vite_url.trim_end_matches('/')),
        )?;
        Ok(Self {
            hot_path,
            original_content,
            journal_path,
        })
    }

    /// Restores the original `public/hot` contents and removes the entry from the crash journal.
    pub fn restore(&self) {
        if self.hot_path.exists() {
            let _ = fs::write(&self.hot_path, &self.original_content);
        }
        if let Some(ref jp) = self.journal_path {
            remove_journal_entry(jp, &self.hot_path.display().to_string());
        }
    }
}

impl Drop for ViteHotGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

/// Detects an active Vite `public/hot` file inside `cwd`.
#[must_use]
pub fn detect_vite_hot(cwd: &Path) -> Option<ViteHotInfo> {
    let hot_path = cwd.join("public").join("hot");
    let raw = fs::read_to_string(&hot_path).ok()?;
    let url = raw.trim().to_owned();
    if url.starts_with("http://") || url.starts_with("https://") {
        Some(ViteHotInfo {
            hot_path,
            local_vite_url: url,
        })
    } else {
        None
    }
}

/// Watches `cwd/public` for `hot` creation/modification events (e.g. starting `npm run dev` later).
pub fn watch_vite_hot(
    cwd: &Path,
) -> Result<(RecommendedWatcher, mpsc::UnboundedReceiver<ViteHotInfo>), notify::Error> {
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    let public_dir = cwd_canon.join("public");
    let hot_path = public_dir.join("hot");
    let (tx, rx) = mpsc::unbounded_channel();

    let (watch_target, recursive_mode) = if public_dir.is_dir() {
        (public_dir, RecursiveMode::NonRecursive)
    } else {
        (cwd_canon, RecursiveMode::Recursive)
    };

    let hot_clone = hot_path.clone();
    let expected_norm = crate::normalize_path_for_cmp(&hot_clone);
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(event) = res
            && matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_))
            && event
                .paths
                .iter()
                .any(|p| crate::normalize_path_for_cmp(p) == expected_norm)
            && let Ok(raw) = fs::read_to_string(&hot_clone)
        {
            let url = raw.trim().to_owned();
            if url.starts_with("http://") || url.starts_with("https://") {
                let _ = tx.send(ViteHotInfo {
                    hot_path: hot_clone.clone(),
                    local_vite_url: url,
                });
            }
        }
    })?;

    watcher.watch(&watch_target, recursive_mode)?;
    Ok((watcher, rx))
}

/// Recovers any `public/hot` files left rewritten after an abrupt daemon crash.
pub fn recover_vite_hot_journal(journal_path: &Path) -> usize {
    let Ok(raw) = fs::read_to_string(journal_path) else {
        return 0;
    };
    let Ok(entries) = serde_json::from_str::<Vec<ViteHotJournalEntry>>(&raw) else {
        let _ = fs::remove_file(journal_path);
        return 0;
    };
    let mut restored = 0usize;
    for entry in &entries {
        let path = Path::new(&entry.hot_path);
        if path.exists() && fs::write(path, &entry.original_content).is_ok() {
            restored += 1;
        }
    }
    let _ = fs::remove_file(journal_path);
    restored
}

fn append_journal_entry(journal_path: &Path, entry: ViteHotJournalEntry) {
    let mut entries: Vec<ViteHotJournalEntry> = fs::read_to_string(journal_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    entries.retain(|e| e.hot_path != entry.hot_path);
    entries.push(entry);
    if let Some(parent) = journal_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&entries) {
        let _ = fs::write(journal_path, bytes);
    }
}

fn remove_journal_entry(journal_path: &Path, hot_path: &str) {
    let Ok(raw) = fs::read_to_string(journal_path) else {
        return;
    };
    let Ok(mut entries) = serde_json::from_str::<Vec<ViteHotJournalEntry>>(&raw) else {
        return;
    };
    entries.retain(|e| e.hot_path != hot_path);
    if entries.is_empty() {
        let _ = fs::remove_file(journal_path);
    } else if let Ok(bytes) = serde_json::to_vec_pretty(&entries) {
        let _ = fs::write(journal_path, bytes);
    }
}
