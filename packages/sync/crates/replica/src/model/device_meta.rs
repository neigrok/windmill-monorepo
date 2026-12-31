use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::BodyError;
use crate::model::open_sign_out::OpenSignOut;
use crate::model::session::{KnownSession, Session, SessionId, SessionState};
use crate::store::body::{Body, Members};
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Key, Table};
use crate::store::slice::{Found, SliceReader};

// The build the server refused, which holds every engine of exactly that build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeStop {
    app_version: Box<str>,
    schema: u64,
}

// The name a host gives the cleanup a sign-out of its leaves to do, by which it says that one is done and no later one's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanupToken(Box<str>);

impl CleanupToken {
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// What a finished sign-out leaves its host to clear from the device once the account has left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanupOwed {
    account: AccountId,
    token: CleanupToken,
}

impl CleanupOwed {
    pub fn new(account: AccountId, token: CleanupToken) -> Self {
        Self { account, token }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn token(&self) -> &CleanupToken {
        &self.token
    }

    pub fn to_json(&self) -> Json {
        let owed = ObjectBuilder::new().str("account", self.account.as_str());
        owed.str("token", self.token.as_str()).object()
    }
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

// What a store's search keys and counts were made for: the registry version they come from, and the form the engine gives its keys, which is a number of the engine's own and rises whenever it finds a record by another key than before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeyedFor {
    registry_version: u64,
    key_form: u64,
}

impl KeyedFor {
    // The form of a store that names none: one key for all that an entry touches, whether it draws the record or only refers to it.
    const FIRST_FORM: u64 = 1;
    const FORM: u64 = 2;

    fn new(registry_version: u64) -> Self {
        Self {
            registry_version,
            key_form: Self::FORM,
        }
    }
}

// The one record of a local database: what holds for the device whichever replica is active.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceMeta {
    fork_guard: Option<ForkGuard>,
    pending_sign_in: Option<AccountId>,
    sign_out: Option<OpenSignOut>,
    upgrade_stop: Option<UpgradeStop>,
    cleanup_owed: Option<CleanupOwed>,
    session: Option<Session>,
    former_replicas: Option<Vec<ReplicaId>>,
    store_cleared: Option<AccountId>,
    // The store keeps it beside the law's record and no canonical device names it. None in a store that never said.
    keyed_for: Option<KeyedFor>,
}

impl DeviceMeta {
    const TABLE: Table = Table::DeviceMeta;
    // Every id a session can still name is one of these or of the store's replicas.
    const FORMER_REPLICAS_KEPT: usize = 32;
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
    const BODY: [&str; 10] = [
        "forkGuard",
        "pendingSignIn",
        "signOut",
        "upgradeStop",
        "cleanupOwed",
        "session",
        "formerReplicas",
        "storeCleared",
        "keyedFor",
        "keyForm",
    ];

    pub fn key() -> Key {
        Key::new(Self::TABLE, &[])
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
    fn read_members(
        members: &Members<'_>,
        keyed_for: Option<KeyedFor>,
    ) -> Result<Self, BodyError> {
        let part = |member: &'static str, names: &[&str]| match members.get(member) {
            Some(value) => Members::new(Self::TABLE, member, value, names).map(Some),
            None => Ok(None),
        };
        let account = |part: &Members<'_>| {
            let account = AccountId::new(part.text("account")?);
            account.map_err(|_| part.not_a("account", "an account id"))
        };

