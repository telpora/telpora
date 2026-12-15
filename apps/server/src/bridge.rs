//! In-process `telpora_edge::Client` implementation for `telpora-server`.
//!
//! Validates `tlp_srv_` Bearer tokens against SQLite, resolves reserved/ephemeral/custom HTTP
//! routes and static TCP ports with attached policies, tracks live sessions for `/panel/api/tunnels`,
//! and answers `can_issue_tls` checks for ACME / Caddy On-Demand TLS.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde::Serialize;
use telpora_edge::{BLOCKED_SMTP_PORTS, Client, Error as EdgeError, Memory, Pool};
use telpora_protocol::grant::DEFAULT_GRACE_HOLD_SECS;
use telpora_protocol::{
    AuthRequest, CloseReport, Edition, Grant, Limits, Reject, RejectCode, Route, RouteKind,
    UsageFlush, UsageFlushResponse,
};
use time::OffsetDateTime;
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::auth::Auth;
use crate::storage::Storage;
use crate::tls::EphemeralSlots;

/// Metadata for a live tunnel session exposed by `/panel/api/tunnels`.
#[derive(Debug, Clone, Serialize)]
pub struct TunnelInfo {
    pub session_id: Uuid,
    pub token_name: String,
    pub client_ip: String,
    pub client_version: String,
    pub connected_at: i64,
    pub routes: Vec<Route>,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub requests: u64,
}

#[derive(Debug, Clone)]
struct ActiveSession {
    session_id: Uuid,
    token_name: String,
    client_ip: String,
    client_version: String,
    connected_at: i64,
    routes: Vec<Route>,
}

/// In-process control plane bridging `telpora_edge::Proxy`/`Tcp` with personal SQLite storage.
#[derive(Clone)]
pub struct Bridge {
    storage: Storage,
    auth: Auth,
    base_domain: Arc<RwLock<String>>,
    slots: EphemeralSlots,
    sessions: Arc<RwLock<HashMap<Uuid, ActiveSession>>>,
}

