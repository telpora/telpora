//! Strict Bearer token header extraction (query-string tokens are forbidden).

use crate::Error;

/// Extracts the Bearer token from an HTTP `Authorization` header value.
///
/// Rejects missing, malformed, or whitespace-containing tokens.
pub fn extract_bearer(header_value: &str) -> Result<&str, Error> {
    let Some((scheme, token)) = header_value.split_once(' ') else {
        return Err(Error::Auth("missing Bearer scheme"));
    };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return Err(Error::Auth("authorization scheme must be Bearer"));
    }
    let token = token.trim();
    if token.is_empty() || token.contains(char::is_whitespace) {
        return Err(Error::Auth("malformed Bearer token"));
    }
    Ok(token)
}

/// Ensures no API token is smuggled in URL query parameters (`?token=...` or `?api_key=...`).
pub fn reject_query_token(query: Option<&str>) -> Result<(), Error> {
    let Some(query) = query else {
        return Ok(());
    };
    for pair in query.split('&') {
        let key = pair.split('=').next().unwrap_or("");
        if key.eq_ignore_ascii_case("token")
            || key.eq_ignore_ascii_case("access_token")
            || key.eq_ignore_ascii_case("api_key")
        {
            return Err(Error::Auth("tokens are forbidden in query strings"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_valid_bearer_header() {
        assert_eq!(
            extract_bearer("Bearer tlp_srv_abc123").unwrap(),
            "tlp_srv_abc123"
        );
        assert_eq!(extract_bearer("bearer tlp_usr_xyz").unwrap(), "tlp_usr_xyz");
    }

    #[test]
    fn rejects_invalid_bearer_headers() {
        assert!(extract_bearer("").is_err());
        assert!(extract_bearer("Basic dXNlcjpwYXNz").is_err());
        assert!(extract_bearer("Bearer ").is_err());
        assert!(extract_bearer("Bearer a b").is_err());
    }

    #[test]
    fn rejects_tokens_in_query_strings() {
        assert!(reject_query_token(None).is_ok());
        assert!(reject_query_token(Some("region=auto&foo=bar")).is_ok());
        assert!(reject_query_token(Some("token=tlp_usr_leak")).is_err());
        assert!(reject_query_token(Some("foo=1&ACCESS_TOKEN=abc")).is_err());
        assert!(reject_query_token(Some("api_key=123")).is_err());
    }
}
