//! Per-session token-bucket bandwidth limiter (`BandwidthLimiter`) and throttled/metered
//! `AsyncRead`/`AsyncWrite` wrapper (`MeteredIo`) shared by HTTP, WebSocket, raw TCP, and SSH paths.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::{Instant, Sleep};

use crate::meter::Meter;

/// Maximum chunk size transferred per pacing step when a session is bandwidth-limited.
/// Keeps streaming bodies and TCP/WS sockets responsive without whole-body buffering.
pub const THROTTLE_CHUNK_BYTES: usize = 16 * 1024;

/// Maximum burst ceiling for the token bucket so high-rate sessions stream smoothly without
/// accumulating huge multi-second bursts.
const MAX_BURST_BYTES: u64 = 256 * 1024;

/// Minimum burst floor (clamped to `rate` when `rate < 4 KiB/s`) so small frames never stall.
const MIN_BURST_BYTES: u64 = 4 * 1024;

#[derive(Debug)]
struct BucketState {
    base_rate: Option<u64>,
    override_rate: Option<u64>,
    tokens: f64,
    last_refill: Instant,
}

impl BucketState {
    fn effective_rate(&self) -> Option<u64> {
        match (self.base_rate, self.override_rate) {
            (Some(base), Some(over)) => Some(base.min(over)),
            (None, Some(over)) => Some(over),
            (Some(base), None) => Some(base),
            (None, None) => None,
        }
    }

    fn refill(&mut self, now: Instant) {
        let elapsed = now
            .saturating_duration_since(self.last_refill)
            .as_secs_f64();
        self.last_refill = now;
        if let Some(rate) = self.effective_rate() {
            let burst = burst_for(rate);
            self.tokens = (self.tokens + elapsed * (rate as f64)).min(burst);
        } else {
            self.tokens = 0.0;
        }
    }
}

#[must_use]
fn burst_for(rate: u64) -> f64 {
    let quarter = rate / 4;
    let floor = MIN_BURST_BYTES.min(rate).max(1);
    quarter.clamp(floor, MAX_BURST_BYTES.max(floor)) as f64
}

/// Thread-safe, lock-brief per-session token bucket enforcing `limits.max_bytes_per_sec`
/// and optional runtime workspace throttle overrides (e.g. `grace_throttled`).
#[derive(Debug)]
pub struct BandwidthLimiter {
    state: Mutex<BucketState>,
}

impl BandwidthLimiter {
    /// Creates a new limiter initialized with an optional base byte-per-second cap from `Grant`.
    #[must_use]
    pub fn new(base_bytes_per_sec: Option<u64>) -> Self {
        let base_rate = base_bytes_per_sec.filter(|&r| r > 0);
        let initial_tokens = base_rate.map_or(0.0, burst_for);
        Self {
            state: Mutex::new(BucketState {
                base_rate,
                override_rate: None,
                tokens: initial_tokens,
                last_refill: Instant::now(),
            }),
        }
    }