impl Bridge {
    #[must_use]
    pub fn new(storage: Storage, auth: Auth, base_domain: String, ephemeral_slots: u16) -> Self {
        Self {
            storage,
            auth,
            base_domain: Arc::new(RwLock::new(base_domain)),
            slots: EphemeralSlots::new(ephemeral_slots),
            sessions: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Returns the configured base domain.
    pub async fn base_domain(&self) -> String {
        self.base_domain.read().await.clone()
    }

    /// Updates the in-memory base domain (when changed via `/panel/api/settings`).
    pub async fn set_base_domain(&self, domain: String) {
        *self.base_domain.write().await = domain;
    }

    #[must_use]
    pub fn slots(&self) -> &EphemeralSlots {
        &self.slots
    }

    /// Lists all active tunnel sessions enriched with live byte/request counters from `pool`.
    pub async fn list_tunnels(&self, pool: &Pool<Memory>) -> Vec<TunnelInfo> {
        let active: Vec<ActiveSession> = {
            let guard = self.sessions.read().await;
            guard.values().cloned().collect()
        };

        let mut out = Vec::with_capacity(active.len());
        for s in active {
            if let Some(handle) = pool.session(s.session_id).await {
                let totals = handle.meter.totals();
                out.push(TunnelInfo {
                    session_id: s.session_id,
                    token_name: s.token_name,
                    client_ip: s.client_ip,
                    client_version: s.client_version,
                    connected_at: s.connected_at,
                    routes: s.routes,
                    bytes_in: totals.bytes_in,
                    bytes_out: totals.bytes_out,
                    requests: totals.requests,
                });
            }
        }
        out.sort_by_key(|t| t.connected_at);
        out
    }

    /// Removes a session from tracking and frees any ephemeral slots it held.
    pub async fn mark_disconnected(&self, session_id: Uuid) {
        self.sessions.write().await.remove(&session_id);
        self.slots.release(session_id);
    }
}

#[async_trait]
impl Client for Bridge {
    async fn authenticate(&self, req: AuthRequest) -> Result<Result<Grant, Reject>, EdgeError> {
        let verified = self
            .storage
            .verify_api_token(&req.token, &self.auth)
            .await
            .map_err(|e| EdgeError::Client(e.to_string()))?;

        let Some(token) = verified else {
            return Ok(Err(Reject {
                code: RejectCode::Unauthorized,
                message: "invalid or revoked API token".into(),
                retry_after_secs: None,
            }));
        };

        if req.routes.is_empty() {
            return Ok(Err(Reject {
                code: RejectCode::InvalidRequest,
                message: "at least one route must be requested".into(),
                retry_after_secs: None,
            }));
        }

        let session_id = Uuid::new_v4();
        // RAII guard ensures any acquired ephemeral slot is released if authentication
        // returns an error or rejection before returning the final Grant (`RUST-H13`).
        struct SlotGuard<'a> {
            slots: &'a EphemeralSlots,
            session_id: Uuid,
            armed: bool,
        }
        impl Drop for SlotGuard<'_> {
            fn drop(&mut self) {
                if self.armed {
                    self.slots.release(self.session_id);
                }
            }
        }
        let mut slot_guard = SlotGuard {
            slots: &self.slots,
            session_id,
            armed: true,
        };
        let base_domain = self.base_domain().await;
        let mut granted_routes = Vec::with_capacity(req.routes.len());

        for r in &req.routes {
            match r.kind {
                RouteKind::Http => {
                    if !has_scope(&token.scopes, "tunnel:http") {
                        self.slots.release(session_id);
                        return Ok(Err(Reject {
                            code: RejectCode::ForbiddenScope,
                            message: "token lacks 'tunnel:http' scope".into(),
                            retry_after_secs: None,
                        }));
                    }

                    let (host, policy) = if let Some(custom) = &r.domain {
                        let domain_rec = self
                            .storage
                            .get_domain_by_host(custom)
                            .await
                            .map_err(|e| EdgeError::Client(e.to_string()))?;
                        let Some(rec) = domain_rec else {
                            self.slots.release(session_id);
                            return Ok(Err(Reject {
                                code: RejectCode::InvalidRequest,
                                message: format!("custom domain '{custom}' is not registered"),
                                retry_after_secs: None,
                            }));
                        };
                        (rec.host, rec.policy)
                    } else if let Some(sub) = &r.subdomain {
                        let normalized = sub.trim().to_ascii_lowercase();
                        let sub_rec = self
                            .storage
                            .get_subdomain_by_name(&normalized)
                            .await
                            .map_err(|e| EdgeError::Client(e.to_string()))?;
                        let policy = sub_rec.and_then(|s| s.policy);
                        (format!("{normalized}.{base_domain}"), policy)
                    } else {
                        let Some(slot_label) = self.slots.acquire(session_id) else {
                            self.slots.release(session_id);
                            return Ok(Err(Reject {
                                code: RejectCode::QuotaExceeded,
                                message: "all ephemeral subdomain slots are currently in use"
                                    .into(),
                                retry_after_secs: Some(5),
                            }));
                        };
                        (format!("{slot_label}.{base_domain}"), None)
                    };

                    let merged_policy = merge_route_policy(policy, r.policy.as_ref());
                    granted_routes.push(Route {
                        id: r.id.clone(),
                        kind: RouteKind::Http,
                        host: Some(host),
                        region: None,
                        port: None,
                        target: r.target.clone(),
                        policy: merged_policy,
                        extra: None,
                    });
                }
                RouteKind::Tcp => {
                    if !has_scope(&token.scopes, "tunnel:tcp") {
                        self.slots.release(session_id);
                        return Ok(Err(Reject {
                            code: RejectCode::ForbiddenScope,
                            message: "token lacks 'tunnel:tcp' scope".into(),
                            retry_after_secs: None,
                        }));
                    }

                    let Some(port) = r.port else {
                        self.slots.release(session_id);
                        return Ok(Err(Reject {
                            code: RejectCode::InvalidRequest,
                            message: "TCP route requires an explicit static port".into(),
                            retry_after_secs: None,
                        }));
                    };

                    if BLOCKED_SMTP_PORTS.contains(&port) {
                        self.slots.release(session_id);
                        return Ok(Err(Reject {
                            code: RejectCode::InvalidRequest,
                            message: format!("SMTP port {port} is blocked"),
                            retry_after_secs: None,
                        }));
                    }

                    let tcp_rec = self
                        .storage
                        .get_tcp_port(port)
                        .await
                        .map_err(|e| EdgeError::Client(e.to_string()))?;
                    let Some(rec) = tcp_rec else {
                        self.slots.release(session_id);
                        return Ok(Err(Reject {
                            code: RejectCode::InvalidRequest,
                            message: format!("TCP port {port} is not configured on this server"),
                            retry_after_secs: None,
                        }));
                    };

                    granted_routes.push(Route {
                        id: r.id.clone(),
                        kind: RouteKind::Tcp,
                        host: None,
                        region: None,
                        port: Some(rec.port),
                        target: r.target.clone(),
                        policy: merge_route_policy(rec.policy, r.policy.as_ref()),
                        extra: None,
                    });
                }
            }
        }

        let (reconnect_token, _) = self.auth.mint_session_token();
        let grant = Grant {
            session_id,
            edition: Edition::Server,
            workspace_id: None,
            reconnect_token,
            grace_hold_secs: DEFAULT_GRACE_HOLD_SECS,
            routes: granted_routes.clone(),
            limits: Limits::default(),
            update_notice: None,
            extra: None,
        };

        self.sessions.write().await.insert(
            session_id,
            ActiveSession {
                session_id,
                token_name: token.name,
                client_ip: req.client_ip,
                client_version: req.client_version,
                connected_at: OffsetDateTime::now_utc().unix_timestamp(),
                routes: granted_routes,
            },
        );

        slot_guard.armed = false;
        Ok(Ok(grant))
    }

