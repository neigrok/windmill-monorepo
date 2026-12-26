use sync_core::clock::Hlc;
use sync_core::declarations::registry::Registry;
use sync_core::errors::StampError;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;
use sync_core::stamp::{Actor, Stamp};

use crate::clock::{ClockReading, OffsetSample, ServerOffset};
use crate::errors::{BodyError, BodyFault, FrameFault};
use crate::store::body::{Body, Members};
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Handle, Key, KeyPart, Table};
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::SliceReader;

// A replica's place in the lineage of its device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplicaState {
    Anon,
    Bound,
    Dormant,
}

// Where a replica is after an event: still in the store in a state, or deleted from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplicaLife {
    Kept(ReplicaState),
    Deleted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplicaEvent {
    FirstLaunch,
    SignIn,
    SignOutKeep,
    SignOutDiscard,
    Discard,
    Reidentify,
}

impl ReplicaEvent {
    pub const ALL: [Self; 6] = [
        Self::FirstLaunch,
        Self::SignIn,
        Self::SignOutKeep,
        Self::SignOutDiscard,
        Self::Discard,
        Self::Reidentify,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::FirstLaunch => "first-launch",
            Self::SignIn => "sign-in",
            Self::SignOutKeep => "sign-out-keep",
            Self::SignOutDiscard => "sign-out-discard",
            Self::Discard => "discard",
            Self::Reidentify => "reidentify",
        }
    }
}

impl ReplicaState {
    pub const ALL: [Self; 3] = [Self::Anon, Self::Bound, Self::Dormant];

    pub fn name(self) -> &'static str {
        match self {
            Self::Anon => "anon",
            Self::Bound => "bound",
            Self::Dormant => "dormant",
        }
    }

    // Whether the law writes the state with an account: `bound(A)` is signed in as A and `dormant(A)` is A signed out, and `anon` has no account (engine.md D-3).
    pub fn has_account(self) -> bool {
        match self {
            Self::Bound | Self::Dormant => true,
            Self::Anon => false,
        }
    }

    // The replica machine: where an event may take a replica, the default first, from none for one not yet created.
    pub fn targets(from: Option<Self>, event: ReplicaEvent) -> &'static [ReplicaLife] {
        use ReplicaLife::{Deleted, Kept};
        use ReplicaState::{Anon, Bound, Dormant};

        match event {
            ReplicaEvent::FirstLaunch => match from {
                None => &[Kept(Anon)],
                Some(Anon | Bound | Dormant) => &[],
            },
            ReplicaEvent::SignIn => match from {
                None => &[Kept(Bound)],
                Some(Dormant) => &[Kept(Bound), Kept(Dormant)],
                Some(Anon) => &[Kept(Bound), Deleted, Kept(Anon)],
                Some(Bound) => &[],
            },
            ReplicaEvent::SignOutKeep => match from {
                Some(Bound) => &[Kept(Dormant)],
                None | Some(Anon | Dormant) => &[],
            },
            ReplicaEvent::SignOutDiscard => match from {
                Some(Bound) => &[Deleted],
                None | Some(Anon | Dormant) => &[],
            },
            ReplicaEvent::Discard => match from {
                Some(Dormant) => &[Deleted],
                None | Some(Anon | Bound) => &[],
            },
            ReplicaEvent::Reidentify => match from {
                Some(Anon) => &[Kept(Anon)],
                Some(Bound) => &[Kept(Bound)],
                Some(Dormant) => &[Kept(Dormant)],
                None => &[],
            },
        }
    }
}

// The law's binding of a replica: its handle, and the account it is bound to, none while nobody is signed in. Two that are equal are one replica under one account, so a write planned under one lands only while it is the active replica's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    handle: Handle,
    account: Option<AccountId>,
}

impl Binding {
    pub fn new(handle: Handle, account: Option<AccountId>) -> Self {
        Self { handle, account }
    }

    // The form it crosses in, which a host hands back as it was answered: the handle, and the account where it has one.
    pub fn to_json(&self) -> Json {
        let binding = ObjectBuilder::new().str("handle", self.handle.as_str());
        match &self.account {
            Some(account) => binding.str("account", account.as_str()).object(),
            None => binding.object(),
        }
    }

