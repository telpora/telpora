//! Binary length-prefixed framing for Yamux Stream 0 (`ControlFrame`) and Data Streams (`StreamHeader`).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Error, Grant, Reject, RouteRequest};

/// Hard cap (64 KiB) on any single control or stream-header wire frame to prevent OOM DoS.
pub const MAX_FRAME_BYTES: usize = 64 * 1024;

/// Control messages exchanged on Yamux Stream 0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ControlFrame {
    Hello {
        protocol_version: u16,
        client_version: String,
        requested_region: Option<String>,
        resume_session_id: Option<Uuid>,
        reconnect_token: Option<String>,
        routes: Vec<RouteRequest>,
    },
    /// Carries JSON-serialized `Grant` so opaque `extra: Option<serde_json::Value>` survives binary framing losslessly.
    Grant {
        grant_json: String,
    },
    Reject(Reject),
    Ping {
        nonce: u64,
    },
    Pong {
        nonce: u64,
    },
    Shutdown {
        reason: String,
    },
    RouteChanged {
        host: String,
        new_edge_id: String,
        new_session_id: Uuid,
    },
    Warning {
        message: String,
    },
}

impl ControlFrame {
    /// Builds a `ControlFrame::Grant` from a typed `Grant`.
    pub fn from_grant(grant: &Grant) -> Result<Self, Error> {
        Ok(Self::Grant {
            grant_json: serde_json::to_string(grant)?,
        })
    }

    /// Parses the inner `Grant` when this frame is `ControlFrame::Grant`.
    pub fn parse_grant(&self) -> Result<Option<Grant>, Error> {
        match self {
            Self::Grant { grant_json } => Ok(Some(serde_json::from_str(grant_json)?)),
            _ => Ok(None),
        }
    }
}

/// Kind of visitor connection carried over a Yamux data stream (Streams 1..N).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamKind {
    Http,
    Ws,
    Tcp,
}

/// Compact binary header prefixed onto every opened Yamux data stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamHeader {
    pub kind: StreamKind,
    pub route_id: String,
    pub client_ip: String,
    pub host: Option<String>,
    pub tls_sni: Option<String>,
    pub trace_id: Uuid,
}

fn encode_framed<T: Serialize>(value: &T) -> Result<Vec<u8>, Error> {
    let payload = postcard::to_allocvec(value)?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(Error::FrameTooLarge {
            size: payload.len(),
            max: MAX_FRAME_BYTES,
        });
    }
    let len = u32::try_from(payload.len()).map_err(|_| Error::FrameTooLarge {
        size: payload.len(),
        max: MAX_FRAME_BYTES,
    })?;
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

fn decode_framed<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<(T, usize), Error> {
    if bytes.len() < 4 {
        return Err(Error::Truncated {
            expected: 4,
            actual: bytes.len(),
        });
    }
    let len = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(Error::FrameTooLarge {
            size: len,
            max: MAX_FRAME_BYTES,
        });
    }
    let total = 4 + len;
    if bytes.len() < total {
        return Err(Error::Truncated {
            expected: total,
            actual: bytes.len(),
        });
    }
    let value = postcard::from_bytes(&bytes[4..total])?;
    Ok((value, total))
}

/// Encodes a `ControlFrame` with a 4-byte big-endian length prefix.
pub fn encode_control(frame: &ControlFrame) -> Result<Vec<u8>, Error> {
    encode_framed(frame)
}

/// Decodes a `ControlFrame`, returning the frame and number of bytes consumed.
pub fn decode_control(bytes: &[u8]) -> Result<(ControlFrame, usize), Error> {
    decode_framed(bytes)
}

/// Encodes a `StreamHeader` with a 4-byte big-endian length prefix.
pub fn encode_stream_header(header: &StreamHeader) -> Result<Vec<u8>, Error> {
    encode_framed(header)
}