    /// Returns the currently configured base rate (bytes/sec), if any.
    #[must_use]
    pub fn base_rate(&self) -> Option<u64> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .base_rate
    }

    /// Returns the currently configured runtime override rate (bytes/sec), if any.
    #[must_use]
    pub fn override_rate(&self) -> Option<u64> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .override_rate
    }

    /// Returns the effective enforced rate (`min(base, override)` when both are set).
    #[must_use]
    pub fn effective_rate(&self) -> Option<u64> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .effective_rate()
    }

    /// Returns `true` when any positive byte-per-second rate cap is active.
    #[must_use]
    pub fn is_limited(&self) -> bool {
        self.effective_rate().is_some()
    }

    /// Applies or clears a dynamic runtime throttle override (e.g. workspace grace throttle).
    /// Passing `None` or `Some(0)` clears the override and restores `base_rate` immediately.
    pub fn set_override(&self, override_bytes_per_sec: Option<u64>) {
        let now = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let prev_effective = state.effective_rate();
        state.refill(now);
        state.override_rate = override_bytes_per_sec.filter(|&r| r > 0);
        let next_effective = state.effective_rate();

        match next_effective {
            Some(rate) => {
                let burst = burst_for(rate);
                // When clearing or raising a throttle, forgive accumulated low-rate debt
                // so recovery takes effect immediately.
                if prev_effective.is_some_and(|prev| rate > prev) {
                    state.tokens = state.tokens.max(0.0).min(burst);
                } else {
                    state.tokens = state.tokens.min(burst);
                }
            }
            None => {
                state.tokens = 0.0;
            }
        }
    }

    /// Updates the base rate (used when a session started while throttled and `ReloadWorkspace`
    /// restores the workspace's unthrottled plan ceiling).
    pub fn set_base_rate(&self, base_bytes_per_sec: Option<u64>) {
        let now = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let prev_effective = state.effective_rate();
        state.refill(now);
        state.base_rate = base_bytes_per_sec.filter(|&r| r > 0);
        let next_effective = state.effective_rate();

        match next_effective {
            Some(rate) => {
                let burst = burst_for(rate);
                if prev_effective.is_some_and(|prev| rate > prev) {
                    state.tokens = state.tokens.max(0.0).min(burst);
                } else {
                    state.tokens = state.tokens.min(burst);
                }
            }
            None => {
                state.tokens = 0.0;
            }
        }
    }

    /// Consumes `bytes` from the token bucket and returns how long the caller should wait
    /// before transferring the next chunk (or completing the stream).
    #[must_use]
    pub fn reserve(&self, bytes: u64) -> Duration {
        if bytes == 0 {
            return Duration::ZERO;
        }
        let now = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.refill(now);
        let Some(rate) = state.effective_rate() else {
            return Duration::ZERO;
        };
        state.tokens -= bytes as f64;
        if state.tokens >= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64((-state.tokens) / (rate as f64))
        }
    }

    /// Convenience async helper that reserves `bytes` and sleeps if required.
    pub async fn acquire(&self, bytes: u64) {
        let wait = self.reserve(bytes);
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}

/// Wraps any `AsyncRead + AsyncWrite` visitor socket (raw TCP or upgraded WebSocket) to meter
/// `bytes_in`/`bytes_out` incrementally and enforce the session's [`BandwidthLimiter`].
pub struct MeteredIo<T> {
    inner: T,
    meter: Arc<Meter>,
    limiter: Arc<BandwidthLimiter>,
    activity: Option<Arc<AtomicU64>>,
    read_sleep: Option<Pin<Box<Sleep>>>,
    write_sleep: Option<Pin<Box<Sleep>>>,
}