    // The binding a write was planned under, as the call for the write hands it back: what `binding` answered, null where it answered none. A call that says none at all has not said what it was planned under.
    pub fn planned(binding: Option<&Json>) -> Result<Option<Self>, FrameFault> {
        let no_binding = FrameFault::shape("args.binding", "a binding as it was answered");
        match binding {
            Some(Json::Null) => Ok(None),
            Some(binding) => Self::decode(binding).map(Some).ok_or(no_binding),
            None => Err(no_binding),
        }
    }

    // The handle of the replica it names, under which every key of that replica stands: so a write names its keys before it has read a row.
    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    // The binding its form holds. A form with a member more, or with an account that is no account, is no binding, and never one without an account.
    pub fn decode(binding: &Json) -> Option<Self> {
        let members =
            binding.as_object().filter(|members| members.holds_only(&["account", "handle"]))?;

        let handle = ReplicaId::new(members.get("handle")?.as_str()?).ok()?;
        let account = match members.get("account") {
            Some(account) => Some(AccountId::new(account.as_str()?).ok()?),
            None => None,
        };

        Some(Self::new(Handle::new(&handle), account))
    }
}

// A replica's own record: its id and state, its numbering and clocks, the server's epoch and what holds its sender.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplicaMeta {
    handle: Handle,
    replica: ReplicaId,
    state: ReplicaState,
    account: Option<AccountId>,
    next_n: u64,
    hlc_ms: u64,
    hlc_counter: u64,
    hlc_high: Stamp,
    admitted_high: Stamp,
    server_offset: ServerOffset,
    server_epoch: Option<Box<str>>,
    ack_through: u64,
    auth_paused: bool,
    push_retry_at: Option<u64>,
}

impl ReplicaMeta {
    const MEMBERS: [&str; 14] = [
        "replica",
        "state",
        "account",
        "nextN",
        "hlc",
        "hlcHigh",
        "admittedHigh",
        "serverOffsetMs",
        "offsetSamples",
        "clockReading",
        "serverEpoch",
        "ackThrough",
        "authPaused",
        "pushRetryAt",
    ];

    pub fn key(handle: &Handle) -> Key {
        Key::new(Table::ReplicaMeta, vec![KeyPart::text(handle.as_str())])
    }

    // A replica's record under its handle, from the law's form of it, which is its body.
    pub fn new(handle: Handle, meta: &Json) -> Result<Self, BodyError> {
        let members = Members::new(Table::ReplicaMeta, "meta", meta, &Self::MEMBERS)?;

        let replica = ReplicaId::new(members.text("replica")?)
            .map_err(|_| members.not_a("replica", "a replica id"))?;
        let state = members.text("state")?;
        let state = ReplicaState::ALL.into_iter().find(|known| known.name() == state);
        let state = state.ok_or_else(|| members.not_a("state", "anon, bound or dormant"))?;
        let account = match members.optional_text("account")? {
            Some(account) => {
                let account = AccountId::new(account);
                Some(account.map_err(|_| members.not_a("account", "an account id"))?)
            }
            None => None,
        };
        // A body that says a state without its account, or nobody's replica with one, says no state of a replica, and is not read as the nearest one.
        if state.has_account() && account.is_none() {
            return Err(members.fault(BodyFault::Missing { member: "account" }));
        }
        if !state.has_account() && account.is_some() {
            return Err(members.not_a("account", "absent, as an anon replica's is"));
        }

        let hlc = Members::new(
            Table::ReplicaMeta,
            "hlc",
            members.required("hlc")?,
            &["ms", "counter"],
        )?;
        let stamp = |member: &'static str| {
            let stamp = Stamp::decode(members.required(member)?);
            stamp.map_err(|_| members.not_a(member, "a stamp"))
        };

        let offset = members.required("serverOffsetMs")?.as_number();
        let offset = offset.and_then(Number::safe_integer);
        let offset = offset.ok_or_else(|| members.not_a("serverOffsetMs", "a whole number"))?;
        let samples = members.items("offsetSamples")?.iter().map(OffsetSample::parse);
        let samples: Option<Vec<OffsetSample>> = samples.collect();
        let samples = samples.ok_or_else(|| members.not_a("offsetSamples", "offset samples"))?;
        let clock_reading = match members.get("clockReading") {
            Some(reading) => {
                let reading = ClockReading::parse(reading);
                Some(reading.ok_or_else(|| members.not_a("clockReading", "a clock reading"))?)
            }
            None => None,
        };

