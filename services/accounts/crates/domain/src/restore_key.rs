use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;

use crate::secrets::Digest;
use crate::session::SessionId;
use crate::version::Version;

// The name a phone's services gave a key, in base64url.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreKeyId(String);

impl RestoreKeyId {
    const FEWEST_BYTES: usize = 16;
    const MOST_BYTES: usize = 1_023;

    pub fn parse(id: &[u8]) -> Option<Self> {
        let is_whole = (Self::FEWEST_BYTES..=Self::MOST_BYTES).contains(&id.len());
        is_whole.then(|| Self(BASE64_URL_SAFE_NO_PAD.encode(id)))
    }

    pub fn stored(id: String) -> Self {
        Self(id)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// The half of a key that proves what the other signed: a point of P-256, written whole. The other never leaves the phone's services.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicHalf([u8; Self::BYTES]);

impl PublicHalf {
    pub const BYTES: usize = 65;
    const WHOLE: u8 = 4;

    pub fn new(x: &[u8; 32], y: &[u8; 32]) -> Self {
        let mut point = [Self::WHOLE; Self::BYTES];
        point[1..33].copy_from_slice(x);
        point[33..].copy_from_slice(y);
        Self(point)
    }

    pub fn stored(point: &[u8]) -> Option<Self> {
        point.try_into().ok().map(Self)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

// What a phone's services answer when they have made a key for our app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MadeKey {
    pub id: RestoreKeyId,
    pub public_half: PublicHalf,
}

// The key that comes along to a person's next phone. It hangs on the session that kept it, so whatever ends the session ends the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreKey {
    id: RestoreKeyId,
    public_half: PublicHalf,
    session: SessionId,
    version: Version,
}

impl RestoreKey {
    pub fn new(made: MadeKey, session: SessionId) -> Self {
        Self {
            id: made.id,
            public_half: made.public_half,
            session,
            version: Version::NEW,
        }
    }

    pub fn stored(
        id: RestoreKeyId,
        public_half: PublicHalf,
        session: SessionId,
        version: Version,
    ) -> Self {
        Self {
            id,
            public_half,
            session,
            version,
        }
    }

    // A phone holds one key for us, so the one it made last stands in the place of the one before.
    pub fn replaced(self, made: MadeKey) -> Self {
        Self {
            id: made.id,
            public_half: made.public_half,
            ..self
        }
    }

    pub fn id(&self) -> &RestoreKeyId {
        &self.id
    }

    pub fn public_half(&self) -> &PublicHalf {
        &self.public_half
    }

    pub fn session(&self) -> SessionId {
        self.session
    }

    pub fn version(&self) -> Version {
        self.version
    }
}

// A challenge of ours that a phone says it signed with the key of that name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedChallenge {
    pub key: RestoreKeyId,
    pub challenge: Digest,
    // What the signature is over.
    pub signed: Vec<u8>,
    pub signature: Vec<u8>,
}

pub trait SignatureJudge: Send + Sync {
    fn is_signed_by(&self, public_half: &PublicHalf, answer: &SignedChallenge) -> bool;
}
