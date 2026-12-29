use std::fmt;

use sha2::{Digest as _, Sha256};
use uuid::Uuid;

// What a person or an agent holds to be known by. Only its digest is stored, and it prints nowhere.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    // Thirty-two random bytes in base64url.
    pub const LETTERS: usize = 43;

    pub fn new(token: String) -> Self {
        Self(token)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn digest(&self) -> Digest {
        Digest::new(&self.0)
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Token(..)")
    }
}

// The six digits a person types from their mail, the twin of the link beside it.
#[derive(Clone, PartialEq, Eq)]
pub struct SignInCode(String);

impl SignInCode {
    pub const DIGITS: usize = 6;

    // None unless it is six ASCII digits.
    pub fn parse(code: &str) -> Option<Self> {
        let is_whole = code.len() == Self::DIGITS && code.bytes().all(|byte| byte.is_ascii_digit());
        is_whole.then(|| Self(code.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn digest(&self) -> Digest {
        Digest::new(&self.0)
    }
}

impl fmt::Debug for SignInCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SignInCode(..)")
    }
}

// The SHA-256 of a secret in lowercase hex, the only form of it at rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Digest(String);

impl Digest {
    pub const LETTERS: usize = 64;

    pub fn new(secret: &str) -> Self {
        Self::over(secret.as_bytes())
    }

    pub fn over(secret: &[u8]) -> Self {
        let hashed = Sha256::digest(secret);
        Self(hashed.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    pub fn stored(hex: String) -> Self {
        Self(hex)
    }

    // One that somebody else took of a secret they keep. None unless it is written as ours are.
    pub fn parse(hex: &str) -> Option<Self> {
        let is_whole = hex.len() == Self::LETTERS
            && hex.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        is_whole.then(|| Self(hex.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// A secret kept to be used again, sealed under a key that is not stored with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedSecret {
    pub key_id: String,
    pub sealed: String,
}

// Where secrets and ids come from: the operating system's randomness in the service, a fixed row of them in tests.
pub trait Mint: Send + Sync {
    fn token(&self) -> Token;

    fn code(&self) -> SignInCode;

    fn id(&self) -> Uuid;
}
