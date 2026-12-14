//! Pluggable route/port/rate-limit `Store` trait + zero-dependency `Memory` implementation.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use telpora_protocol::{RouteLock, RouteState};
use tokio::sync::RwLock;
use tokio::time::Instant;
use uuid::Uuid;

use crate::Error;

/// Minimal persistence boundary for route locks, TCP port locks, and rate limits.
///
/// `selfhosted/apps/server` uses the built-in [`Memory`] store (zero Redis);
/// `managed/apps/edge` supplies a Redis-backed implementation for multi-region sync.
#[async_trait]
pub trait Store: Send + Sync + 'static {
    /// Atomically claims an HTTP host route if unowned or already owned by `lock.session_id`.
    /// Returns `Ok(true)` if claimed, `Ok(false)` if owned by another active session.
    async fn claim_http(&self, host: &str, lock: RouteLock, ttl: Duration) -> Result<bool, Error>;

    /// Looks up the current owner of an HTTP host route.
    async fn get_http(&self, host: &str) -> Result<Option<RouteLock>, Error>;

    /// Transitions an owned HTTP host route to `GraceHold` for `ttl`.
    async fn hold_http(&self, host: &str, session_id: Uuid, ttl: Duration) -> Result<bool, Error>;

    /// Releases an HTTP host route only if currently owned by `session_id`.
    async fn release_http(&self, host: &str, session_id: Uuid) -> Result<(), Error>;

    /// Atomically claims a `(region, port)` TCP lock.
    async fn claim_tcp(
        &self,
        region: &str,
        port: u16,
        lock: RouteLock,
        ttl: Duration,
    ) -> Result<bool, Error>;

    /// Looks up the current owner of a `(region, port)` TCP lock.
    async fn get_tcp(&self, region: &str, port: u16) -> Result<Option<RouteLock>, Error>;

    /// Releases a `(region, port)` TCP lock only if owned by `session_id`.
    async fn release_tcp(&self, region: &str, port: u16, session_id: Uuid) -> Result<(), Error>;

    /// Fixed-window per-session request rate limit check.
    /// Returns `Ok(true)` if request is within `max_per_min`, `Ok(false)` if exceeded.
    async fn check_rate_limit(&self, session_id: Uuid, max_per_min: u32) -> Result<bool, Error>;
}

#[derive(Debug, Clone)]
struct Entry {
    lock: RouteLock,
    expires_at: Instant,
}

#[derive(Debug, Clone)]
struct RateWindow {
    started_at: Instant,
    count: u32,
}

/// Zero-dependency in-memory [`Store`] for single-node deployments (`selfhosted/apps/server`) and tests.
#[derive(Debug, Default, Clone)]
pub struct Memory {
    http: Arc<RwLock<HashMap<String, Entry>>>,
    tcp: Arc<RwLock<HashMap<(String, u16), Entry>>>,
    rates: Arc<RwLock<HashMap<Uuid, RateWindow>>>,
}

impl Memory {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn normalize_host(host: &str) -> String {
        host.trim().to_ascii_lowercase()
    }
}

#[async_trait]
impl Store for Memory {
    async fn claim_http(&self, host: &str, lock: RouteLock, ttl: Duration) -> Result<bool, Error> {
        let key = Self::normalize_host(host);
        let now = Instant::now();
        let mut map = self.http.write().await;
        if let Some(existing) = map.get(&key)
            && existing.expires_at > now
            && existing.lock.session_id != lock.session_id
        {
            return Ok(false);
        }
        map.insert(
            key,
            Entry {
                lock,
                expires_at: now + ttl,
            },
        );
        Ok(true)
    }

    async fn get_http(&self, host: &str) -> Result<Option<RouteLock>, Error> {
        let key = Self::normalize_host(host);
        let now = Instant::now();
        let map = self.http.read().await;
        Ok(map
            .get(&key)
            .filter(|e| e.expires_at > now)
            .map(|e| e.lock.clone()))
    }

    async fn hold_http(&self, host: &str, session_id: Uuid, ttl: Duration) -> Result<bool, Error> {
        let key = Self::normalize_host(host);
        let now = Instant::now();
        let mut map = self.http.write().await;
        if let Some(existing) = map.get_mut(&key)
            && existing.lock.session_id == session_id
        {
            existing.lock.state = RouteState::GraceHold;
            existing.expires_at = now + ttl;
            return Ok(true);
        }
        Ok(false)
    }