impl<T> MeteredIo<T> {
    #[must_use]
    pub fn new(
        inner: T,
        meter: Arc<Meter>,
        limiter: Arc<BandwidthLimiter>,
        activity: Option<Arc<AtomicU64>>,
    ) -> Self {
        Self {
            inner,
            meter,
            limiter,
            activity,
            read_sleep: None,
            write_sleep: None,
        }
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for MeteredIo<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if let Some(sleep) = self.read_sleep.as_mut() {
            match sleep.as_mut().poll(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(()) => self.read_sleep = None,
            }
        }

        let limited = self.limiter.is_limited();
        let n = if limited && buf.remaining() > THROTTLE_CHUNK_BYTES {
            let mut sub = ReadBuf::new(buf.initialize_unfilled_to(THROTTLE_CHUNK_BYTES));
            match Pin::new(&mut self.inner).poll_read(cx, &mut sub) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(err)) => return Poll::Ready(Err(err)),
                Poll::Ready(Ok(())) => {
                    let filled = sub.filled().len();
                    buf.advance(filled);
                    filled as u64
                }
            }
        } else {
            let before = buf.filled().len();
            match Pin::new(&mut self.inner).poll_read(cx, buf) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(err)) => return Poll::Ready(Err(err)),
                Poll::Ready(Ok(())) => buf.filled().len().saturating_sub(before) as u64,
            }
        };

        if n > 0 {
            self.meter.add_in(n);
            if let Some(act) = &self.activity {
                act.fetch_add(n, Ordering::Relaxed);
            }
            let wait = self.limiter.reserve(n);
            if !wait.is_zero() {
                self.read_sleep = Some(Box::pin(tokio::time::sleep(wait)));
            }
        }

        Poll::Ready(Ok(()))
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for MeteredIo<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if let Some(sleep) = self.write_sleep.as_mut() {
            match sleep.as_mut().poll(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(()) => self.write_sleep = None,
            }
        }

        let slice = if self.limiter.is_limited() && buf.len() > THROTTLE_CHUNK_BYTES {
            &buf[..THROTTLE_CHUNK_BYTES]
        } else {
            buf
        };

        let res = Pin::new(&mut self.inner).poll_write(cx, slice);
        if let Poll::Ready(Ok(n)) = &res
            && *n > 0
        {
            let written = *n as u64;
            self.meter.add_out(written);
            if let Some(act) = &self.activity {
                act.fetch_add(written, Ordering::Relaxed);
            }
            let wait = self.limiter.reserve(written);
            if !wait.is_zero() {
                self.write_sleep = Some(Box::pin(tokio::time::sleep(wait)));
            }
        }
        res
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if let Some(sleep) = self.write_sleep.as_mut() {
            match sleep.as_mut().poll(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(()) => self.write_sleep = None,
            }
        }
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if let Some(sleep) = self.write_sleep.as_mut() {
            match sleep.as_mut().poll(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(()) => self.write_sleep = None,
            }
        }
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn token_bucket_caps_sustained_rate_and_supports_dynamic_override() {
        // 100 KB/s base rate (burst = 25 KB)
        let limiter = BandwidthLimiter::new(Some(100_000));
        assert_eq!(limiter.effective_rate(), Some(100_000));

        let start = Instant::now();
        for _ in 0..20 {
            limiter.acquire(10_000).await;
        }
        // 200 KB total: 25 KB burst + 175 KB paced at 100 KB/s => ~1.75s
        let elapsed = start.elapsed();
        assert!(
            elapsed >= Duration::from_millis(1650) && elapsed <= Duration::from_millis(1900),
            "expected ~1.75s for 200KB @ 100KB/s, got {elapsed:?}"
        );

        // Apply grace throttle override: 10 KB/s
        limiter.set_override(Some(10_000));
        assert_eq!(limiter.effective_rate(), Some(10_000));

        let start_throttled = Instant::now();
        for _ in 0..5 {
            limiter.acquire(10_000).await;
        }
        // 50 KB @ 10 KB/s with 4096 B burst => ~4.59s
        let throttled_elapsed = start_throttled.elapsed();
        assert!(
            throttled_elapsed >= Duration::from_millis(4200),
            "expected throttled transfer >= 4.2s, got {throttled_elapsed:?}"
        );

        // Clearing override immediately restores 100 KB/s
        limiter.set_override(None);
        assert_eq!(limiter.effective_rate(), Some(100_000));

        let start_restored = Instant::now();
        for _ in 0..10 {
            limiter.acquire(10_000).await;
        }
        let restored_elapsed = start_restored.elapsed();
        assert!(
            restored_elapsed <= Duration::from_millis(1150),
            "expected restored speed <= 1.15s for 100KB @ 100KB/s, got {restored_elapsed:?}"
        );
    }

    #[tokio::test]
    async fn unlimited_bucket_never_waits() {
        let limiter = BandwidthLimiter::new(None);
        assert!(!limiter.is_limited());
        assert_eq!(limiter.reserve(10_000_000), Duration::ZERO);
    }

    #[tokio::test]
    async fn override_cannot_exceed_base_rate() {
        let limiter = BandwidthLimiter::new(Some(50_000));
        limiter.set_override(Some(200_000));
        assert_eq!(limiter.effective_rate(), Some(50_000));
    }
}
