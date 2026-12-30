use sync_core::id::{AccountId, ReplicaId};
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::BodyError;
use crate::store::body::Members;

// The id a server gives a browser's session. It proves nothing to that server, so a store may keep it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionId(Box<str>);

impl SessionId {
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// The session a host knew its store to know, as it asked for something that takes time: none where the store knew none. A store that knows another by now has heard more since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownSession(Option<SessionId>);

impl KnownSession {
    pub fn new(session: Option<SessionId>) -> Self {
        Self(session)
    }

    // A session by its id, or null; none of any other form.
    pub fn decode(known: &Json) -> Option<Self> {
        match known {
            Json::Null => Some(Self(None)),
            Json::String(id) => Some(Self(Some(SessionId::new(id)))),
            Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_) => None,
        }
    }
}

// What a host signs in and turns away from a sign-in by: the account whose credential it holds itself, or the browser's session, of whose cookie no engine sees anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInAs {
    Account(AccountId),
    Session(SessionId),
}

impl SignInAs {
    // One of the two members of a call that say it; none where it says neither, both, or no id.
    pub fn decode(account: Option<&Json>, session: Option<&Json>) -> Option<Self> {
        match (account, session) {
            (Some(account), None) => AccountId::new(account.as_str()?).ok().map(Self::Account),
            (None, Some(session)) => Some(Self::Session(SessionId::new(session.as_str()?))),
            (Some(_), Some(_)) | (None, None) => None,
        }
    }
}

// Where a session is on its way out: the browser holds it, the person ended it here and the server is yet to hear of that, or the server has answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Held,
    Owed,
    Ended,
}

impl SessionState {
    pub const ALL: [Self; 3] = [Self::Held, Self::Owed, Self::Ended];

    pub fn name(self) -> &'static str {
        match self {
            Self::Held => "held",
            Self::Owed => "owed",
            Self::Ended => "ended",
        }
    }
}

// The last session a store heard its browser holds: whose it is, and the replica it last pushed for to this store's service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    id: SessionId,
    account: AccountId,
    pushed_replica: Option<ReplicaId>,
    state: SessionState,
}

impl Session {
    // A session as a read of the account names it, which the browser holds.
    pub fn new(id: SessionId, account: AccountId, pushed_replica: Option<ReplicaId>) -> Self {
        Self {
            id,
            account,
            pushed_replica,
            state: SessionState::Held,
        }
    }

    // What a read of the account found of it, in the form it crosses in; none of any other form.
    pub fn decode(read: &Json) -> Option<Self> {
        let members = read.as_object()?;
        let members = members.holds_only(&["id", "account", "pushedReplica"]).then_some(members)?;

        let id = SessionId::new(members.get("id")?.as_str()?);
        let account = AccountId::new(members.get("account")?.as_str()?).ok()?;
        let pushed_replica = match members.get("pushedReplica")? {
            Json::Null => None,
            replica @ (Json::Bool(_)
            | Json::Number(_)
            | Json::String(_)
            | Json::Array(_)
            | Json::Object(_)) => Some(ReplicaId::new(replica.as_str()?).ok()?),
        };

        Some(Self::new(id, account, pushed_replica))
    }

    // The session as the store's own record holds it.
    pub fn read(members: &Members<'_>) -> Result<Self, BodyError> {
        let account = AccountId::new(members.text("account")?);
        let pushed_replica = match members.nullable("pushedReplica")? {
            Some(id) => {
                let id = id.as_str().map(ReplicaId::new).and_then(Result::ok);
                Some(id.ok_or_else(|| members.not_a("pushedReplica", "a replica id"))?)
            }
            None => None,
        };
        let state = members.text("state")?;
        let state = SessionState::ALL.into_iter().find(|known| known.name() == state);

        Ok(Self {
            id: SessionId::new(members.text("id")?),
            account: account.map_err(|_| members.not_a("account", "an account id"))?,
            pushed_replica,
            state: state.ok_or_else(|| members.not_a("state", "held, owed or ended"))?,
        })
    }

    pub fn to_json(&self) -> Json {
        let pushed = self.pushed_replica.as_ref().map(ReplicaId::as_str);
        let session = ObjectBuilder::new()
            .str("id", self.id.as_str())
            .str("account", self.account.as_str())
            .str_or_null("pushedReplica", pushed)
            .str("state", self.state.name());
        session.object()
    }

    pub fn id(&self) -> &SessionId {
        &self.id
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn pushed_replica(&self) -> Option<&ReplicaId> {
        self.pushed_replica.as_ref()
    }

    pub fn state(&self) -> SessionState {
        self.state
    }

    // The session once the person ended it here, by a sign-out or by turning away from a sign-in: the server is owed its end. One that is on its way out already stands.
    pub fn owed(self) -> Self {
        let state = match self.state {
            SessionState::Held | SessionState::Owed => SessionState::Owed,
            SessionState::Ended => SessionState::Ended,
        };
        Self { state, ..self }
    }

    // The session once the server answered its end, which it answers of one that is owed it.
    pub fn ended(self) -> Self {
        let state = match self.state {
            SessionState::Owed | SessionState::Ended => SessionState::Ended,
            SessionState::Held => SessionState::Held,
        };
        Self { state, ..self }
    }
}
