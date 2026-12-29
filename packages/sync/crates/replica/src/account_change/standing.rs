use sync_core::id::{AccountId, ReplicaId};
use sync_core::json::{Json, ObjectBuilder};

use crate::model::device_meta::{CleanupOwed, DeviceMeta};
use crate::model::open_sign_out::OpenSignOut;
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::model::session::{Session, SessionState};

// The replica an account that signed out left in a store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftReplica {
    replica: ReplicaId,
    account: AccountId,
}

impl LeftReplica {
    pub fn new(replica: ReplicaId, account: AccountId) -> Self {
        Self { replica, account }
    }

    pub fn replica(&self) -> &ReplicaId {
        &self.replica
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }
}

// Where one store stands in an account change: all that the order of a change over several stores reads of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreStanding {
    account: Option<AccountId>,
    auth_paused: bool,
    left: Vec<LeftReplica>,
    pending_sign_in: Option<AccountId>,
    session: Option<Session>,
    sign_out: Option<OpenSignOut>,
    cleanup_owed: Option<CleanupOwed>,
}

impl StoreStanding {
    // Of the device's record it keeps the rows an account change reads.
    pub fn new(
        device: &DeviceMeta,
        account: Option<AccountId>,
        auth_paused: bool,
        left: Vec<LeftReplica>,
    ) -> Self {
        Self {
            account,
            auth_paused,
            left,
            pending_sign_in: device.pending_sign_in().cloned(),
            session: device.session().cloned(),
            sign_out: device.sign_out().cloned(),
            cleanup_owed: device.cleanup_owed().cloned(),
        }
    }

    // Where a store of these records stands; none for one that holds no active replica, which no engine started.
    pub fn stored(device: &DeviceMeta, replicas: &Replicas) -> Option<Self> {
        let active = replicas.active()?;
        let account = match active.state() {
            ReplicaState::Bound(account) => Some(account.clone()),
            ReplicaState::Anon => None,
            ReplicaState::Dormant(_) => unreachable!("a dormant replica is never the active one"),
        };

        let left = replicas.metas().iter().filter_map(|meta| match meta.state() {
            ReplicaState::Dormant(account) => {
                Some(LeftReplica::new(*meta.replica(), account.clone()))
            }
            ReplicaState::Anon | ReplicaState::Bound(_) => None,
        });
        let mut left: Vec<LeftReplica> = left.collect();
        left.sort_by_key(|left| left.replica);

        Some(Self::new(device, account, active.is_paused(), left))
    }

    // The form it crosses in, read back: the device's record says its rows as it stores them.
    pub fn decode(standing: &Json) -> Option<Self> {
        let members = standing.as_object()?;
        let account = match members.get("account")? {
            Json::Null => None,
            account @ (Json::Bool(_)
            | Json::Number(_)
            | Json::String(_)
            | Json::Array(_)
            | Json::Object(_)) => Some(AccountId::new(account.as_str()?).ok()?),
        };

        let left = members.get("dormant")?.as_array()?.iter().map(|left| {
            let left = left.as_object().filter(|left| left.holds_only(&["account", "replica"]))?;
            let replica = ReplicaId::new(left.get("replica")?.as_str()?).ok()?;
            let account = AccountId::new(left.get("account")?.as_str()?).ok()?;
            Some(LeftReplica::new(replica, account))
        });

        let own = ["account", "authPaused", "dormant"];
        let rows = members.members().iter().filter(|(name, _)| !own.contains(&&**name));
        let rows = rows.fold(ObjectBuilder::new(), |rows, (name, row)| {
            rows.json(name, row.clone())
        });
        let device = DeviceMeta::new(&rows.object()).ok()?;

        let auth_paused = members.get("authPaused")?.as_bool()?;
        let left = left.collect::<Option<Vec<LeftReplica>>>()?;
        Some(Self::new(&device, account, auth_paused, left))
    }

    pub fn to_json(&self) -> Json {
        let left = self.left.iter().map(|left| {
            let named = ObjectBuilder::new().str("replica", left.replica.as_str());
            named.str("account", left.account.as_str()).object()
        });
        let mut standing = ObjectBuilder::new()
            .str_or_null("account", self.account.as_ref().map(AccountId::as_str))
            .bool("authPaused", self.auth_paused)
            .json("dormant", Json::Array(left.collect()));

        if let Some(pending) = &self.pending_sign_in {
            let pending = ObjectBuilder::new().str("account", pending.as_str());
            standing = standing.json("pendingSignIn", pending.object());
        }
        if let Some(session) = &self.session {
            standing = standing.json("session", session.to_json());
        }
        if let Some(sign_out) = &self.sign_out {
            standing = standing.json("signOut", sign_out.to_json());
        }
        if let Some(owed) = &self.cleanup_owed {
            standing = standing.json("cleanupOwed", owed.to_json());
        }
        standing.object()
    }

    // The account signed in to the store; none while nobody is.
    pub fn account(&self) -> Option<&AccountId> {
        self.account.as_ref()
    }

    pub fn is_bound_to(&self, account: &AccountId) -> bool {
        self.account.as_ref() == Some(account)
    }

    // Whether the account signed in has to sign in again before the store sends.
    pub fn is_paused(&self) -> bool {
        self.auth_paused
    }

    // What accounts that signed out left here, in the order of their replicas' ids.
    pub fn left(&self) -> &[LeftReplica] {
        &self.left
    }

    pub fn pending_sign_in(&self) -> Option<&AccountId> {
        self.pending_sign_in.as_ref()
    }

    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    // The browser's session, while the browser holds it.
    pub fn held_session(&self) -> Option<&Session> {
        self.session.as_ref().filter(|session| session.state() == SessionState::Held)
    }

    // The browser's session, where the server is yet to hear of its end.
    pub fn owed_session(&self) -> Option<&Session> {
        self.session.as_ref().filter(|session| session.state() == SessionState::Owed)
    }

    pub fn sign_out(&self) -> Option<&OpenSignOut> {
        self.sign_out.as_ref()
    }

    pub fn cleanup_owed(&self) -> Option<&CleanupOwed> {
        self.cleanup_owed.as_ref()
    }
}
