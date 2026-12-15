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
    let mapped_v6 = match normalized {
        IpAddr::V4(v4) => Some(IpAddr::V6(v4.to_ipv6_mapped())),
        IpAddr::V6(_) => None,
    };
    for entry in entries {
        if let Ok(net) = entry.parse::<IpNet>() {
            if net.contains(&normalized) || mapped_v6.is_some_and(|v6| net.contains(&v6)) {
                return true;
            }
        } else if let Ok(exact) = entry.parse::<IpAddr>()
            && normalize_ip(exact) == normalized
        {
            return true;
        }
    }
    false
}

/// Checks whether `client_ip` is explicitly denied by `deny_list`.
/// Fails closed if any deny-list entry is unparseable so malformed deny rules cannot be bypassed.
pub fn check_ip_deny(client_ip: IpAddr, deny_list: &[String]) -> Result<(), PolicyDenied> {
    if deny_list.is_empty() {
        return Ok(());
    }
    let normalized = normalize_ip(client_ip);
    for entry in deny_list {
        let trimmed = entry.trim();
        let matched = if let Ok(net) = trimmed.parse::<IpNet>() {
            net.contains(&normalized)
        } else if let Ok(exact) = trimmed.parse::<IpAddr>() {
            exact == normalized
        } else {
            // Fail closed on malformed ip_deny entries.
            true
        };
        if matched {
            return Err(PolicyDenied {
                status: StatusCode::FORBIDDEN,
                www_authenticate: None,
                message: "client IP denied",
            });
        }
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

const WEBHOOK_TIMESTAMP_TOLERANCE_SECS: i64 = 300;

fn current_unix_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn verify_hmac_sha256_bytes(secret: &[u8], payload: &[u8], provided: &[u8]) -> bool {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret) else {
        return false;
    };
    mac.update(payload);
    let computed = mac.finalize().into_bytes();
    computed.as_slice().ct_eq(provided).into()
}

fn check_stripe_hmac(sig_str: &str, body: &[u8], secret: &str) -> bool {
    let mut timestamp: Option<&str> = None;
    let mut v1_sigs: Vec<&str> = Vec::new();
    for part in sig_str.split(',') {
        let Some((k, v)) = part.trim().split_once('=') else {
            continue;
        };
        match k.trim() {
            "t" => timestamp = Some(v.trim()),
            "v1" => v1_sigs.push(v.trim()),
            _ => {}
        }
    }
    let Some(ts_str) = timestamp else {
        return false;
    };
    let Ok(ts) = ts_str.parse::<i64>() else {
        return false;
    };
    if current_unix_secs().abs_diff(ts) > WEBHOOK_TIMESTAMP_TOLERANCE_SECS.unsigned_abs() {
        return false;
    }
    if v1_sigs.is_empty() {
        return false;
    }

    let mut signed_payload = Vec::with_capacity(ts_str.len() + 1 + body.len());
    signed_payload.extend_from_slice(ts_str.as_bytes());
    signed_payload.push(b'.');
    signed_payload.extend_from_slice(body);

    for sig_hex in v1_sigs {
        if let Ok(decoded) = hex::decode(sig_hex)
            && verify_hmac_sha256_bytes(secret.as_bytes(), &signed_payload, &decoded)
        {
            return true;
        }
    }
    false
}

fn check_slack_hmac(headers: &HeaderMap, sig_str: &str, body: &[u8], secret: &str) -> bool {
    let Some(ts_str) = headers
        .get("x-slack-request-timestamp")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
    else {
        return false;
    };
    let Ok(ts) = ts_str.parse::<i64>() else {
        return false;
    };
    if current_unix_secs().abs_diff(ts) > WEBHOOK_TIMESTAMP_TOLERANCE_SECS.unsigned_abs() {
        return false;
    }
    let hex_part = sig_str.strip_prefix("v0=").unwrap_or(sig_str);
    let Ok(decoded) = hex::decode(hex_part) else {
        return false;
    };

    let mut signed_payload = Vec::with_capacity(3 + ts_str.len() + 1 + body.len());
    signed_payload.extend_from_slice(b"v0:");
    signed_payload.extend_from_slice(ts_str.as_bytes());
    signed_payload.push(b':');
    signed_payload.extend_from_slice(body);

    verify_hmac_sha256_bytes(secret.as_bytes(), &signed_payload, &decoded)
}

fn check_standard_webhooks_hmac(
    headers: &HeaderMap,
    sig_str: &str,
    body: &[u8],
    secret: &str,
) -> Option<bool> {
    let id = headers
        .get("webhook-id")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)?;
    let ts_str = headers
        .get("webhook-timestamp")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)?;
    let Ok(ts) = ts_str.parse::<i64>() else {
        return Some(false);
    };
    if current_unix_secs().abs_diff(ts) > WEBHOOK_TIMESTAMP_TOLERANCE_SECS.unsigned_abs() {
        return Some(false);
    }

    let raw_secret = secret.strip_prefix("whsec_").unwrap_or(secret);
    let key_bytes = base64::engine::general_purpose::STANDARD
        .decode(raw_secret)
        .unwrap_or_else(|_| secret.as_bytes().to_vec());

    let mut signed_payload = Vec::with_capacity(id.len() + 1 + ts_str.len() + 1 + body.len());
    signed_payload.extend_from_slice(id.as_bytes());
    signed_payload.push(b'.');
    signed_payload.extend_from_slice(ts_str.as_bytes());
    signed_payload.push(b'.');
    signed_payload.extend_from_slice(body);

    for token in sig_str.split_whitespace() {
        if let Some(b64) = token.strip_prefix("v1,")
            && let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64)
            && verify_hmac_sha256_bytes(&key_bytes, &signed_payload, &decoded)
        {
            return Some(true);
        }
    }
    Some(false)
}

