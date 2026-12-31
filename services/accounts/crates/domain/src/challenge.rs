use std::time::Duration;

use crate::clock::EpochMillis;
use crate::secrets::Digest;

// Whose signature a challenge comes back under. One that was given for the one is none to the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signer {
    Google,
    RestoreKey,
}

impl Signer {
    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::RestoreKey => "restore-key",
        }
    }
}

// A word of ours that is signed into a statement, so that one made for another sign-in opens nothing. The first to bring it back takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Challenge {
    digest: Digest,
    signer: Signer,
    expires_at: EpochMillis,
}

impl Challenge {
    pub const LIFETIME: Duration = Duration::from_secs(15 * 60);

    pub fn new(digest: Digest, signer: Signer, now: EpochMillis) -> Self {
        Self {
            digest,
            signer,
            expires_at: now.after(Self::LIFETIME),
        }
    }

    pub fn stored(digest: Digest, signer: Signer, expires_at: EpochMillis) -> Self {
        Self {
            digest,
            signer,
            expires_at,
        }
    }

    pub fn digest(&self) -> &Digest {
        &self.digest
    }

    pub fn signer(&self) -> Signer {
        self.signer
    }

    pub fn expires_at(&self) -> EpochMillis {
        self.expires_at
    }

    pub fn is_live(&self, now: EpochMillis) -> bool {
        now < self.expires_at
    }
}
