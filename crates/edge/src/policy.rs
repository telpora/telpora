//! Public edge policy evaluators: `IpDeny` (deny-before-allow), `IpAllow` (IPv4/IPv6 CIDR),
//! `BasicAuth`, constant-time `BearerToken`, and `Hmac`.

use std::net::IpAddr;

use axum::http::{HeaderMap, StatusCode};
use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use ipnet::IpNet;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use telpora_protocol::{BasicAuth, Hmac as HmacPolicy, HmacAlgorithm, Policy};

/// Policy rejection result with standard HTTP status and optional `WWW-Authenticate` header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyDenied {
    pub status: StatusCode,
    pub www_authenticate: Option<&'static str>,
    pub message: &'static str,
}

fn normalize_ip(client_ip: IpAddr) -> IpAddr {
    match client_ip {
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(IpAddr::V4)
            .unwrap_or(IpAddr::V6(v6)),
        v4 => v4,
    }
}

fn ip_matches_any(normalized: IpAddr, entries: &[String]) -> bool {
    for entry in entries {
        if let Ok(net) = entry.parse::<IpNet>() {
            if net.contains(&normalized) {
                return true;
            }
        } else if let Ok(exact) = entry.parse::<IpAddr>()
            && exact == normalized
        {
            return true;
        }
    }
    false
}

/// Checks whether `client_ip` is explicitly denied by `deny_list`.
pub fn check_ip_deny(client_ip: IpAddr, deny_list: &[String]) -> Result<(), PolicyDenied> {
    if deny_list.is_empty() {
        return Ok(());
    }
    let normalized = normalize_ip(client_ip);
    if ip_matches_any(normalized, deny_list) {
        return Err(PolicyDenied {
            status: StatusCode::FORBIDDEN,
            www_authenticate: None,
            message: "client IP denied",
        });
    }
    Ok(())
}

/// Checks whether `client_ip` is permitted by `allow_list` (empty list allows all).
pub fn check_ip_allow(client_ip: IpAddr, allow_list: &[String]) -> Result<(), PolicyDenied> {
    if allow_list.is_empty() {
        return Ok(());
    }
    let normalized = normalize_ip(client_ip);
    if ip_matches_any(normalized, allow_list) {
        return Ok(());
    }

    Err(PolicyDenied {
        status: StatusCode::FORBIDDEN,
        www_authenticate: None,
        message: "client IP not allowed",
    })
}

/// Evaluates `ip_deny` first (deny-before-allow), then `ip_allow`.
pub fn check_ip_filter(
    client_ip: IpAddr,
    allow_list: &[String],
    deny_list: &[String],
) -> Result<(), PolicyDenied> {
    check_ip_deny(client_ip, deny_list)?;
    check_ip_allow(client_ip, allow_list)
}

/// Constant-time HTTP Bearer token verification (`Authorization: Bearer <token>`).
pub fn check_bearer_token(headers: &HeaderMap, expected_token: &str) -> Result<(), PolicyDenied> {
    let denied = || PolicyDenied {
        status: StatusCode::UNAUTHORIZED,
        www_authenticate: Some("Bearer realm=\"telpora\""),
        message: "bearer authentication required",
    };

    if expected_token.is_empty() {
        return Err(denied());
    }

    let Some(raw_header) = headers.get(axum::http::header::AUTHORIZATION) else {
        return Err(denied());
    };
    let Ok(header_str) = raw_header.to_str() else {
        return Err(denied());
    };
    let Some((scheme, provided)) = header_str.split_once(' ') else {
        return Err(denied());
    };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return Err(denied());
    }
    let provided = provided.trim();
    let valid: bool = provided.as_bytes().ct_eq(expected_token.as_bytes()).into();
    if valid { Ok(()) } else { Err(denied()) }
}

/// Constant-time HTTP Basic Auth verification against hex SHA-256 password hash.
pub fn check_basic_auth(headers: &HeaderMap, auth: &BasicAuth) -> Result<(), PolicyDenied> {
    let denied = || PolicyDenied {
        status: StatusCode::UNAUTHORIZED,
        www_authenticate: Some("Basic realm=\"telpora\""),
        message: "authentication required",
    };

    let Some(raw_header) = headers.get(axum::http::header::AUTHORIZATION) else {
        return Err(denied());
    };
    let Ok(header_str) = raw_header.to_str() else {
        return Err(denied());
    };
    let Some((scheme, encoded)) = header_str.split_once(' ') else {
        return Err(denied());
    };
    if !scheme.eq_ignore_ascii_case("basic") {
        return Err(denied());
    }
    let Ok(decoded_bytes) = base64::engine::general_purpose::STANDARD.decode(encoded.trim()) else {
        return Err(denied());
    };
    let Ok(creds) = String::from_utf8(decoded_bytes) else {
        return Err(denied());
    };
    let Some((user, pass)) = creds.split_once(':') else {
        return Err(denied());
    };

    let Ok(expected_hash) = hex::decode(&auth.password_sha256) else {
        return Err(denied());
    };
    let actual_hash = Sha256::digest(pass.as_bytes());

    let user_ok: bool = user.as_bytes().ct_eq(auth.username.as_bytes()).into();
    let pass_ok: bool = actual_hash
        .as_slice()
        .ct_eq(expected_hash.as_slice())
        .into();

    if user_ok && pass_ok {
        Ok(())
    } else {
        Err(denied())
    }
}

