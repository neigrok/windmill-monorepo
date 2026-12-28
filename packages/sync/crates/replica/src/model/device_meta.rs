use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::BodyError;
use crate::store::body::{Body, Members};
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Key, Table};
use crate::store::slice::{Found, SliceReader};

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

// The copy of the fork guard a host keeps outside every backup, as it reads it at a start. The web keeps none; a phone's may be missing, which a restore or a first launch leaves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackupCopy {
    NotKept,
    Missing,
    Held(ForkGuard),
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
    // The registry version the store's keys and counts were made for, which the store keeps beside the law's record and no canonical device names. None in a store that never said.
    keyed_for: Option<u64>,
}

impl DeviceMeta {
    const TABLE: Table = Table::DeviceMeta;
    const LAW: [&str; 8] = [
        "forkGuard",
        "pendingSignIn",
        "signOut",
        "upgradeStop",
        "cleanupOwed",
        "session",
        "formerReplicas",
        "storeCleared",
    ];
    const BODY: [&str; 9] = [
        "forkGuard",
        "pendingSignIn",
        "signOut",
        "upgradeStop",
        "cleanupOwed",
        "session",
        "formerReplicas",
        "storeCleared",
        "keyedFor",
    ];

    pub fn key() -> Key {
        Key::new(Self::TABLE, Vec::new())
    }

    // The device's record as a slice holds it, which a store that never wrote one holds empty; none where the slice lacks it.
    pub fn find(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
    ) -> Result<Option<Self>, BodyError> {
        match reader.find(&Self::key()) {
            Found::Body(device) => Self::read(device, &[], registry).map(Some),
            Found::Absent => Ok(Some(Self::default())),
            Found::Lacking => Ok(None),
        }
    }

    // The device's record from the law's form of it, which says nothing of what its keys were made for.
    pub fn new(meta: &Json) -> Result<Self, BodyError> {
        let members = Members::new(Self::TABLE, "meta", meta, &Self::LAW)?;

        Self::read_members(&members, None)
    }

    // The members the law names, which a body and the law's form both hold, with what a body alone says.
    fn read_members(members: &Members<'_>, keyed_for: Option<u64>) -> Result<Self, BodyError> {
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
                let ids = ids.iter().map(|id| replica(members, "formerReplicas", id));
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
            keyed_for,
        })
    }

    pub fn fork_guard(&self) -> Option<&ForkGuard> {
        self.fork_guard.as_ref()
    }

    // The account of a sign-in left incomplete, which its host resumes at the next start.
    pub fn pending_sign_in(&self) -> Option<&AccountId> {
        self.pending_sign_in.as_ref()
    }

    // The sign-out an instance of a shared store began and nobody has ended, which no sign-in passes.
    pub fn sign_out(&self) -> Option<&SignOut> {
        self.sign_out.as_ref()
    }

    pub fn keyed_for(&self) -> Option<u64> {
        self.keyed_for
    }

    // Whether the store was restored or cloned since its host last saved its copy of the guard: the host keeps a copy, the store holds a guard, and the copy is missing or another. A store that holds no guard has none to differ from.
    pub fn forked(&self, backup: &BackupCopy) -> bool {
        match (backup, &self.fork_guard) {
            (BackupCopy::NotKept, _) | (BackupCopy::Missing | BackupCopy::Held(_), None) => false,
            (BackupCopy::Missing, Some(_)) => true,
            (BackupCopy::Held(copy), Some(guard)) => copy != guard,
        }
    }

    // Whether a start mints a guard for the store: its host keeps a copy, and the store holds none yet or forked from the one it holds.
    pub fn lacks_guard(&self, backup: &BackupCopy) -> bool {
        match backup {
            BackupCopy::NotKept => false,
            BackupCopy::Missing | BackupCopy::Held(_) => {
                self.fork_guard.is_none() || self.forked(backup)
            }
        }
    }

    pub fn with_fork_guard(self, guard: ForkGuard) -> Self {
        Self {
            fork_guard: Some(guard),
            ..self
        }
    }

    // The record while a sign-in waits for the person's answer, or once none does.
    pub fn with_pending_sign_in(self, account: Option<AccountId>) -> Self {
        Self {
            pending_sign_in: account,
            ..self
        }
    }

    // The record of a store whose keys and counts a registry of this version made.
    pub fn with_keyed_for(self, registry_version: u64) -> Self {
        Self {
            keyed_for: Some(registry_version),
            ..self
        }
    }

    // The record while the store is keyed again: until the last of it is, no registry finds it keyed for itself, the one that keyed it before included.
    pub fn without_keyed_for(self) -> Self {
        Self {
            keyed_for: None,
            ..self
        }
    }

    // Whether the law's record says nothing: what a store keeps beside it is none of it.
    pub fn is_empty(&self) -> bool {
        self.clone().without_keyed_for() == Self::default()
    }

    // The law's form: the device's record without what a store keeps beside it.
    pub fn canonical(&self) -> Canonical {
        Canonical::new(&self.law().object())
    }

    // The members the law names, which a body and the law's form both hold.
    fn law(&self) -> ObjectBuilder {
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

        meta
    }
}

