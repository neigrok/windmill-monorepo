use std::time::Duration;

use crate::clock::EpochMillis;
use crate::secrets::Digest;

// A word of ours that Google signs into its statement on a phone. The first sign-in to bring it back takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoogleNonce {
    digest: Digest,
    expires_at: EpochMillis,
}

impl GoogleNonce {
    pub const LIFETIME: Duration = Duration::from_secs(15 * 60);

    pub fn new(digest: Digest, now: EpochMillis) -> Self {
        Self {
            digest,
            expires_at: now.after(Self::LIFETIME),
        }
    }

    pub fn stored(digest: Digest, expires_at: EpochMillis) -> Self {
        Self { digest, expires_at }
    }

    pub fn digest(&self) -> &Digest {
        &self.digest
    }

    pub fn expires_at(&self) -> EpochMillis {
        self.expires_at
    }

    pub fn is_live(&self, now: EpochMillis) -> bool {
        now < self.expires_at
    }
}