/// Constant-time webhook HMAC verification over the raw request body.
pub fn check_hmac(
    headers: &HeaderMap,
    body: &[u8],
    policy: &HmacPolicy,
) -> Result<(), PolicyDenied> {
    let denied = || PolicyDenied {
        status: StatusCode::UNAUTHORIZED,
        www_authenticate: None,
        message: "invalid webhook signature",
    };

    let Some(sig_header) = headers.get(policy.header.as_str()) else {
        return Err(denied());
    };
    let Ok(mut sig_str) = sig_header.to_str() else {
        return Err(denied());
    };
    sig_str = sig_str.trim();

    if let Some(prefix) = &policy.prefix {
        let Some(rest) = sig_str.strip_prefix(prefix.as_str()) else {
            return Err(denied());
        };
        sig_str = rest;
    }

    let Ok(provided_mac) = hex::decode(sig_str) else {
        return Err(denied());
    };

    match policy.algorithm {
        HmacAlgorithm::Sha256 => {
            let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(policy.secret.as_bytes()) else {
                return Err(denied());
            };
            mac.update(body);
            let computed = mac.finalize().into_bytes();
            let valid: bool = computed.as_slice().ct_eq(provided_mac.as_slice()).into();
            if valid { Ok(()) } else { Err(denied()) }
        }
    }
}

/// Evaluates header-level policies (`IpDeny`, `IpAllow`, `BasicAuth`, `BearerToken`) prior to streaming body.
pub fn evaluate_headers(
    client_ip: IpAddr,
    headers: &HeaderMap,
    policy: &Policy,
) -> Result<(), PolicyDenied> {
    check_ip_filter(client_ip, &policy.ip_allow, &policy.ip_deny)?;
    if let Some(basic) = &policy.basic_auth {
        check_basic_auth(headers, basic)?;
    }
    if let Some(bearer) = &policy.bearer_token {
        check_bearer_token(headers, bearer)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn ip_allow_handles_ipv4_ipv6_and_mapped_addresses() {
        let allow = vec![
            "203.0.113.0/24".into(),
            "2001:db8::/32".into(),
            "198.51.100.7".into(),
        ];

        assert!(check_ip_allow("203.0.113.42".parse().unwrap(), &allow).is_ok());
        assert!(check_ip_allow("::ffff:203.0.113.42".parse().unwrap(), &allow).is_ok());
        assert!(check_ip_allow("2001:db8::1".parse().unwrap(), &allow).is_ok());
        assert!(check_ip_allow("198.51.100.7".parse().unwrap(), &allow).is_ok());
        assert!(check_ip_allow("198.51.100.8".parse().unwrap(), &allow).is_err());
        assert!(check_ip_allow("10.0.0.1".parse().unwrap(), &allow).is_err());
        assert!(check_ip_allow("10.0.0.1".parse().unwrap(), &[]).is_ok());
    }

    #[test]
    fn basic_auth_verifies_constant_time_sha256() {
        let hash = hex::encode(Sha256::digest(b"s3cr3t"));
        let policy = BasicAuth {
            username: "admin".into(),
            password_sha256: hash,
        };

        let mut headers = HeaderMap::new();
        assert_eq!(
            check_basic_auth(&headers, &policy).unwrap_err().status,
            StatusCode::UNAUTHORIZED
        );

        let good = base64::engine::general_purpose::STANDARD.encode("admin:s3cr3t");
        headers.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Basic {good}")).unwrap(),
        );
        assert!(check_basic_auth(&headers, &policy).is_ok());

        let bad = base64::engine::general_purpose::STANDARD.encode("admin:wrong");
        headers.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Basic {bad}")).unwrap(),
        );
        assert!(check_basic_auth(&headers, &policy).is_err());
    }

    #[test]
    fn hmac_sha256_verifies_valid_and_rejects_tampered_payload() {
        let secret = "whsec_test_123";
        let body = br#"{"event":"invoice.paid"}"#;
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(body);
        let sig = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));

        let policy = HmacPolicy {
            header: "x-hub-signature-256".into(),
            secret: secret.into(),
            algorithm: HmacAlgorithm::Sha256,
            prefix: Some("sha256=".into()),
        };

        let mut headers = HeaderMap::new();
        headers.insert("x-hub-signature-256", HeaderValue::from_str(&sig).unwrap());
        assert!(check_hmac(&headers, body, &policy).is_ok());
        assert!(check_hmac(&headers, br#"{"event":"tampered"}"#, &policy).is_err());

        // Missing prefix rejected
        headers.insert(
            "x-hub-signature-256",
            HeaderValue::from_str(sig.strip_prefix("sha256=").unwrap()).unwrap(),
        );
        assert!(check_hmac(&headers, body, &policy).is_err());
    }

    #[test]
    fn ip_deny_precedes_ip_allow_and_handles_mapped_v6() {
        let allow = vec!["10.0.0.0/8".into()];
        let deny = vec!["10.0.0.99/32".into()];

        assert!(check_ip_filter("10.0.0.5".parse().unwrap(), &allow, &deny).is_ok());
        assert_eq!(
            check_ip_filter("10.0.0.99".parse().unwrap(), &allow, &deny)
                .unwrap_err()
                .status,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            check_ip_filter("::ffff:10.0.0.99".parse().unwrap(), &allow, &deny)
                .unwrap_err()
                .status,
            StatusCode::FORBIDDEN
        );
    }

    #[test]
    fn bearer_token_verifies_constant_time() {
        let mut headers = HeaderMap::new();
        assert_eq!(
            check_bearer_token(&headers, "tok_secret_123")
                .unwrap_err()
                .status,
            StatusCode::UNAUTHORIZED
        );

        headers.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_static("Bearer tok_secret_123"),
        );
        assert!(check_bearer_token(&headers, "tok_secret_123").is_ok());

        headers.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_static("Bearer wrong"),
        );
        assert!(check_bearer_token(&headers, "tok_secret_123").is_err());

        headers.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_static("Basic dGVzdDp0ZXN0"),
        );
        assert!(check_bearer_token(&headers, "tok_secret_123").is_err());
    }
}