    async fn close(&self, report: CloseReport) -> Result<(), EdgeError> {
        self.mark_disconnected(report.session_id).await;
        Ok(())
    }

    async fn flush(&self, _batch: UsageFlush) -> Result<UsageFlushResponse, EdgeError> {
        // Personal server has no billing or workspace hard stops.
        Ok(UsageFlushResponse::default())
    }

    async fn can_issue_tls(&self, domain: &str) -> Result<bool, EdgeError> {
        let host = domain.trim().trim_end_matches('.').to_ascii_lowercase();
        if host.is_empty() {
            return Ok(false);
        }

        let base = self.base_domain().await;
        if host == base {
            return Ok(true);
        }

        // Check if host is a single-level subdomain of base_domain
        let suffix = format!(".{base}");
        if let Some(label) = host.strip_suffix(&suffix)
            && !label.is_empty()
            && !label.contains('.')
        {
            if self.slots.is_valid_slot_label(label) {
                return Ok(true);
            }
            let reserved = self
                .storage
                .get_subdomain_by_name(label)
                .await
                .map_err(|e| EdgeError::Client(e.to_string()))?;
            if reserved.is_some() {
                return Ok(true);
            }
        }

        // Check verified custom domains
        let custom = self
            .storage
            .get_domain_by_host(&host)
            .await
            .map_err(|e| EdgeError::Client(e.to_string()))?;
        Ok(custom.is_some_and(|d| d.verified_at.is_some()))
    }
}

fn merge_route_policy(
    server_policy: Option<telpora_protocol::Policy>,
    client_policy: Option<&telpora_protocol::Policy>,
) -> Option<telpora_protocol::Policy> {
    let Some(client) = client_policy else {
        return server_policy;
    };
    if client.is_empty() {
        return server_policy;
    }
    let mut merged = server_policy.unwrap_or_default();
    if merged.basic_auth.is_none() {
        merged.basic_auth = client.basic_auth.clone();
    }
    if merged.bearer_token.is_none() {
        merged.bearer_token = client.bearer_token.clone();
    }
    if merged.hmac.is_none() {
        merged.hmac = client.hmac.clone();
    }
    // Pairwise CIDR intersection when both server and client specify ip_allow:
    // never widen server's allowlist, while honoring narrower client subsets (`POST-H36a`).
    if !client.ip_allow.is_empty() {
        if merged.ip_allow.is_empty() {
            for cidr in &client.ip_allow {
                if !merged.ip_allow.contains(cidr) {
                    merged.ip_allow.push(cidr.clone());
                }
            }
        } else {
            let intersected = intersect_cidr_lists(&merged.ip_allow, &client.ip_allow);
            if intersected.is_empty() {
                // Disjoint allowlists -> fail-closed by denying all traffic.
                merged.ip_deny.push("0.0.0.0/0".to_owned());
                merged.ip_deny.push("::/0".to_owned());
            } else {
                merged.ip_allow = intersected;
            }
        }
    }
    for cidr in &client.ip_deny {
        if !merged.ip_deny.contains(cidr) {
            merged.ip_deny.push(cidr.clone());
        }
    }
    if merged.is_empty() {
        None
    } else {
        Some(merged)
    }
}

