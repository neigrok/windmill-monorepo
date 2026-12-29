use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

// A secret a request carries, which nothing prints.
#[derive(Clone)]
pub struct Secret(Box<str>);

impl Secret {
    pub fn new(secret: &str) -> Self {
        Self(secret.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    // Both SHA-256 digests compared in constant time, so a refusal's timing tells nothing of the secret or its length.
    pub fn admits(&self, presented: &str) -> bool {
        let kept = Sha256::digest(self.0.as_bytes());
        let presented = Sha256::digest(presented.as_bytes());

        kept.as_slice().ct_eq(presented.as_slice()).into()
    }
}