        let server_epoch = match members.required("serverEpoch")? {
            Json::Null => None,
            Json::String(epoch) => Some(epoch.clone()),
            Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_) => {
                return Err(members.not_a("serverEpoch", "an epoch or null"));
            }
        };

        Ok(Self {
            handle,
            replica,
            state,
            account,
            next_n: members.count("nextN")?,
            hlc_ms: hlc.count("ms")?,
            hlc_counter: hlc.count("counter")?,
            hlc_high: stamp("hlcHigh")?,
            admitted_high: stamp("admittedHigh")?,
            server_offset: ServerOffset::new(samples, offset, clock_reading),
            server_epoch,
            ack_through: members.count("ackThrough")?,
            auth_paused: members.bool("authPaused")?,
            push_retry_at: members.optional_count("pushRetryAt")?,
        })
    }

    // The active replica among a store's, as the law names it: the bound one while an account is signed in, and otherwise the anon one.
    pub fn active<'m>(metas: &[&'m Self]) -> Option<&'m Self> {
        let in_state = |state: ReplicaState| metas.iter().copied().find(|meta| meta.state == state);
        in_state(ReplicaState::Bound).or_else(|| in_state(ReplicaState::Anon))
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn replica(&self) -> &ReplicaId {
        &self.replica
    }

    pub fn state(&self) -> ReplicaState {
        self.state
    }

    pub fn binding(&self) -> Binding {
        Binding::new(self.handle.clone(), self.account.clone())
    }

    pub fn account(&self) -> Option<&AccountId> {
        self.account.as_ref()
    }

    pub fn server_offset(&self) -> &ServerOffset {
        &self.server_offset
    }

    // The replica's clock under the actor that stamps a write: its own, moved past the highest stamp the replica has seen.
    pub fn clock(&self, actor: Actor) -> Result<Hlc, StampError> {
        let counter = u32::try_from(self.hlc_counter).map_err(|_| StampError::CounterBeyond {
            counter: self.hlc_counter.to_string().into(),
        })?;

        let mut clock = Hlc::new(self.hlc_ms, counter, actor)?;
        clock.observe(&self.hlc_high);
        Ok(clock)
    }

    // The record once a write under the stamp is accepted: its clock stands at the stamp, the highest the replica has seen.
    pub fn with_clock_at(self, stamp: &Stamp) -> Self {
        Self {
            hlc_ms: stamp.ms(),
            hlc_counter: u64::from(stamp.counter()),
            hlc_high: *stamp,
            ..self
        }
    }

    pub fn canonical(&self) -> Canonical {
        let hlc = ObjectBuilder::new().count("ms", self.hlc_ms).count("counter", self.hlc_counter);
        let samples = self.server_offset.samples().iter().map(OffsetSample::to_json).collect();
        let offset = Number::integer(self.server_offset.server_offset_ms());
        let epoch = self.server_epoch.clone().map_or(Json::Null, Json::String);

        let mut meta = ObjectBuilder::new()
            .str("replica", self.replica.as_str())
            .str("state", self.state.name())
            .count("nextN", self.next_n)
            .json("hlc", hlc.object())
            .json("hlcHigh", self.hlc_high.to_json())
            .json("admittedHigh", self.admitted_high.to_json())
            .json("serverOffsetMs", Json::Number(offset))
            .json("offsetSamples", Json::Array(samples))
            .json("serverEpoch", epoch)
            .count("ackThrough", self.ack_through)
            .bool("authPaused", self.auth_paused);
        if let Some(account) = &self.account {
            meta = meta.str("account", account.as_str());
        }
        if let Some(reading) = self.server_offset.clock_reading() {
            meta = meta.json("clockReading", reading.to_json());
        }
        if let Some(retry_at) = self.push_retry_at {
            meta = meta.count("pushRetryAt", retry_at);
        }

        Canonical::new(&meta.object())
    }
}

impl Entity for ReplicaMeta {
    fn keys(&self) -> Vec<Key> {
        vec![Self::key(&self.handle)]
    }

    fn decode(bodies: &Bodies<'_>, _: &Registry) -> Result<Self, BodyError> {
        let body = bodies.whole();
        Self::new(body.key().handle()?, &body.json()?)
    }
}

impl Stored for ReplicaMeta {
    fn stored(&self) -> Vec<StoredRecord> {
        let body = Body::new(Self::key(&self.handle), self.canonical());
        vec![StoredRecord::new(body, Vec::new())]
    }
}

// A store's replicas as a slice holds them: the record of each, and the active one among them. Every decision and reading of the active replica begins with it.
#[derive(Debug)]
pub struct Replicas {
    metas: Vec<ReplicaMeta>,
}

