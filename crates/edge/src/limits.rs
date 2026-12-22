//! Lock-brief mutable runtime traffic limits shared across live and grace-held sessions.

use std::sync::Mutex;

use telpora_protocol::Limits;

/// Thread-safe mutable overlay for a session's traffic limits (`max_bytes_per_sec`,
/// `max_requests_per_min`, `max_payload_bytes`), preserving `max_session_seconds` untouched.
#[derive(Debug)]
pub struct RuntimeLimits {
    inner: Mutex<Limits>,
}

impl RuntimeLimits {
    /// Creates a new [`RuntimeLimits`] initialized from the session's initial [`Limits`].
    #[must_use]
    pub fn new(initial: Limits) -> Self {
        Self {
            inner: Mutex::new(initial),
        }
    }

    /// Returns a cloned snapshot of the currently effective session [`Limits`].
    #[must_use]
    pub fn snapshot(&self) -> Limits {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Updates traffic limit fields in place without altering `max_session_seconds`.
    pub fn update(
        &self,
        max_bytes_per_sec: Option<u64>,
        max_requests_per_min: Option<u32>,
        max_payload_bytes: Option<u64>,
    ) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.max_bytes_per_sec = max_bytes_per_sec.filter(|&v| v > 0);
        guard.max_requests_per_min = max_requests_per_min.filter(|&v| v > 0);
        guard.max_payload_bytes = max_payload_bytes.filter(|&v| v > 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_mutates_traffic_limits_and_preserves_session_expiry() {
        let limits = RuntimeLimits::new(Limits {
            max_bytes_per_sec: Some(1_000_000),
            max_requests_per_min: Some(120),
            max_payload_bytes: Some(10 * 1024 * 1024),
            max_session_seconds: Some(3600),
        });

        limits.update(Some(500_000), Some(30), Some(1024 * 1024));
        let snap = limits.snapshot();
        assert_eq!(snap.max_bytes_per_sec, Some(500_000));
        assert_eq!(snap.max_requests_per_min, Some(30));
        assert_eq!(snap.max_payload_bytes, Some(1024 * 1024));
        assert_eq!(snap.max_session_seconds, Some(3600));

        // Zero values normalize to None (unlimited) for self-hosted callers.
        limits.update(Some(0), None, Some(0));
        let cleared = limits.snapshot();
        assert_eq!(cleared.max_bytes_per_sec, None);
        assert_eq!(cleared.max_requests_per_min, None);
        assert_eq!(cleared.max_payload_bytes, None);
        assert_eq!(cleared.max_session_seconds, Some(3600));
    }
}
