//! Owner password hashing (`Argon2id`), session cookies, `tlp_srv_` API tokens
//! (256-bit CSPRNG + CRC32 + constant-time `HMAC-SHA256`), and RFC 8628 device codes.

use argon2::password_hash::phc::PasswordHash;
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use rand::RngExt;
use sha2::Sha256;
use subtle::ConstantTimeEq;
use telpora_protocol::TokenPrefix;

use crate::Error;

/// Prefix for personal server API tokens.
pub const SERVER_TOKEN_PREFIX: &str = TokenPrefix::Server.as_str();

/// Session cookie name for the embedded web panel.
pub const SESSION_COOKIE_NAME: &str = "telpora_session";

/// RFC 8628 device code TTL (10 minutes).
pub const DEVICE_CODE_TTL_SECS: i64 = 600;

/// RFC 8628 recommended client poll interval in seconds.
pub const DEVICE_POLL_INTERVAL_SECS: u64 = 5;

/// Session cookie lifetime (7 days).
pub const SESSION_TTL_SECS: i64 = 7 * 24 * 60 * 60;

/// Crockford Base32 alphabet (omits I, L, O, U to avoid visual ambiguity).
const CROCKFORD_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

type HmacSha256 = Hmac<Sha256>;

/// Cryptographic authentication helper bound to the server's HMAC pepper.
#[derive(Debug, Clone)]
pub struct Auth {
    pepper: Vec<u8>,
}

impl Auth {
    /// Creates an [`Auth`] instance from a secret pepper string.
    #[must_use]
    pub fn new(pepper: impl AsRef<[u8]>) -> Self {
        Self {
            pepper: pepper.as_ref().to_vec(),
        }
    }

    /// Generates a cryptographically random 32-byte hex pepper.
    #[must_use]
    pub fn generate_pepper() -> String {
        let mut bytes = [0u8; 32];
        rand::rng().fill(&mut bytes);
        hex::encode(bytes)
    }

    /// Hashes a plaintext password using `Argon2id` with a fresh random salt.
    pub fn hash_password(password: &str) -> Result<String, Error> {
        if password.len() < 8 {
            return Err(Error::BadRequest(
                "password must be at least 8 characters".into(),
            ));
        }
        let argon2 = Argon2::default();
        let hash = argon2
            .hash_password(password.as_bytes())
            .map_err(|e| Error::Internal(format!("password hashing failed: {e}")))?;
        Ok(hash.to_string())
    }

    /// Verifies a plaintext password against a stored PHC `Argon2id` hash.
    pub fn verify_password(password: &str, stored_hash: &str) -> Result<bool, Error> {
        let parsed = PasswordHash::new(stored_hash)
            .map_err(|e| Error::Internal(format!("invalid stored password hash: {e}")))?;
        Ok(Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok())
    }

    /// Mints a fresh `tlp_srv_` API token (256-bit CSPRNG + 32-bit CRC32 checksum)
    /// and returns `(plaintext_token, hmac_sha256_hex)`.
    #[must_use]
    pub fn mint_server_token(&self) -> (String, String) {
        let mut raw = [0u8; 32];
        rand::rng().fill(&mut raw);
        let checksum = crc32fast::hash(&raw);
        let mut payload = [0u8; 36];
        payload[..32].copy_from_slice(&raw);
        payload[32..36].copy_from_slice(&checksum.to_be_bytes());
        let encoded = URL_SAFE_NO_PAD.encode(payload);
        let plaintext = format!("{SERVER_TOKEN_PREFIX}{encoded}");
        let digest = self.hmac_hex(&plaintext);
        (plaintext, digest)
    }

    /// Validates the `tlp_srv_` prefix, 36-byte base64url payload, and CRC32 checksum.
    #[must_use]
    pub fn validate_server_token_format(token: &str) -> bool {
        let Some(body) = token.strip_prefix(SERVER_TOKEN_PREFIX) else {
            return false;
        };
        let Ok(decoded) = URL_SAFE_NO_PAD.decode(body) else {
            return false;
        };
        if decoded.len() != 36 {
            return false;
        }
        let expected = crc32fast::hash(&decoded[..32]).to_be_bytes();
        bool::from(decoded[32..36].ct_eq(&expected))
    }