    async fn release_http(&self, host: &str, session_id: Uuid) -> Result<(), Error> {
        let key = Self::normalize_host(host);
        let mut map = self.http.write().await;
        if map
            .get(&key)
            .is_some_and(|e| e.lock.session_id == session_id)
        {
            map.remove(&key);
        }
        Ok(())
    }

    async fn claim_tcp(
        &self,
        region: &str,
        port: u16,
        lock: RouteLock,
        ttl: Duration,
    ) -> Result<bool, Error> {
        let key = (region.to_ascii_lowercase(), port);
        let now = Instant::now();
        let mut map = self.tcp.write().await;
        if let Some(existing) = map.get(&key)
            && existing.expires_at > now
            && existing.lock.session_id != lock.session_id
        {
            return Ok(false);
        }
        map.insert(
            key,
            Entry {
                lock,
                expires_at: now + ttl,
            },
        );
        Ok(true)
    }

    async fn get_tcp(&self, region: &str, port: u16) -> Result<Option<RouteLock>, Error> {
        let key = (region.to_ascii_lowercase(), port);
        let now = Instant::now();
        let map = self.tcp.read().await;
        Ok(map
            .get(&key)
            .filter(|e| e.expires_at > now)
            .map(|e| e.lock.clone()))
    }

    async fn release_tcp(&self, region: &str, port: u16, session_id: Uuid) -> Result<(), Error> {
        let key = (region.to_ascii_lowercase(), port);
        let mut map = self.tcp.write().await;
        if map
            .get(&key)
            .is_some_and(|e| e.lock.session_id == session_id)
        {
            map.remove(&key);
        }
        Ok(())
    }

    async fn check_rate_limit(&self, session_id: Uuid, max_per_min: u32) -> Result<bool, Error> {
        if max_per_min == 0 {
            return Ok(true);
        }
        let now = Instant::now();
        let window = Duration::from_secs(60);
        let mut map = self.rates.write().await;
        if map.len() > 10_000 {
            map.retain(|_, w| now.duration_since(w.started_at) < window);
        }
        let entry = map.entry(session_id).or_insert(RateWindow {
            started_at: now,
            count: 0,
        });
        if now.duration_since(entry.started_at) >= window {
            entry.started_at = now;
            entry.count = 0;
        }
        if entry.count >= max_per_min {
            return Ok(false);
        }
        entry.count += 1;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lock(session_id: Uuid) -> RouteLock {
        RouteLock {
            edge_id: "local".into(),
            session_id,
            route_id: "r1".into(),
            workspace_id: None,
            state: RouteState::Active,
            expires_at_unix: None,
        }
    }

    #[tokio::test]
    async fn memory_store_enforces_exclusive_ownership_and_grace_hold() {
        let store = Memory::new();
        let s1 = Uuid::new_v4();
        let s2 = Uuid::new_v4();

        assert!(
            store
                .claim_http("App.Example.Test", lock(s1), Duration::from_secs(60))
                .await
                .unwrap()
        );
        assert!(
            !store
                .claim_http("app.example.test", lock(s2), Duration::from_secs(60))
                .await
                .unwrap()
        );

        assert!(
            store
                .hold_http("app.example.test", s1, Duration::from_secs(15))
                .await
                .unwrap()
        );
        assert_eq!(
            store
                .get_http("app.example.test")
                .await
                .unwrap()
                .unwrap()
                .state,
            RouteState::GraceHold
        );

        // Wrong session cannot release
        store.release_http("app.example.test", s2).await.unwrap();
        assert!(store.get_http("app.example.test").await.unwrap().is_some());

        // Owner releases cleanly
        store.release_http("app.example.test", s1).await.unwrap();
        assert!(store.get_http("app.example.test").await.unwrap().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn memory_store_rate_limit_resets_after_window() {
        let store = Memory::new();
        let sid = Uuid::new_v4();

        assert!(store.check_rate_limit(sid, 2).await.unwrap());
        assert!(store.check_rate_limit(sid, 2).await.unwrap());
        assert!(!store.check_rate_limit(sid, 2).await.unwrap());

        tokio::time::advance(Duration::from_secs(61)).await;
        assert!(store.check_rate_limit(sid, 2).await.unwrap());
    }
}
