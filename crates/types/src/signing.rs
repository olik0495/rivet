//! The exact text that gets signed, for logins and for every API request.
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use sha2::{Digest, Sha256};

pub const HEADER_KEY: &str = "x-rivet-key";
pub const HEADER_TIMESTAMP: &str = "x-rivet-timestamp";
pub const HEADER_NONCE: &str = "x-rivet-nonce";
pub const HEADER_SIGNATURE: &str = "x-rivet-signature";

/// How far a request's clock may be from the server's, in seconds.
pub const MAX_CLOCK_SKEW: i64 = 60;
pub const NONCE_BYTES: usize = 16;

pub fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Decodes base64url that must be exactly `N` bytes long.
pub fn decode<const N: usize>(text: &str) -> Option<[u8; N]> {
    URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()
}

/// Decodes base64url of any length.
pub fn decode_any(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).ok()
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn sha256_b64(bytes: &[u8]) -> String {
    encode(&sha256(bytes))
}

/// WebSocket handshakes want 16 random bytes in ordinary base64.
pub fn websocket_key(nonce: &str) -> String {
    STANDARD.encode(decode::<NONCE_BYTES>(nonce).unwrap_or_default())
}

/// The host is part of the signed text, so a request signed for one server is
/// useless on another.
pub fn request_message(
    method: &str,
    host: &str,
    path_and_query: &str,
    body: &[u8],
    timestamp: i64,
    nonce: &str,
) -> String {
    let body_hash = sha256_b64(body);
    format!("rivet-request-v1\n{method}\n{host}\n{path_and_query}\n{body_hash}\n{timestamp}\n{nonce}")
}

pub fn login_message(host: &str, challenge: &str) -> String {
    format!("rivet-login-v1\n{host}\n{challenge}")
}

pub fn timestamp_is_fresh(timestamp: i64, now: i64) -> bool {
    now.checked_sub(timestamp).is_some_and(|age| age.unsigned_abs() <= MAX_CLOCK_SKEW as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_signed_part_changes_the_message() {
        let base = request_message("GET", "a.example", "/v1/me", b"", 100, "n");
        for other in [
            request_message("POST", "a.example", "/v1/me", b"", 100, "n"),
            request_message("GET", "b.example", "/v1/me", b"", 100, "n"),
            request_message("GET", "a.example", "/v1/me?x=1", b"", 100, "n"),
            request_message("GET", "a.example", "/v1/me", b"x", 100, "n"),
            request_message("GET", "a.example", "/v1/me", b"", 101, "n"),
            request_message("GET", "a.example", "/v1/me", b"", 100, "m"),
        ] {
            assert_ne!(base, other);
        }
    }

    #[test]
    fn stale_and_future_timestamps_are_rejected() {
        assert!(timestamp_is_fresh(1000, 1000));
        assert!(timestamp_is_fresh(940, 1000));
        assert!(!timestamp_is_fresh(939, 1000));
        assert!(!timestamp_is_fresh(1061, 1000));
        assert!(!timestamp_is_fresh(i64::MIN, 1000));
    }

    #[test]
    fn decode_requires_the_exact_length() {
        let text = encode(&[7u8; 32]);
        assert_eq!(decode::<32>(&text), Some([7u8; 32]));
        assert_eq!(decode::<64>(&text), None);
        assert_eq!(decode::<32>("not base64!"), None);
    }
}
