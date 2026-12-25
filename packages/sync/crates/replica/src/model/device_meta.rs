use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::BodyError;
use crate::store::body::{Body, Members};
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Key, Table};

// An open sign-out: flushing until its deadline, or waiting for the person's decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignOutPhase {
    Flush { deadline: u64 },
    Decision,
}

// The sign-out one instance of a shared store began, which the others obey.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignOut {
    holder: Box<str>,
    phase: SignOutPhase,
}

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

// The last session a store heard its host holds: whose it is, and the replica it last pushed for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    id: Box<str>,
    account: AccountId,
    pushed_replica: Option<ReplicaId>,
    state: SessionState,
}

// The build the server refused, which holds every engine of exactly that build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeStop {
    app_version: Box<str>,
    schema: u64,
}

// What a finished sign-out leaves its host to clear from the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanupOwed {
    account: AccountId,
    token: Box<str>,
}

// A random token for a whole local database, kept in it and outside every backup: a store that differs from its copy was restored or cloned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkGuard(Box<str>);

impl ForkGuard {
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// The one record of a local database: what holds for the device whichever replica is active.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceMeta {
    fork_guard: Option<ForkGuard>,
    pending_sign_in: Option<AccountId>,
    sign_out: Option<SignOut>,
    upgrade_stop: Option<UpgradeStop>,
    cleanup_owed: Option<CleanupOwed>,
    session: Option<Session>,
    former_replicas: Option<Vec<ReplicaId>>,
    store_cleared: Option<AccountId>,
}

impl DeviceMeta {
    const TABLE: Table = Table::DeviceMeta;
    const MEMBERS: [&str; 8] = [
        "forkGuard",
        "pendingSignIn",
        "signOut",
        "upgradeStop",
        "cleanupOwed",
        "session",
        "formerReplicas",
        "storeCleared",
    ];

    pub fn key() -> Key {
        Key::new(Self::TABLE, Vec::new())
    }

    // The device's record from the law's form of it, which is its body.
    pub fn new(meta: &Json) -> Result<Self, BodyError> {
        let members = Members::new(Self::TABLE, "meta", meta, &Self::MEMBERS)?;
        let part = |member: &'static str, names: &[&str]| match members.get(member) {
            Some(value) => Members::new(Self::TABLE, member, value, names).map(Some),
            None => Ok(None),
        };
        let account = |part: &Members<'_>| {
            let account = AccountId::new(part.text("account")?);
            account.map_err(|_| part.not_a("account", "an account id"))
        };
        let replica = |members: &Members<'_>, member: &'static str, id: &Json| {
            let id = id.as_str().and_then(|id| ReplicaId::new(id).ok());
            id.ok_or_else(|| members.not_a(member, "a replica id"))
        };

        let sign_out = match part("signOut", &["holder", "phase", "deadline"])? {
            Some(sign_out) => {
                let phase = match (
                    sign_out.text("phase")?,
                    sign_out.optional_count("deadline")?,
                ) {
                    ("flush", Some(deadline)) => SignOutPhase::Flush { deadline },
                    ("decision", None) => SignOutPhase::Decision,
                    _ => return Err(sign_out.not_a("phase", "flush with a deadline, or decision")),
                };
                let holder = sign_out.text("holder")?.into();
                Some(SignOut { holder, phase })
            }
            None => None,
        };

        let session = match part("session", &["id", "account", "pushedReplica", "state"])? {
            Some(session) => {
                let state = session.text("state")?;
                let state = SessionState::ALL.into_iter().find(|known| known.name() == state);
                let pushed_replica = match session.nullable("pushedReplica")? {
                    Some(id) => Some(replica(&session, "pushedReplica", id)?),
                    None => None,
                };
                Some(Session {
                    id: session.text("id")?.into(),
                    account: account(&session)?,
                    pushed_replica,
                    state: state.ok_or_else(|| session.not_a("state", "held, owed or ended"))?,
                })
            }
            None => None,
        };

        let upgrade_stop = match part("upgradeStop", &["appVersion", "schema"])? {
            Some(stop) => Some(UpgradeStop {
                app_version: stop.text("appVersion")?.into(),
                schema: stop.count("schema")?,
            }),
            None => None,
        };
        let cleanup_owed = match part("cleanupOwed", &["account", "token"])? {
            Some(owed) => Some(CleanupOwed {
                account: account(&owed)?,
                token: owed.text("token")?.into(),
            }),
            None => None,
        };
        let former_replicas = match members.optional_items("formerReplicas")? {
            Some(ids) => {
                let ids = ids.iter().map(|id| replica(&members, "formerReplicas", id));
                Some(ids.collect::<Result<Vec<ReplicaId>, BodyError>>()?)
            }
            None => None,
        };

        Ok(Self {
            fork_guard: members.optional_text("forkGuard")?.map(ForkGuard::new),
            pending_sign_in: part("pendingSignIn", &["account"])?
                .as_ref()
                .map(account)
                .transpose()?,
            sign_out,
            upgrade_stop,
            cleanup_owed,
            session,
            former_replicas,
            store_cleared: part("storeCleared", &["account"])?.as_ref().map(account).transpose()?,
        })
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn canonical(&self) -> Canonical {
        let account = |account: &AccountId| ObjectBuilder::new().str("account", account.as_str());
        let mut meta = ObjectBuilder::new();

        if let Some(guard) = &self.fork_guard {
            meta = meta.str("forkGuard", guard.as_str());
        }
        if let Some(pending) = &self.pending_sign_in {
            meta = meta.json("pendingSignIn", account(pending).object());
        }
        if let Some(sign_out) = &self.sign_out {
            let open = ObjectBuilder::new().str("holder", &sign_out.holder);
            let open = match sign_out.phase {
                SignOutPhase::Flush { deadline } => {
                    open.str("phase", "flush").count("deadline", deadline)
                }
                SignOutPhase::Decision => open.str("phase", "decision"),
            };
            meta = meta.json("signOut", open.object());
        }
        if let Some(stop) = &self.upgrade_stop {
            let stop = ObjectBuilder::new()
                .str("appVersion", &stop.app_version)
                .count("schema", stop.schema);
            meta = meta.json("upgradeStop", stop.object());
        }
        if let Some(owed) = &self.cleanup_owed {
            meta = meta.json(
                "cleanupOwed",
                account(&owed.account).str("token", &owed.token).object(),
            );
        }
        if let Some(session) = &self.session {
            let pushed = session.pushed_replica.as_ref();
            let pushed = pushed.map_or(Json::Null, |id| Json::String(id.as_str().into()));
            let session = account(&session.account)
                .str("id", &session.id)
                .json("pushedReplica", pushed)
                .str("state", session.state.name());
            meta = meta.json("session", session.object());
        }
        if let Some(former) = &self.former_replicas {
            let ids = former.iter().map(|id| Json::String(id.as_str().into())).collect();
            meta = meta.json("formerReplicas", Json::Array(ids));
        }
        if let Some(cleared) = &self.store_cleared {
            meta = meta.json("storeCleared", account(cleared).object());
        }

        Canonical::new(&meta.object())
    }
}

impl Entity for DeviceMeta {
    fn keys(&self) -> Vec<Key> {
        vec![Self::key()]
    }

    fn decode(bodies: &Bodies<'_>, _: &Registry) -> Result<Self, BodyError> {
        Self::new(&bodies.whole().json()?)
    }
}

impl Stored for DeviceMeta {
    fn stored(&self) -> Vec<StoredRecord> {
        let body = Body::new(Self::key(), self.canonical());
        vec![StoredRecord::new(body, Vec::new())]
    }
}