        let sign_out = part("signOut", &["holder", "phase", "deadline"])?;
        let session = part("session", &["id", "account", "pushedReplica", "state"])?;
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
                token: CleanupToken::new(owed.text("token")?),
            }),
            None => None,
        };
        let former_replicas = match members.optional_items("formerReplicas")? {
            Some(ids) => {
                let ids = ids.iter().map(|id| id.as_str().map(ReplicaId::new)?.ok());
                let ids = ids.collect::<Option<Vec<ReplicaId>>>();
                Some(ids.ok_or_else(|| members.not_a("formerReplicas", "a replica id"))?)
            }
            None => None,
        };

        Ok(Self {
            fork_guard: members.optional_text("forkGuard")?.map(ForkGuard::new),
            pending_sign_in: part("pendingSignIn", &["account"])?
                .as_ref()
                .map(account)
                .transpose()?,
            sign_out: sign_out.as_ref().map(OpenSignOut::read).transpose()?,
            upgrade_stop,
            cleanup_owed,
            session: session.as_ref().map(Session::read).transpose()?,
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
    pub fn sign_out(&self) -> Option<&OpenSignOut> {
        self.sign_out.as_ref()
    }

    // What a finished sign-out left its host to clear, until the host says that it did.
    pub fn cleanup_owed(&self) -> Option<&CleanupOwed> {
        self.cleanup_owed.as_ref()
    }

    // The last session the store heard its browser holds, wherever it is on its way out.
    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    // The session named, while the browser holds it; none once the store has heard of another or the person ended it here.
    pub fn held_session(&self, id: &SessionId) -> Option<&Session> {
        let session = self.session.as_ref().filter(|session| session.id() == id);
        session.filter(|session| match session.state() {
            SessionState::Held => true,
            SessionState::Owed | SessionState::Ended => false,
        })
    }

    // Whether the store has heard of no other session since a host knew it to know this one.
    pub fn knows(&self, known: &KnownSession) -> bool {
        *known == KnownSession::new(self.session.as_ref().map(|session| session.id().clone()))
    }

    // Whether the browser cleared the store, and the store never said so: it is bound to its session's account, and that session last pushed for a replica the store neither holds nor remembers letting go.
    pub fn finds_itself_cleared(&self, bound: &AccountId, held: &[&ReplicaId]) -> bool {
        let session = self.session.as_ref().filter(|session| session.account() == bound);
        let pushed = session.and_then(Session::pushed_replica);
        let former = self.former_replicas.iter().flatten();
        let mut named = held.iter().copied().chain(former);

        self.store_cleared.is_none()
            && pushed.is_some_and(|pushed| named.all(|replica| replica != pushed))
    }

    // Whether its keys and counts are those this build makes under a registry of this version.
    pub fn is_keyed_for(&self, registry_version: u64) -> bool {
        self.keyed_for == Some(KeyedFor::new(registry_version))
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

    // The record while a sign-out is open, as far as it has come, or once none is.
    pub fn with_sign_out(self, sign_out: Option<OpenSignOut>) -> Self {
        Self { sign_out, ..self }
    }

    // The record while its host is yet to clear what a sign-out left, or once it did.
    pub fn with_cleanup_owed(self, cleanup_owed: Option<CleanupOwed>) -> Self {
        Self {
            cleanup_owed,
            ..self
        }
    }

    pub fn with_session(self, session: Session) -> Self {
        Self {
            session: Some(session),
            ..self
        }
    }

    // The record once an account has left the store: its session, where the browser holds one of that account, is owed its end.
    pub fn owing_session_end(self, account: &AccountId) -> Self {
        let session = self.session.map(|session| match session.account() == account {
            true => session.owed(),
            false => session,
        });
        Self { session, ..self }
    }

    // The record of a store that told of the clear the browser made of it, under the account it is bound to.
    pub fn with_store_cleared(self, account: AccountId) -> Self {
        Self {
            store_cleared: Some(account),
            ..self
        }
    }

    // The record once replicas of these ids hold them no longer. A store that keeps a session remembers the latest of them, by which it knows a session that pushed for one from a store the browser cleared; any other store has no use for them.
    pub fn letting_go(self, replicas: &[ReplicaId]) -> Self {
        if self.session.is_none() || replicas.is_empty() {
            return self;
        }

        let former = self.former_replicas.unwrap_or_default().into_iter();
        let former: Vec<ReplicaId> = former.chain(replicas.iter().copied()).collect();
        let forgotten = former.len().saturating_sub(Self::FORMER_REPLICAS_KEPT);
        Self {
            former_replicas: Some(former[forgotten..].to_vec()),
            ..self
        }
    }

    // Whether the server refused the build that asks: the same version of the app under the same registry.
    pub fn stops(&self, app_version: &str, schema: u64) -> bool {
        self.upgrade_stop
            .as_ref()
            .is_some_and(|stop| stop.schema == schema && *stop.app_version == *app_version)
    }

    // The record once the server refused a build, which asks it nothing from here on.
    pub fn with_upgrade_stop(self, app_version: &str, schema: u64) -> Self {
        Self {
            upgrade_stop: Some(UpgradeStop {
                app_version: app_version.into(),
                schema,
            }),
            ..self
        }
    }

    // The record of a store whose keys and counts this build made under a registry of this version.
    pub fn with_keyed_for(self, registry_version: u64) -> Self {
        Self {
            keyed_for: Some(KeyedFor::new(registry_version)),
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
            meta = meta.json("signOut", sign_out.to_json());
        }
        if let Some(stop) = &self.upgrade_stop {
            let stop = ObjectBuilder::new()
                .str("appVersion", &stop.app_version)
                .count("schema", stop.schema);
            meta = meta.json("upgradeStop", stop.object());
        }
        if let Some(owed) = &self.cleanup_owed {
            meta = meta.json("cleanupOwed", owed.to_json());
        }
        if let Some(session) = &self.session {
            meta = meta.json("session", session.to_json());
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
        let key_form = members.optional_count("keyForm")?.unwrap_or(KeyedFor::FIRST_FORM);
        let keyed_for = members.optional_count("keyedFor")?.map(|registry_version| KeyedFor {
            registry_version,
            key_form,
        });

        Self::read_members(&members, keyed_for)
    }
}

impl Stored for DeviceMeta {
    fn stored(&self) -> Vec<StoredRecord> {
        let record = match self.keyed_for {
            Some(keyed_for) => self
                .law()
                .count("keyedFor", keyed_for.registry_version)
                .count("keyForm", keyed_for.key_form),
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
            br#"{"forkGuard":"fg_first","keyForm":2,"keyedFor":6}"#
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
