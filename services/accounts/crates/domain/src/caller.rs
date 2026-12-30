use crate::account::Account;
use crate::clock::EpochMillis;
use crate::secrets::Digest;
use crate::session::Session;

// The credentials a request sends, each by its token's digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Presented {
    Nothing,
    // Of a shape no session's token has, or two of one kind.
    Malformed,
    One(Digest),
    Both { cookie: Digest, bearer: Digest },
}

// Whom a request is served as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    Anonymous,
    SignedIn(Box<SignedIn>),
    // One credential, whose session has ended: a browser's whose person signed out elsewhere.
    Lapsed,
    Refused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedIn {
    account: Account,
    session: Session,
}

impl SignedIn {
    // None where the session is over, or its account is closed.
    pub fn new(session: Session, account: Account, now: EpochMillis) -> Option<Self> {
        let is_open = session.is_live(now) && account.close().is_none();
        is_open.then_some(Self { account, session })
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn with_session(self, session: Session) -> Self {
        Self { session, ..self }
    }
}

impl Caller {
    pub fn alone(held: Option<SignedIn>) -> Self {
        held.map_or(Self::Lapsed, |held| Self::SignedIn(Box::new(held)))
    }

    // A cookie and a bearer sent together name one account, and the cookie's session is the one served.
    pub fn beside(cookie: Option<SignedIn>, bearer: Option<SignedIn>) -> Self {
        match (cookie, bearer) {
            (Some(cookie), Some(bearer)) if cookie.account.id() == bearer.account.id() => {
                Self::SignedIn(Box::new(cookie))
            }
            (_, _) => Self::Refused,
        }
    }

    pub fn signed_in(&self) -> Option<&SignedIn> {
        match self {
            Self::SignedIn(signed_in) => Some(signed_in),
            Self::Anonymous | Self::Lapsed | Self::Refused => None,
        }
    }
}
