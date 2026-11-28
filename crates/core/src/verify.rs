use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

/// Verify a GitHub/Jira style `sha256=<hex>` HMAC-SHA256 signature over `body`.
pub fn hmac_sha256_hex(secret: &[u8], body: &[u8], header: &str) -> bool {
    let Some(hex_sig) = header.trim().strip_prefix("sha256=") else {
        return false;
    };
    let Ok(sig) = hex::decode(hex_sig) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret) else {
        return false;
    };
    mac.update(body);
    mac.verify_slice(&sig).is_ok()
}

/// Constant-time equality for GitLab's shared `X-Gitlab-Token`.
pub fn token_eq(expected: &str, got: &str) -> bool {
    expected.as_bytes().ct_eq(got.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_roundtrip() {
        let mut mac = Hmac::<Sha256>::new_from_slice(b"s3cret").unwrap();
        mac.update(b"{}");
        let header = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
        assert!(hmac_sha256_hex(b"s3cret", b"{}", &header));
        assert!(!hmac_sha256_hex(b"other", b"{}", &header));
        assert!(!hmac_sha256_hex(b"s3cret", b"{} ", &header));
        assert!(!hmac_sha256_hex(b"s3cret", b"{}", "garbage"));
    }

    #[test]
    fn token() {
        assert!(token_eq("abc", "abc"));
        assert!(!token_eq("abc", "abd"));
        assert!(!token_eq("abc", "ab"));
    }
}