/// Decodes a `StreamHeader`, returning the header and number of bytes consumed.
pub fn decode_stream_header(bytes: &[u8]) -> Result<(StreamHeader, usize), Error> {
    decode_framed(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edition, Limits, RejectCode, Route, RouteKind};

    #[test]
    fn control_grant_frame_preserves_opaque_extra() {
        let grant = Grant {
            session_id: Uuid::new_v4(),
            edition: Edition::Cloud,
            workspace_id: Some(Uuid::new_v4()),
            reconnect_token: "rc_0123456789abcdef".into(),
            grace_hold_secs: 15,
            routes: vec![Route {
                id: "r1".into(),
                kind: RouteKind::Http,
                host: Some("demo.example.test".into()),
                region: None,
                port: None,
                target: "127.0.0.1:3000".into(),
                policy: None,
                extra: Some(serde_json::json!({ "cors": true })),
            }],
            limits: Limits::default(),
            update_notice: None,
            extra: Some(
                serde_json::json!({ "trust_tier": "trusted_paid", "fanout": { "max": 5 } }),
            ),
        };

        let frame = ControlFrame::from_grant(&grant).unwrap();
        let encoded = encode_control(&frame).unwrap();
        let (decoded, consumed) = decode_control(&encoded).unwrap();
        assert_eq!(consumed, encoded.len());
        assert_eq!(decoded.parse_grant().unwrap(), Some(grant));
    }

    #[test]
    fn control_hello_frame_roundtrips_policy_and_opaque_extra() {
        let frame = ControlFrame::Hello {
            protocol_version: crate::VERSION,
            client_version: "0.2.0".into(),
            requested_region: Some("auto".into()),
            resume_session_id: None,
            reconnect_token: None,
            routes: vec![RouteRequest {
                id: "rt_1".into(),
                kind: RouteKind::Http,
                subdomain: Some("demo".into()),
                domain: None,
                port: None,
                target: "127.0.0.1:3000".into(),
                policy: Some(crate::Policy {
                    basic_auth: None,
                    bearer_token: Some("tok_secret".into()),
                    ip_allow: vec!["10.0.0.0/8".into()],
                    ip_deny: vec!["10.0.0.9/32".into()],
                    hmac: None,
                }),
                extra: Some(r#"{"email_auth":["@acme.com"]}"#.into()),
            }],
        };

        let encoded = encode_control(&frame).unwrap();
        let (decoded, consumed) = decode_control(&encoded).unwrap();
        assert_eq!(consumed, encoded.len());
        assert_eq!(decoded, frame);
    }

    #[test]
    fn stream_header_roundtrip_and_trailing_bytes() {
        let header = StreamHeader {
            kind: StreamKind::Ws,
            route_id: "rt_http_main".into(),
            client_ip: "203.0.113.42".into(),
            host: Some("app.example.test".into()),
            tls_sni: Some("app.example.test".into()),
            trace_id: Uuid::new_v4(),
        };

        let mut buf = encode_stream_header(&header).unwrap();
        buf.extend_from_slice(b"GET /ws HTTP/1.1\r\n");

        let (decoded, consumed) = decode_stream_header(&buf).unwrap();
        assert_eq!(decoded, header);
        assert_eq!(&buf[consumed..], b"GET /ws HTTP/1.1\r\n");
    }

    #[test]
    fn rejects_truncated_oversized_and_corrupt_frames() {
        // Truncated header
        assert!(matches!(
            decode_control(&[0, 0]),
            Err(Error::Truncated { .. })
        ));

        // Oversized length prefix (> 64 KiB)
        let huge_len = ((MAX_FRAME_BYTES + 1) as u32).to_be_bytes();
        assert!(matches!(
            decode_control(&huge_len),
            Err(Error::FrameTooLarge { .. })
        ));

        // Truncated body
        let mut partial = vec![0, 0, 0, 10];
        partial.extend_from_slice(&[1, 2, 3]);
        assert!(matches!(
            decode_control(&partial),
            Err(Error::Truncated {
                expected: 14,
                actual: 7
            })
        ));

        // Corrupt postcard bytes
        let corrupt = [0, 0, 0, 3, 0xFF, 0xFF, 0xFF];
        assert!(matches!(decode_control(&corrupt), Err(Error::Codec(_))));

        // Encoding oversized warning frame fails before allocating oversized wire message
        let giant = ControlFrame::Warning {
            message: "x".repeat(MAX_FRAME_BYTES + 10),
        };
        assert!(matches!(
            encode_control(&giant),
            Err(Error::FrameTooLarge { .. })
        ));

        // Reject roundtrip
        let rej = ControlFrame::Reject(Reject {
            code: RejectCode::QuotaExceeded,
            message: "limit reached".into(),
            retry_after_secs: Some(60),
        });
        let raw = encode_control(&rej).unwrap();
        let (parsed, _) = decode_control(&raw).unwrap();
        assert_eq!(parsed, rej);
    }
}