/// Constant-time webhook HMAC verification over the raw request body.
/// Supports Stripe (`Stripe-Signature`), Slack (`X-Slack-Signature`), Shopify
/// (`X-Shopify-Hmac-Sha256` Base64), Standard Webhooks (`webhook-signature`),
/// and generic hex/Base64 HMAC-SHA256 headers (e.g. GitHub `sha256=<hex>`).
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

    if policy.header.eq_ignore_ascii_case("stripe-signature") {
        return if check_stripe_hmac(sig_str, body, &policy.secret) {
            Ok(())
        } else {
            Err(denied())
        };
    }

    if policy.header.eq_ignore_ascii_case("x-slack-signature") {
        return if check_slack_hmac(headers, sig_str, body, &policy.secret) {
            Ok(())
        } else {
            Err(denied())
        };
    }

    if policy.header.eq_ignore_ascii_case("webhook-signature")
        && let Some(valid) = check_standard_webhooks_hmac(headers, sig_str, body, &policy.secret)
    {
        return if valid { Ok(()) } else { Err(denied()) };
    }

    if let Some(prefix) = &policy.prefix {
        let Some(rest) = sig_str.strip_prefix(prefix.as_str()) else {
            return Err(denied());
        };
        sig_str = rest;
    }

    let provided_mac = if policy.header.eq_ignore_ascii_case("x-shopify-hmac-sha256") {
        base64::engine::general_purpose::STANDARD
            .decode(sig_str)
            .map_err(|_| denied())?
    } else if let Ok(hex_bytes) = hex::decode(sig_str) {
        hex_bytes
    } else if let Ok(b64_bytes) = base64::engine::general_purpose::STANDARD.decode(sig_str)
        && b64_bytes.len() == 32
    {
        b64_bytes
    } else {
        return Err(denied());
    };

    match policy.algorithm {
        HmacAlgorithm::Sha256 => {
            if verify_hmac_sha256_bytes(policy.secret.as_bytes(), body, &provided_mac) {
                Ok(())
            } else {
                Err(denied())
            }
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

    #[test]
    fn ip_deny_fails_closed_on_malformed_cidr_entry() {
        let malformed = vec!["not-an-ip-or-cidr".into()];
        let err = check_ip_deny("203.0.113.10".parse().unwrap(), &malformed).unwrap_err();
        assert_eq!(err.status, StatusCode::FORBIDDEN);
    }

    #[test]
    fn hmac_verifies_real_stripe_slack_and_shopify_webhook_formats() {
        let now = current_unix_secs();
        let body = br#"{"id":"evt_123","type":"charge.succeeded"}"#;

        // 1. Stripe (`Stripe-Signature: t=<ts>,v1=<hex>` over "{t}.{body}")
        let stripe_secret = "whsec_stripe_secret";
        let mut mac = Hmac::<Sha256>::new_from_slice(stripe_secret.as_bytes()).unwrap();
        mac.update(format!("{now}.").as_bytes());
        mac.update(body);
        let stripe_v1 = hex::encode(mac.finalize().into_bytes());
        let stripe_pol = HmacPolicy {
            header: "stripe-signature".into(),
            secret: stripe_secret.into(),
            algorithm: HmacAlgorithm::Sha256,
            prefix: None,
        };
        let mut headers = HeaderMap::new();
        headers.insert(
            "stripe-signature",
            HeaderValue::from_str(&format!("t={now},v1=deadbeef,v1={stripe_v1}")).unwrap(),
        );
        assert!(check_hmac(&headers, body, &stripe_pol).is_ok());
        assert!(check_hmac(&headers, b"tampered", &stripe_pol).is_err());

        // Expired Stripe timestamp rejected
        headers.insert(
            "stripe-signature",
            HeaderValue::from_str(&format!("t={},v1={stripe_v1}", now - 600)).unwrap(),
        );
        assert!(check_hmac(&headers, body, &stripe_pol).is_err());

        // 2. Slack (`X-Slack-Signature: v0=<hex>` + `X-Slack-Request-Timestamp`)
        let slack_secret = "slack_signing_secret";
        let mut mac = Hmac::<Sha256>::new_from_slice(slack_secret.as_bytes()).unwrap();
        mac.update(format!("v0:{now}:").as_bytes());
        mac.update(body);
        let slack_sig = format!("v0={}", hex::encode(mac.finalize().into_bytes()));
        let slack_pol = HmacPolicy {
            header: "x-slack-signature".into(),
            secret: slack_secret.into(),
            algorithm: HmacAlgorithm::Sha256,
            prefix: Some("v0=".into()),
        };
        let mut slack_headers = HeaderMap::new();
        slack_headers.insert(
            "x-slack-signature",
            HeaderValue::from_str(&slack_sig).unwrap(),
        );
        slack_headers.insert(
            "x-slack-request-timestamp",
            HeaderValue::from_str(&now.to_string()).unwrap(),
        );
        assert!(check_hmac(&slack_headers, body, &slack_pol).is_ok());
        assert!(check_hmac(&slack_headers, b"tampered", &slack_pol).is_err());

        // 3. Shopify (`X-Shopify-Hmac-Sha256: <base64>`)
        let shopify_secret = "shopify_secret";
        let mut mac = Hmac::<Sha256>::new_from_slice(shopify_secret.as_bytes()).unwrap();
        mac.update(body);
        let shopify_b64 =
            base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
        let shopify_pol = HmacPolicy {
            header: "x-shopify-hmac-sha256".into(),
            secret: shopify_secret.into(),
            algorithm: HmacAlgorithm::Sha256,
            prefix: None,
        };
        let mut shopify_headers = HeaderMap::new();
        shopify_headers.insert(
            "x-shopify-hmac-sha256",
            HeaderValue::from_str(&shopify_b64).unwrap(),
        );
        assert!(check_hmac(&shopify_headers, body, &shopify_pol).is_ok());
        assert!(check_hmac(&shopify_headers, b"tampered", &shopify_pol).is_err());
    }

    #[test]
    fn post_m22_hmac_timestamp_handles_i64_min_without_overflow_panic() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "stripe-signature",
            HeaderValue::from_static("t=-9223372036854775808,v1=deadbeef"),
        );
        let pol = HmacPolicy {
            header: "stripe-signature".into(),
            secret: "whsec_test".into(),
            algorithm: HmacAlgorithm::Sha256,
            prefix: None,
        };
        assert!(check_hmac(&headers, b"{}", &pol).is_err());
    }
}
