//! Gate #5 — Parsers & Untrusted Input Adversarial Corpus Regression Suite.
//! Every crashing, overflowing, or bypass-inducing input discovered during audits
//! is permanently locked here so it can never regress.

use std::net::IpAddr;

use axum::http::{HeaderMap, HeaderValue};
use telpora_edge::policy::{check_hmac, check_ip_allow, check_ip_deny};
use telpora_protocol::{Hmac as HmacPolicy, HmacAlgorithm};

#[test]
fn corpus_hmac_timestamps_and_malformed_headers_never_panic_or_allow() {
    let pol = HmacPolicy {
        header: "stripe-signature".into(),
        secret: "whsec_corpus_secret_0123456789".into(),
        algorithm: HmacAlgorithm::Sha256,
        prefix: None,
    };

    let adversarial_headers = [
        "",
        "t=-9223372036854775808,v1=00",
        "t=9223372036854775807,v1=00",
        "t=0,v1=deadbeef",
        "t=notanumber,v1=zz",
        "t=1700000000,v1=",
        "v1=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "t=1700000000",
        ",,,,====,,,,",
    ];

    for raw in adversarial_headers {
        let mut headers = HeaderMap::new();
        headers.insert("stripe-signature", HeaderValue::from_str(raw).unwrap());
        assert!(
            check_hmac(&headers, b"{\"event\":\"test\"}", &pol).is_err(),
            "adversarial stripe-signature '{raw}' must be rejected without panic"
        );
    }
}

#[test]
fn corpus_ip_allow_and_deny_handle_mapped_ipv6_and_malformed_entries_fail_closed() {
    let client_v4: IpAddr = "203.0.113.42".parse().unwrap();
    let client_mapped_v6: IpAddr = "::ffff:203.0.113.42".parse().unwrap();

    // IPv4-mapped IPv6 CIDR and exact IP rules must match normalized IPv4 clients (`POST-L14`).
    let allow_mapped = vec!["::ffff:203.0.113.0/120".to_owned()];
    assert!(check_ip_allow(client_v4, &allow_mapped).is_ok());
    assert!(check_ip_allow(client_mapped_v6, &allow_mapped).is_ok());

    let allow_exact_mapped = vec!["::ffff:203.0.113.42".to_owned()];
    assert!(check_ip_allow(client_v4, &allow_exact_mapped).is_ok());

    // Malformed deny rules MUST fail closed (deny traffic).
    for malformed in ["not-an-ip", "999.999.999.999/24", "203.0.113.0/99", ""] {
        let deny = vec![malformed.to_owned()];
        assert!(
            check_ip_deny(client_v4, &deny).is_err(),
            "malformed deny rule '{malformed}' must fail closed"
        );
    }
}
