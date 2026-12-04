use hmac::{Hmac, Mac};
use sha2::Sha256;

/// Comparing secrets without leaking them through timing. `==` stops at the first byte that
/// differs, and over enough requests that difference is measurable: a token gets guessed one
/// byte at a time.
pub struct Secret;

impl Secret {
    /// Whether `given` is `expected`, in constant time. An empty `expected` matches nothing, so
    /// a secret left unset never lets everyone in.
    pub fn matches(expected: &str, given: &str) -> bool {
        let (expected, given) = (expected.as_bytes(), given.as_bytes());
        if expected.is_empty() || expected.len() != given.len() {
            return false;
        }
        expected.iter().zip(given).fold(0, |diff, (a, b)| diff | (a ^ b)) == 0
    }

    /// Whether `signature` is the hex HMAC-SHA256 of `body` under `secret`, as GitHub and most
    /// webhook senders sign. `body` must be the raw bytes: re-encoding changes them. A
    /// `sha256=` prefix is accepted.
    pub fn signed(body: &[u8], signature: &str, secret: &str) -> bool {
        let signature = signature.trim().strip_prefix("sha256=").unwrap_or(signature.trim());
        if secret.is_empty() || signature.is_empty() {
            return false;
        }
        let Ok(signature) = hex::decode(signature) else {
            return false;
        };
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
            return false;
        };
        mac.update(body);
        mac.verify_slice(&signature).is_ok()
    }

    /// The hex HMAC-SHA256 of `body`, for signing what the bot sends and for tests.
    pub fn sign(body: &[u8], secret: &str) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key length");
        mac.update(body);
        hex::encode(mac.finalize().into_bytes())
    }
}
