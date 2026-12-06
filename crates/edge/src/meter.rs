//! Lock-free per-session traffic `Meter` for usage flushing and byte accounting.

use std::sync::atomic::{AtomicU64, Ordering};

/// Snapshot of traffic counters recorded by a [`Meter`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MeterSnapshot {
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub requests: u64,
}

/// Atomic byte and request counter attached to every active session in [`crate::Pool`].
#[derive(Debug, Default)]
pub struct Meter {
    bytes_in: AtomicU64,
    bytes_out: AtomicU64,
    requests: AtomicU64,
    total_bytes_in: AtomicU64,
    total_bytes_out: AtomicU64,
    total_requests: AtomicU64,
}

impl Meter {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bytes_in: AtomicU64::new(0),
            bytes_out: AtomicU64::new(0),
            requests: AtomicU64::new(0),
            total_bytes_in: AtomicU64::new(0),
            total_bytes_out: AtomicU64::new(0),
            total_requests: AtomicU64::new(0),
        }
    }

    pub fn add_in(&self, bytes: u64) {
        self.bytes_in.fetch_add(bytes, Ordering::Relaxed);
        self.total_bytes_in.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn add_out(&self, bytes: u64) {
        self.bytes_out.fetch_add(bytes, Ordering::Relaxed);
        self.total_bytes_out.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn inc_requests(&self) {
        self.requests.fetch_add(1, Ordering::Relaxed);
        self.total_requests.fetch_add(1, Ordering::Relaxed);
    }

    /// Atomically drains the incremental delta since the last flush.
    #[must_use]
    pub fn drain_delta(&self) -> MeterSnapshot {
        MeterSnapshot {
            bytes_in: self.bytes_in.swap(0, Ordering::AcqRel),
            bytes_out: self.bytes_out.swap(0, Ordering::AcqRel),
            requests: self.requests.swap(0, Ordering::AcqRel),
        }
    }

    /// Returns cumulative lifetime totals for session close reporting.
    #[must_use]
    pub fn totals(&self) -> MeterSnapshot {
        MeterSnapshot {
            bytes_in: self.total_bytes_in.load(Ordering::Acquire),
            bytes_out: self.total_bytes_out.load(Ordering::Acquire),
            requests: self.total_requests.load(Ordering::Acquire),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_tracks_incremental_deltas_and_cumulative_totals() {
        let meter = Meter::new();
        meter.add_in(512);
        meter.add_out(2048);
        meter.inc_requests();

        let d1 = meter.drain_delta();
        assert_eq!(
            d1,
            MeterSnapshot {
                bytes_in: 512,
                bytes_out: 2048,
                requests: 1
            }
        );
        assert_eq!(meter.drain_delta(), MeterSnapshot::default());

        meter.add_in(100);
        meter.inc_requests();
        assert_eq!(
            meter.totals(),
            MeterSnapshot {
                bytes_in: 612,
                bytes_out: 2048,
                requests: 2
            }
        );
    }
}