    /// Computes `HMAC-SHA256(value, pepper)` as lowercase hex.
    #[must_use]
    pub fn hmac_hex(&self, value: &str) -> String {
        let mut mac =
            HmacSha256::new_from_slice(&self.pepper).expect("HMAC-SHA256 accepts any key size");
        mac.update(value.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }

    /// Constant-time comparison of a raw token against a stored hex `HMAC-SHA256` digest.
    #[must_use]
    pub fn verify_hmac_hex(&self, value: &str, stored_hex: &str) -> bool {
        let computed = self.hmac_hex(value);
        bool::from(computed.as_bytes().ct_eq(stored_hex.as_bytes()))
    }

    /// Generates an opaque 256-bit session token and its `HMAC-SHA256` hash.
    #[must_use]
    pub fn mint_session_token(&self) -> (String, String) {
        let mut raw = [0u8; 32];
        rand::rng().fill(&mut raw);
        let token = URL_SAFE_NO_PAD.encode(raw);
        let hash = self.hmac_hex(&token);
        (token, hash)
    }

    /// Generates an RFC 8628 `(device_code, device_code_hash, user_code)` tuple.
    /// `user_code` uses Crockford Base32 formatted as `XXXX-XXXX`.
    #[must_use]
    pub fn mint_device_code(&self) -> (String, String, String) {
        let mut raw = [0u8; 32];
        rand::rng().fill(&mut raw);
        let device_code = URL_SAFE_NO_PAD.encode(raw);
        let device_code_hash = self.hmac_hex(&device_code);

        let mut code_bytes = [0u8; 8];
        rand::rng().fill(&mut code_bytes);
        let chars: Vec<char> = code_bytes
            .iter()
            .map(|b| CROCKFORD_ALPHABET[(b & 0x1f) as usize] as char)
            .collect();
        let user_code = format!(
            "{}{}{}{}-{}{}{}{}",
            chars[0], chars[1], chars[2], chars[3], chars[4], chars[5], chars[6], chars[7]
        );

        (device_code, device_code_hash, user_code)
    }

    /// Normalizes a user-entered Crockford Base32 device code (case-insensitive, `I`/`L`->`1`, `O`->`0`).
    #[must_use]
    pub fn normalize_user_code(input: &str) -> String {
        let chars: Vec<char> = input
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| match c.to_ascii_uppercase() {
                'I' | 'L' => '1',
                'O' => '0',
                other => other,
            })
            .collect();
        if chars.len() == 8 {
            let left: String = chars[..4].iter().collect();
            let right: String = chars[4..].iter().collect();
            format!("{left}-{right}")
        } else {
            chars.into_iter().collect()
        }
    }

    /// Builds a `Set-Cookie` header value for the web dashboard session.
    #[must_use]
    pub fn build_session_cookie(token: &str, secure: bool, max_age_secs: i64) -> String {
        let mut cookie = format!(
            "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age_secs}"
        );
        if secure {
            cookie.push_str("; Secure");
        }
        cookie
    }

    /// Builds a `Set-Cookie` header value that immediately expires the session cookie.
    #[must_use]
    pub fn clear_session_cookie(secure: bool) -> String {
        Self::build_session_cookie("", secure, 0)
    }

    /// Extracts the `telpora_session` cookie value from an HTTP `Cookie` header.
    #[must_use]
    pub fn extract_session_cookie(cookie_header: &str) -> Option<&str> {
        for part in cookie_header.split(';') {
            let trimmed = part.trim();
            if let Some((name, value)) = trimmed.split_once('=')
                && name.trim() == SESSION_COOKIE_NAME
                && !value.trim().is_empty()
            {
                return Some(value.trim());
            }
        }
        None
    }
}

/// Constant-time string comparison helper (used for internal shared secrets).
#[must_use]
pub fn ct_eq_str(a: &str, b: &str) -> bool {
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mints_and_validates_server_token_with_crc32_and_hmac() {
        let auth = Auth::new("test-pepper-123");
        let (token, digest) = auth.mint_server_token();
        assert!(token.starts_with("tlp_srv_"));
        assert!(Auth::validate_server_token_format(&token));
        assert!(auth.verify_hmac_hex(&token, &digest));

        // Corrupt last char -> CRC32 fails
        let mut bad = token.clone();
        let last = bad.pop().unwrap();
        bad.push(if last == 'A' { 'B' } else { 'A' });
        assert!(!Auth::validate_server_token_format(&bad));
        assert!(!auth.verify_hmac_hex(&bad, &digest));
    }

    #[test]
    fn normalizes_crockford_user_codes() {
        assert_eq!(Auth::normalize_user_code("ab1o-il23"), "AB10-1123");
        assert_eq!(Auth::normalize_user_code("abcd efgh"), "ABCD-EFGH");
    }

    #[test]
    fn hashes_and_verifies_argon2id_passwords() {
        let hash = Auth::hash_password("super-secret-pass").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(Auth::verify_password("super-secret-pass", &hash).unwrap());
        assert!(!Auth::verify_password("wrong-password", &hash).unwrap());
    }
}