impl Replicas {
    pub fn new(metas: Vec<ReplicaMeta>) -> Self {
        Self { metas }
    }

    // Every replica's record as a slice holds them; none where it lacks them.
    pub fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
    ) -> Result<Option<Self>, BodyError> {
        let every_replica = Selection::new(KeySet::table(Table::ReplicaMeta));
        let Some(metas) = reader.select(&every_replica) else {
            return Ok(None);
        };

        let metas = metas.iter().map(|meta| ReplicaMeta::read(meta, &[], registry));
        let metas = metas.collect::<Result<Vec<ReplicaMeta>, BodyError>>()?;
        Ok(Some(Self::new(metas)))
    }

    // The one that writes, by the law's one rule of it; none in a store whose replicas all lie dormant, or that holds none.
    pub fn active(&self) -> Option<&ReplicaMeta> {
        let metas: Vec<&ReplicaMeta> = self.metas.iter().collect();
        ReplicaMeta::active(&metas)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_binding_crosses_as_its_handle_with_its_account_and_any_other_form_is_no_binding() {
        let decoded = |binding: &str| Binding::decode(&Json::parse(binding.as_bytes()).unwrap());
        let form = |binding: &Binding| Canonical::new(&binding.to_json()).as_str().to_owned();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());

        let nobodys = Binding::new(handle.clone(), None);
        let johns = Binding::new(handle, Some(AccountId::new("John Doe").unwrap()));

        assert_eq!(
            form(&nobodys),
            r#"{"handle":"rp_00000000000000000000000000000001"}"#
        );
        assert_eq!(
            form(&johns),
            r#"{"account":"John Doe","handle":"rp_00000000000000000000000000000001"}"#
        );
        assert_eq!(decoded(&form(&nobodys)), Some(nobodys));
        assert_eq!(decoded(&form(&johns)), Some(johns));

        // Without its handle, under a handle that names no replica, with an account that is no account, with a member more, and what is no object: none is read as some binding near it.
        let no_bindings = [
            r#"{"account":"John Doe"}"#,
            r#"{"handle":"John Doe's replica"}"#,
            r#"{"account":7,"handle":"rp_00000000000000000000000000000001"}"#,
            r#"{"handle":"rp_00000000000000000000000000000001","state":"bound"}"#,
            "null",
        ];
        for no_binding in no_bindings {
            assert_eq!(decoded(no_binding), None);
        }
    }

    #[test]
    fn a_meta_is_read_in_a_state_with_the_account_the_law_writes_that_state_with() {
        let replica = "rp_00000000000000000000000000000001";
        let handle = Handle::new(&ReplicaId::new(replica).unwrap());
        let read = |state_and_account: &str| {
            let meta = format!(
                r#"{{"replica":"{replica}",{state_and_account},"nextN":1,"hlc":{{"ms":0,"counter":0}},
                    "hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,"offsetSamples":[],
                    "serverEpoch":"ep-1","ackThrough":0,"authPaused":false}}"#
            );
            let meta = ReplicaMeta::new(handle.clone(), &Json::parse(meta.as_bytes()).unwrap());
            meta.map(|meta| (meta.state(), meta.binding()))
        };
        let nobodys = Binding::new(handle.clone(), None);
        let johns = Binding::new(handle.clone(), Some(AccountId::new("John Doe").unwrap()));

        assert_eq!(read(r#""state":"anon""#), Ok((ReplicaState::Anon, nobodys)));
        assert_eq!(
            read(r#""state":"bound","account":"John Doe""#),
            Ok((ReplicaState::Bound, johns.clone()))
        );
        assert_eq!(
            read(r#""state":"dormant","account":"John Doe""#),
            Ok((ReplicaState::Dormant, johns))
        );

        // A replica somebody is or was signed in to, without its account; and nobody's replica with one.
        let no_account =
            BodyError::new(Table::ReplicaMeta, BodyFault::Missing { member: "account" });
        assert_eq!(read(r#""state":"bound""#), Err(no_account.clone()));
        assert_eq!(read(r#""state":"dormant""#), Err(no_account));
        let an_account = BodyFault::NotA {
            member: "account",
            expected: "absent, as an anon replica's is",
        };
        assert_eq!(
            read(r#""state":"anon","account":"John Doe""#),
            Err(BodyError::new(Table::ReplicaMeta, an_account))
        );
    }
}