fn intersect_cidr_lists(server: &[String], client: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for s in server {
        let Ok(s_net) = parse_cidr_or_ip(s) else {
            continue;
        };
        for c in client {
            let Ok(c_net) = parse_cidr_or_ip(c) else {
                continue;
            };
            if let Some(narrower) = intersect_two_cidrs(s_net, c_net) {
                let formatted = narrower.to_string();
                if !out.contains(&formatted) {
                    out.push(formatted);
                }
            }
        }
    }
    out
}

fn parse_cidr_or_ip(raw: &str) -> Result<ipnet::IpNet, ()> {
    let trimmed = raw.trim();
    if let Ok(net) = trimmed.parse::<ipnet::IpNet>() {
        return Ok(net.trunc());
    }
    if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
        return Ok(ipnet::IpNet::from(ip));
    }
    Err(())
}

fn intersect_two_cidrs(a: ipnet::IpNet, b: ipnet::IpNet) -> Option<ipnet::IpNet> {
    match (a, b) {
        (ipnet::IpNet::V4(a4), ipnet::IpNet::V4(b4)) => {
            if a4.contains(&b4) {
                Some(ipnet::IpNet::V4(b4))
            } else if b4.contains(&a4) {
                Some(ipnet::IpNet::V4(a4))
            } else {
                None
            }
        }
        (ipnet::IpNet::V6(a6), ipnet::IpNet::V6(b6)) => {
            if a6.contains(&b6) {
                Some(ipnet::IpNet::V6(b6))
            } else if b6.contains(&a6) {
                Some(ipnet::IpNet::V6(a6))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn has_scope(scopes: &[String], required: &str) -> bool {
    scopes.is_empty()
        || scopes
            .iter()
            .any(|s| s == "*" || s == "tunnel:*" || s == required)
}

#[cfg(test)]
mod tests {
    use super::merge_route_policy;
    use telpora_protocol::Policy;

    #[test]
    fn client_ip_allow_cannot_widen_server_ip_allow() {
        let server = Policy {
            ip_allow: vec!["203.0.113.0/24".to_string()],
            ..Policy::default()
        };
        let client = Policy {
            ip_allow: vec!["0.0.0.0/0".to_string(), "::/0".to_string()],
            ip_deny: vec!["198.51.100.5/32".to_string()],
            ..Policy::default()
        };

        let merged = merge_route_policy(Some(server), Some(&client)).expect("merged policy");
        assert_eq!(merged.ip_allow, vec!["203.0.113.0/24".to_string()]);
        assert_eq!(merged.ip_deny, vec!["198.51.100.5/32".to_string()]);
    }

    #[test]
    fn post_h36a_client_ip_allow_narrows_server_ip_allow_and_disjoint_fails_closed() {
        let server = Policy {
            ip_allow: vec!["203.0.113.0/24".to_string()],
            ..Policy::default()
        };
        let narrower_client = Policy {
            ip_allow: vec!["203.0.113.42/32".to_string()],
            ..Policy::default()
        };
        let merged = merge_route_policy(Some(server.clone()), Some(&narrower_client))
            .expect("merged policy");
        assert_eq!(merged.ip_allow, vec!["203.0.113.42/32".to_string()]);

        let disjoint_client = Policy {
            ip_allow: vec!["198.51.100.0/24".to_string()],
            ..Policy::default()
        };
        let closed = merge_route_policy(Some(server), Some(&disjoint_client))
            .expect("merged fail-closed policy");
        assert!(closed.ip_deny.contains(&"0.0.0.0/0".to_string()));
        assert!(closed.ip_deny.contains(&"::/0".to_string()));
    }
}