impl Entity for DeviceMeta {
    fn keys(&self) -> Vec<Key> {
        vec![Self::key()]
    }

    fn decode(bodies: &Bodies<'_>, _: &Registry) -> Result<Self, BodyError> {
        let json = bodies.whole().json()?;
        let members = Members::new(Self::TABLE, "meta", &json, &Self::BODY)?;
        let keyed_for = members.optional_count("keyedFor")?;

        Self::read_members(&members, keyed_for)
    }
}

impl Stored for DeviceMeta {
    fn stored(&self) -> Vec<StoredRecord> {
        let record = match self.keyed_for {
            Some(registry_version) => self.law().count("keyedFor", registry_version),
            None => self.law(),
        };

        let body = Body::new(Self::key(), Canonical::new(&record.object()));
        vec![StoredRecord::new(body, Vec::new())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errors::BodyFault;

    #[test]
    fn a_store_forked_from_a_copy_that_is_missing_or_another_and_takes_a_guard_where_it_holds_none_or_forked()
     {
        let first = ForkGuard::new("fg_first");
        let unguarded = DeviceMeta::default();
        let guarded = DeviceMeta::default().with_fork_guard(first.clone());
        let copies = [
            BackupCopy::NotKept,
            BackupCopy::Missing,
            BackupCopy::Held(first),
            BackupCopy::Held(ForkGuard::new("fg_other")),
        ];
        let judged = |meta: &DeviceMeta| {
            copies.each_ref().map(|copy| (meta.forked(copy), meta.lacks_guard(copy)))
        };

        // Whether it forked, and whether it takes a guard: for a host that keeps no copy, one whose copy is missing, one that holds the store's own, and one that holds another.
        assert_eq!(
            judged(&unguarded),
            [(false, false), (false, true), (false, true), (false, true)]
        );
        assert_eq!(
            judged(&guarded),
            [(false, false), (true, true), (false, false), (true, true)]
        );
    }

    #[test]
    fn what_a_store_keeps_beside_the_laws_record_is_in_its_body_and_in_no_canonical_device() {
        let registry = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(registry).unwrap()).unwrap();
        let law = Json::parse(br#"{"forkGuard":"fg_first"}"#).unwrap();
        let keyed = DeviceMeta::new(&law).unwrap().with_keyed_for(6);

        let [stored] = keyed.stored().try_into().unwrap();
        let read = DeviceMeta::read(stored.body(), &[], &registry);

        assert_eq!(
            stored.body().bytes(),
            br#"{"forkGuard":"fg_first","keyedFor":6}"#
        );
        assert_eq!(keyed.canonical().as_str(), r#"{"forkGuard":"fg_first"}"#);
        assert_eq!(read, Ok(keyed));

        // The law's record of a store that only says what its keys were made for says nothing, and the law's form names no such member.
        let said_by_a_device = Json::parse(br#"{"keyedFor":6}"#).unwrap();
        assert!(DeviceMeta::default().with_keyed_for(6).is_empty());
        assert_eq!(
            DeviceMeta::new(&said_by_a_device),
            Err(BodyError::new(
                Table::DeviceMeta,
                BodyFault::UnknownMember { place: "meta" }
            ))
        );
    }
}
