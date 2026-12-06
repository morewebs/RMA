//! RAII connection-limit accounting, frame-size checks, and constant-time
//! secret comparisons for `openremote-relay`.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};
use thiserror::Error;

/// Capacity or size limit rejection returned by the relay.
#[derive(Debug, Error, Eq, PartialEq)]
pub enum LimitError {
    #[error("relay global client limit reached ({max})")]
    MaxClientsReached { max: usize },
    #[error("per-IP connection limit reached ({max})")]
    PerIpLimitReached { max: usize },
    #[error("relay room limit reached ({max})")]
    MaxRoomsReached { max: usize },
    #[error("room client limit reached ({max})")]
    PerRoomLimitReached { max: usize },
    #[error("frame size {len} exceeds maximum of {max} bytes")]
    FrameTooLarge { len: usize, max: usize },
}

#[derive(Default)]
struct TrackerInner {
    total: usize,
    per_ip: HashMap<IpAddr, usize>,
}

/// Tracks active WebSocket connections globally and per remote IP address.
/// Every acquired [`ConnectionPermit`] releases its slot on drop, preventing
/// counter leaks across disconnects, timeouts, or cancelled tasks.
pub struct ConnectionTracker {
    max_clients: usize,
    max_clients_per_ip: usize,
    inner: Mutex<TrackerInner>,
}

impl ConnectionTracker {
    /// Creates a new tracker enforcing global and per-IP socket ceilings.
    pub fn new(max_clients: usize, max_clients_per_ip: usize) -> Self {
        Self {
            max_clients: max_clients.max(1),
            max_clients_per_ip: max_clients_per_ip.max(1),
            inner: Mutex::new(TrackerInner::default()),
        }
    }

    /// Attempts to reserve one connection slot for `ip`.
    pub fn try_acquire(self: &Arc<Self>, ip: IpAddr) -> Result<ConnectionPermit, LimitError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.total >= self.max_clients {
            return Err(LimitError::MaxClientsReached {
                max: self.max_clients,
            });
        }
        let ip_count = guard.per_ip.get(&ip).copied().unwrap_or(0);
        if ip_count >= self.max_clients_per_ip {
            return Err(LimitError::PerIpLimitReached {
                max: self.max_clients_per_ip,
            });
        }
        guard.total += 1;
        *guard.per_ip.entry(ip).or_insert(0) += 1;
        Ok(ConnectionPermit {
            tracker: Arc::clone(self),
            ip,
        })
    }

    /// Returns the total active connections tracked right now.
    pub fn active_clients(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).total
    }

    /// Returns the active connections tracked for a single IP address.
    pub fn active_for_ip(&self, ip: IpAddr) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .per_ip
            .get(&ip)
            .copied()
            .unwrap_or(0)
    }

    /// Returns the number of distinct IP entries currently tracked.
    pub fn tracked_ips(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .per_ip
            .len()
    }

    fn release(&self, ip: IpAddr) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.total = guard.total.saturating_sub(1);
        if let Some(count) = guard.per_ip.get_mut(&ip) {
            if *count <= 1 {
                guard.per_ip.remove(&ip);
            } else {
                *count -= 1;
            }
        }
    }
}

/// RAII token representing one active client slot inside [`ConnectionTracker`].
pub struct ConnectionPermit {
    tracker: Arc<ConnectionTracker>,
    ip: IpAddr,
}

impl ConnectionPermit {
    /// Remote IP address associated with this permit.
    pub fn ip(&self) -> IpAddr {
        self.ip
    }
}

impl Drop for ConnectionPermit {
    fn drop(&mut self) {
        self.tracker.release(self.ip);
    }
}

/// Enforces the configured binary frame ceiling before copying or forwarding.
pub fn validate_frame_size(len: usize, max_frame_bytes: usize) -> Result<(), LimitError> {
    if len > max_frame_bytes {
        return Err(LimitError::FrameTooLarge {
            len,
            max: max_frame_bytes,
        });
    }
    Ok(())
}

/// Constant-time equality check over SHA-256 digests so neither byte mismatches
/// nor differing token lengths leak timing information.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let da = Sha256::digest(a);
    let db = Sha256::digest(b);
    let diff = da
        .iter()
        .zip(db.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y));
    diff == 0 && a.len() == b.len()
}

/// Computes a lowercase hex SHA-256 digest (used to key device credentials
/// without keeping raw secrets in memory maps).
pub fn sha256_hex(bytes: &[u8]) -> String {
    const TABLE: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push(TABLE[(b >> 4) as usize] as char);
        out.push(TABLE[(b & 0x0f) as usize] as char);
    }
    out
}
