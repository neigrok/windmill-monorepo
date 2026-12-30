use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::sync::{Arc, Mutex, PoisonError};

use sync_core::clock::{EpochMs, ServerClock};
use sync_core::declarations::registry::Registry;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, RecordId, RecordKey, ReplicaId, ScopeKey, ScopeRef, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::seq::{IntentNumber, Seq};
use sync_core::stamp::Stamp;
use sync_memory::store::MemoryStore;
use sync_memory::tables::{AccountTable, Tables};
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::admission::bounds::Bounds;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::engine::ServedStore;
use sync_server::errors::{
    AdmitError, BindingError, FaultCause, FaultCount, RuleError, StoreFault,
};
use sync_server::ports::inverse::{InverseCall, Inverses, Undo};
use sync_server::ports::product::{
    Binding, BindingPart, Change, CommandCall, CommandDelta, CommandOutcome, Commands, Committed,
    Declared, Discovery, Effects, Elsewhere, HiddenOwners, IntentView, Locked, NothingElsewhere,
    Origin, OwnScope, Projection, ResolvedPart, RevisionsKept, Rules, ServerDelta, WriteEntry,
    WriteStamp,
};
use sync_server::ports::publisher::Frame;
use sync_server::ports::store::Epoch;
use sync_server::refusal::{Refusal, RefusalCode};
use sync_server::runtimes::InlineRuntime;

use crate::reads::four_trees;
use crate::watched::{Watch, WatchedStore};
use crate::{ProbeEngine, Unanswered, finished};

// A product that holds some ids outside every scope.
struct HeldElsewhere {
    held: Vec<RecordKey>,
}

impl HeldElsewhere {
    fn new(held: Vec<RecordKey>) -> Self {
        Self { held }
    }
}

impl ResolvedPart for HeldElsewhere {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T: Send> Elsewhere<T> for HeldElsewhere {
    async fn held<L: Locked<T>>(
        &self,
        keys: &[RecordKey],
        _locked: &mut L,
    ) -> Result<Vec<RecordKey>, StoreFault> {
        Ok(keys.iter().filter(|key| self.held.contains(key)).cloned().collect())
    }

    async fn find_hidden_owners(
        &self,
        _account: &AccountId,
        _owners: &BTreeSet<AccountId>,
        _storage: &mut T,
    ) -> Result<HiddenOwners, StoreFault> {
        Ok(HiddenOwners::default())
    }
}

// A read model that keeps the scopes each committed admission created.
struct CreatedScopes {
    created: Arc<Mutex<Vec<ScopeKey>>>,
}

impl CreatedScopes {
    fn new(created: Arc<Mutex<Vec<ScopeKey>>>) -> Self {
        Self { created }
    }
}

impl ResolvedPart for CreatedScopes {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T: Send> Projection<T> for CreatedScopes {
    type Writes = ();

    fn project(&self, committed: &Committed) {
        let mut created = self.created.lock().unwrap_or_else(PoisonError::into_inner);
        created.extend(committed.created().iter().cloned());
    }

    async fn write(&self, _writes: (), _storage: &mut T) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn scopes_purged(
        &self,
        _scopes: &[ScopeKey],
        _storage: &mut T,
    ) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn account_erased(
        &self,
        _account: &AccountId,
        _storage: &mut T,
    ) -> Result<(), StoreFault> {
        Ok(())
    }
}

// Rules that declare some scopes, ask to read others, and title the meta of one scope.
struct ScriptedRules {
    registry: Arc<Registry>,
    declared: BTreeSet<ScopeKey>,
    read: Vec<ScopeKey>,
    titled: Option<ScopeKey>,
}

impl ScriptedRules {
    fn new(
        registry: &Arc<Registry>,
        declared: &[ScopeKey],
        read: &[ScopeKey],
        titled: Option<ScopeKey>,
    ) -> Self {
        Self {
            registry: Arc::clone(registry),
            declared: declared.iter().cloned().collect(),
            read: read.to_vec(),
            titled,
        }
    }
}

impl ResolvedPart for ScriptedRules {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.registry.fingerprint())
    }
}

impl<T: Send> Rules<T> for ScriptedRules {
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        for scope in &self.read {
            discovery.declared(scope)?;
        }
        Ok(Declared::new(self.declared.clone()))
    }

    async fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        _joined: &[Change],
        _locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        let mut effects = Effects::new();
        let Some(scope) = &self.titled else {
            return Ok(effects);
        };

        let Some(meta) = self.registry.type_decl("meta") else {
            unreachable!("the probe declares a meta");
        };
        let Some(title) = meta.field("title") else {
            unreachable!("the probe's meta has a title");
        };
        let Ok(id) = RecordId::new(&Json::String("meta".into())) else {
            unreachable!("a meta's id is the singleton id");
        };
        let delta = ServerDelta::new(Arc::clone(meta), id);
        let plan = Json::String("Plan".into());
        let Ok(delta) = delta.with_register(title, plan, WriteStamp::Minted) else {
            unreachable!("a meta title is a register of the meta");
        };
        effects.push(scope.clone(), delta);
        Ok(effects)
    }
}

// Rules whose check titles each card an intent changes, under the card's joined born and the given stamp.
struct CardTitling {
    registry: Arc<Registry>,
    stamp: WriteStamp,
}

impl CardTitling {
    fn new(registry: &Arc<Registry>, stamp: WriteStamp) -> Self {
        Self {
            registry: Arc::clone(registry),
            stamp,
        }
    }
}

impl ResolvedPart for CardTitling {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.registry.fingerprint())
    }
}

impl<T: Send> Rules<T> for CardTitling {
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        joined: &[Change],
        _locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        let Some(card) = self.registry.type_decl("card") else {
            unreachable!("the probe declares a card");
        };
        let Some(title) = card.field("title") else {
            unreachable!("the probe's card has a title");
        };

        let mut effects = Effects::new();
        for change in joined.iter().filter(|change| change.after().type_decl().id() == card.id()) {
            let after = change.after();
            let Some(born) = after.record().lattices().born() else {
                unreachable!("a card is born");
            };
            let delta = ServerDelta::new(Arc::clone(card), after.id().clone())
                .with_born(WriteStamp::Carried(born.stamp()));
            let plan = Json::String("Plan".into());
            let Ok(delta) = delta.with_register(title, plan, self.stamp) else {
                unreachable!("a card title is a register of the card");
            };
            effects.push(change.scope().clone(), delta);
        }
        Ok(effects)
    }
}

#[test]
fn the_product_sees_the_scopes_an_admission_created_and_its_ids_held_elsewhere_stay_foreign() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let card = registry.type_decl("card").unwrap().id();
    let held_elsewhere = RecordKey::new(
        card,
        RecordId::new(&Json::String("card0002".into())).unwrap(),
    );
    let created_scopes = Arc::new(Mutex::new(Vec::new()));
    let binding = Binding::new(
        Arc::clone(&registry),
        ProbeRules::new(&registry).unwrap(),
        ProbeCommands::new(&registry).unwrap(),
        ProbeInverses::new(&registry).unwrap(),
        HeldElsewhere::new(vec![held_elsewhere]),
        CreatedScopes::new(Arc::clone(&created_scopes)),
        RevisionsKept::Latest(1),
    )
    .unwrap();
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        binding,
        InlineRuntime::new(),
    )
    .unwrap();

    let john = AccountId::new("John Doe").unwrap();
    let origin = Origin::Server { request: None };
    let create = |id: &str| {
        let intent = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "{id}", "born": null,
                "life": ["alive", null], "f": {{"title": ["Big task", null]}}}}]}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };
    let created = finished(engine.admit(&john, &origin, &create("card0001")));
    let foreign = finished(engine.admit(&john, &origin, &create("card0002")));

    let product = ScopeKey::new(&ScopeRef::new("self/probe").unwrap(), Some(&john)).unwrap();
    let ok = IntentResult::Ok {
        seq: Seq::new(1).unwrap(),
        write: None,
        detail: None,
    };
    let taken = IntentResult::Refused(Refusal::new(RefusalCode::IdTaken));
    assert_eq!(
        [created, foreign],
        [Ok(Admitted::Answered(ok)), Ok(Admitted::Answered(taken))]
    );
    assert_eq!(*created_scopes.lock().unwrap(), [product]);
}

#[test]
fn an_accounts_first_capture_names_its_scope_from_seq_zero_and_its_next_is_refused_at_a_stale_guard()
 {
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let replica = |n: u64| Origin::Replica {
        replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
        n: IntentNumber::new(n).unwrap(),
    };
    let create = Json::parse(
        br#"{"scope": "self/probe", "cmd": {"name": "probe.capture", "args": {}},
            "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
                   "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
    )
    .unwrap();
    let rename = Json::parse(
        br#"{"scope": "self/probe", "cmd": {"name": "probe.capture", "args": {}},
            "guard": [{"t": "card", "id": "card0001", "field": "title", "stamp": "4000:0:r_aaaaaaaaaaaa"}],
            "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
                   "f": {"title": ["Small task", "6000:0:r_aaaaaaaaaaaa"]}}]}"#,
    )
    .unwrap();

    let created = finished(engine.admit(&john, &replica(1), &create)).unwrap();
    let renamed = finished(engine.admit(&john, &replica(2), &rename)).unwrap();

    let receipt = Json::parse(
        br#"{"s": "ok", "seq": 1, "write": [], "detail": {"windmillKit": {"v": 1, "effects": [
            {"scope": "self/probe", "beforeSeq": 0, "seq": 1, "rows": [
                {"t": "card", "id": "card0001", "beforeRowSeq": null, "rowSeq": 1, "slots": [
                    {"slot": {"kind": "born"}, "version": {"kind": "stamp", "stamp": "5000:0:r_aaaaaaaaaaaa"}},
                    {"slot": {"kind": "life"}, "version": {"kind": "stamp", "stamp": "5000:0:r_aaaaaaaaaaaa"}},
                    {"slot": {"kind": "field", "name": "title"}, "version": {"kind": "stamp", "stamp": "5000:0:r_aaaaaaaaaaaa"}}]}]}]}}}"#,
    )
    .unwrap();
    let stale = Json::parse(
        br#"{"s": "refused", "code": "stale",
            "detail": {"t": "card", "id": "card0001", "field": "title", "current": "5000:0:r_aaaaaaaaaaaa"}}"#,
    )
    .unwrap();
    assert_eq!([created.to_json(), renamed.to_json()], [receipt, stale]);
}

#[test]
fn a_rule_writes_into_the_tree_its_intents_governing_create_makes_and_no_other_absent_one() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let created_tree = ScopeKey::new(&ScopeRef::new("tree/b_0000000a").unwrap(), None).unwrap();
    let binding = Binding::new(
        Arc::clone(&registry),
        ScriptedRules::new(
            &registry,
            std::slice::from_ref(&created_tree),
            &[],
            Some(created_tree.clone()),
        ),
        ProbeCommands::new(&registry).unwrap(),
        ProbeInverses::new(&registry).unwrap(),
        NothingElsewhere,
        ProbeProjection::new(&registry).unwrap(),
        RevisionsKept::Latest(1),
    )
    .unwrap();
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        binding,
        InlineRuntime::new(),
    )
    .unwrap();

    let john = AccountId::new("John Doe").unwrap();
    let origin = Origin::Server { request: None };
    let board = |id: &str| {
        let intent = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "board", "id": "{id}", "born": null, "life": ["alive", null]}}]}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };
    let other_board = finished(engine.admit(&john, &origin, &board("b_0000000b")));
    let its_board = finished(engine.admit(&john, &origin, &board("b_0000000a")));

    let product = ScopeKey::new(&ScopeRef::new("self/probe").unwrap(), Some(&john)).unwrap();
    let published: Vec<(ScopeKey, u64)> = engine
        .frames()
        .into_iter()
        .map(|frame| match frame {
            Frame::Change { head, .. } => (head.key().clone(), head.seq().get()),
            Frame::Birth { .. } | Frame::Death { .. } | Frame::Erased { .. } => {
                unreachable!("both scopes hold rows")
            }
        })
        .collect();
    let not_found = IntentResult::Refused(Refusal::new(RefusalCode::NotFound));
    let ok = IntentResult::Ok {
        seq: Seq::new(1).unwrap(),
        write: None,
        detail: None,
    };
    assert_eq!(
        [other_board, its_board],
        [
            Ok(Admitted::Answered(not_found)),
            Ok(Admitted::Answered(ok))
        ]
    );
    assert_eq!(published, [(product, 1), (created_tree, 1)]);
}

#[test]
fn a_governing_create_over_the_tree_its_id_already_governs_inserts_no_second_tree() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
            "scopes": {
                "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1,
                    "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"},
                "tree:b_00000009": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
                    "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:John Doe/probe#board#b_00000009"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let board = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "board", "id": "b_00000009", "born": null, "life": ["alive", null]}]}"#,
    )
    .unwrap();

    let created = finished(engine.admit(&john, &Origin::Server { request: None }, &board));

    let published: Vec<String> = engine
        .frames()
        .into_iter()
        .map(|frame| match frame {
            Frame::Birth { head } => format!("birth {}", head.key()),
            Frame::Change { head, rows, .. } => {
                format!(
                    "change {} at {}: {}",
                    head.key(),
                    head.seq().get(),
                    rows.unwrap_or_default()
                )
            }
            Frame::Death { head } => format!("death {}", head.key()),
            Frame::Erased { account } => format!("erasure of {}", account.as_str()),
        })
        .collect();
    let ok = IntentResult::Ok {
        seq: Seq::new(2).unwrap(),
        write: None,
        detail: None,
    };
    assert_eq!(created, Ok(Admitted::Answered(ok)));
    assert_eq!(
        published,
        [
            r#"change acct:John Doe/probe at 2: {"born":"1000000:0:srv","id":"b_00000009","life":["alive","1000000:0:srv"],"rc":1000000,"ru":1000000,"seq":2,"t":"board"}"#
        ]
    );
}

#[test]
fn a_check_writing_a_card_its_intent_killed_finds_it_dead_and_the_intent_is_refused() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let binding = Binding::new(
        Arc::clone(&registry),
        CardTitling::new(&registry, WriteStamp::Minted),
        ProbeCommands::new(&registry).unwrap(),
        ProbeInverses::new(&registry).unwrap(),
        NothingElsewhere,
        ProbeProjection::new(&registry).unwrap(),
        RevisionsKept::Latest(1),
    )
    .unwrap();
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
            "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1,
                "counters": {"card": 1}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"}},
            "rows": {"acct:John Doe/probe": [{"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa",
                "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]},
                "seq": 1, "rc": 1000, "ru": 1000}]}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        binding,
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let card = |change: &str| {
        let intent = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa", {change}}}]}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };
    let kill = card(r#""life": ["dead", "5000:0:r_aaaaaaaaaaaa"]"#);
    let edit = card(r#""f": {"body": ["Small task", "5000:0:r_aaaaaaaaaaaa"]}"#);

    let origin = Origin::Server { request: None };
    let killed = finished(engine.admit(&john, &origin, &kill));
    let edited = finished(engine.admit(&john, &origin, &edit));

    let dead = IntentResult::Refused(Refusal::new(RefusalCode::RecordDead));
    let ok = IntentResult::Ok {
        seq: Seq::new(2).unwrap(),
        write: None,
        detail: None,
    };
    assert_eq!(
        [killed, edited],
        [Ok(Admitted::Answered(dead)), Ok(Admitted::Answered(ok))]
    );
}

// Edits a card's body under a carried stamp, its write map minting the card's title where no delta mints.
struct CarriedEdit {
    registry: Arc<Registry>,
}

impl ResolvedPart for CarriedEdit {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.registry.fingerprint())
    }
}

impl<T: Send> Commands<T> for CarriedEdit {
    type Replay = Infallible;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        _own: &mut O,
    ) -> Result<Option<Infallible>, RuleError> {
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        replay: Infallible,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        match replay {}
    }

    async fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let card = self.registry.type_decl("card").unwrap();
        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let born = Stamp::parse("1000:0:r_aaaaaaaaaaaa").unwrap();
        let edited = Stamp::parse("5000:0:r_aaaaaaaaaaaa").unwrap();

        let body = Json::String("Small task".into());
        let edit =
            ServerDelta::new(Arc::clone(card), id.clone()).with_born(WriteStamp::Carried(born));
        let edit = edit
            .with_register(
                card.field("body").unwrap(),
                body,
                WriteStamp::Carried(edited),
            )
            .unwrap();

        let mut effects = Effects::new();
        effects.push(call.intent().scope().clone(), CommandDelta::new(edit));

        let written = WriteEntry::new(Arc::clone(card), id);
        let written = written.with_field(card.field("title").unwrap(), WriteStamp::Minted).unwrap();
        Ok(CommandOutcome::new(effects, vec![written], None))
    }
}

#[test]
fn a_command_write_map_that_mints_ticks_the_clock_once_on_the_first_pass() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let titled = Stamp::parse("6000:0:r_aaaaaaaaaaaa").unwrap();
    let binding = Binding::new(
        Arc::clone(&registry),
        CardTitling::new(&registry, WriteStamp::Carried(titled)),
        CarriedEdit {
            registry: Arc::clone(&registry),
        },
        ProbeInverses::new(&registry).unwrap(),
        NothingElsewhere,
        ProbeProjection::new(&registry).unwrap(),
        RevisionsKept::Latest(1),
    )
    .unwrap();
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
            "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1,
                "counters": {"card": 1}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"}},
            "rows": {"acct:John Doe/probe": [{"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa",
                "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]},
                "seq": 1, "rc": 1000, "ru": 1000}]}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        binding,
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let start = Json::parse(
        br#"{"scope": "self/probe", "cmd": {"name": "probe.start", "args": {"id": "run00001", "startedAt": 1000000, "join": false}}}"#,
    )
    .unwrap();

    let admitted = finished(engine.admit(&john, &Origin::Server { request: None }, &start));

    let admitted = admitted.unwrap().to_json();
    let write_map = Canonical::new(admitted.get("write").unwrap()).as_str().to_string();
    let dumped = Json::parse(engine.dumped().unwrap().as_bytes()).unwrap();
    let clock = Canonical::new(dumped.get("clock").unwrap()).as_str().to_string();
    assert_eq!(
        [write_map, clock],
        [
            r#"[{"f":{"title":"1000000:0:srv"},"id":"card0001","t":"card"}]"#,
            r#"{"counter":0,"ms":1000000}"#
        ]
    );
}

#[test]
fn a_product_reaching_past_what_its_intent_declared_is_a_fault_naming_the_scope() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let jane = AccountId::new("Jane Doe").unwrap();
    let janes_product = ScopeKey::new(&ScopeRef::new("self/probe").unwrap(), Some(&jane)).unwrap();
    let engine = |rules: ScriptedRules| {
        let binding = Binding::new(
            Arc::clone(&registry),
            rules,
            ProbeCommands::new(&registry).unwrap(),
            ProbeInverses::new(&registry).unwrap(),
            NothingElsewhere,
            ProbeProjection::new(&registry).unwrap(),
            RevisionsKept::Latest(1),
        )
        .unwrap();
        ProbeEngine::new(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
            "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &Arc::new(Watch::default()),
            binding,
            InlineRuntime::new(),
        )
        .unwrap()
    };
    let reading = engine(ScriptedRules::new(
        &registry,
        &[],
        std::slice::from_ref(&janes_product),
        None,
    ));
    let writing = engine(ScriptedRules::new(
        &registry,
        &[],
        &[],
        Some(janes_product.clone()),
    ));

    let john = AccountId::new("John Doe").unwrap();
    let origin = Origin::Replica {
        replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
        n: IntentNumber::new(1).unwrap(),
    };
    let big_task = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
    )
    .unwrap();
    let read = finished(reading.admit(&john, &origin, &big_task));
    let written = finished(writing.admit(&john, &origin, &big_task));

    let faulted = |cause: FaultCause| {
        Err(Unanswered::Replica(AdmitError::Faulted {
            fault: StoreFault::Fault(cause),
            count: FaultCount::Counted(1),
        }))
    };
    assert_eq!(
        [read, written],
        [
            faulted(FaultCause::UnconfinedRead {
                scope: Box::new(janes_product.clone()),
            }),
            faulted(FaultCause::UndeclaredEffect {
                scope: Box::new(janes_product),
            }),
        ]
    );
}

#[test]
fn a_binding_takes_parts_of_any_load_of_its_registry_and_refuses_one_of_another_naming_the_part_and_both()
 {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let second_load = Arc::clone(ProbeBinding::new().unwrap().registry());
    let probe = str::from_utf8(ProbeBinding::REGISTRY).unwrap();
    let done_domain = r#"{ "type": "boolean", "nullable": true } }"#;
    let defaulted_done = r#"{ "type": "boolean", "nullable": true }, "default": false }"#;
    let other_document = probe.replacen(done_domain, defaulted_done, 1);
    assert_ne!(
        other_document, probe,
        "the probe declares mark.done as this test defaults it"
    );
    let other_registry =
        Arc::new(Registry::load(&Json::parse(other_document.as_bytes()).unwrap()).unwrap());

    let bound =
        |rules: &Registry, commands: &Registry, inverses: &Registry, projection: &Registry| {
            let binding = Binding::new(
                Arc::clone(&registry),
                ProbeRules::new(rules).unwrap(),
                ProbeCommands::new(commands).unwrap(),
                ProbeInverses::new(inverses).unwrap(),
                NothingElsewhere,
                ProbeProjection::new(projection).unwrap(),
                RevisionsKept::Latest(1),
            );
            binding.err()
        };
    let refused = [
        bound(&second_load, &second_load, &second_load, &second_load),
        bound(&other_registry, &registry, &registry, &registry),
        bound(&registry, &other_registry, &registry, &registry),
        bound(&registry, &registry, &other_registry, &registry),
        bound(&registry, &registry, &registry, &other_registry),
    ];

    let foreign = |part: BindingPart| {
        Some(BindingError::ForeignPart {
            part,
            foreign_registry: other_registry.fingerprint(),
            registry: registry.fingerprint(),
        })
    };
    assert_eq!(
        refused,
        [
            None,
            foreign(BindingPart::Rules),
            foreign(BindingPart::Commands),
            foreign(BindingPart::Inverses),
            foreign(BindingPart::Projection),
        ]
    );
}

#[test]
fn an_engine_starts_over_a_store_reading_under_any_load_of_its_registry_and_not_under_another_registry()
 {
    let binding = ProbeBinding::new().unwrap();
    let probe = str::from_utf8(ProbeBinding::REGISTRY).unwrap();
    let done_domain = r#"{ "type": "boolean", "nullable": true } }"#;
    let defaulted_done = r#"{ "type": "boolean", "nullable": true }, "default": false }"#;
    let other_document = probe.replacen(done_domain, defaulted_done, 1);
    assert_ne!(
        other_document, probe,
        "the probe declares mark.done as this test defaults it"
    );
    let other_registry =
        Arc::new(Registry::load(&Json::parse(other_document.as_bytes()).unwrap()).unwrap());
    let second_load = Arc::clone(ProbeBinding::new().unwrap().registry());

    let started = [second_load, Arc::clone(&other_registry)].map(|registry| {
        let tables = Tables::new(
            Epoch::new("ep-1").unwrap(),
            AccountTable::default(),
            MemoryProbeTables::default(),
        );
        let store = WatchedStore::new(
            MemoryStore::new(registry, tables).unwrap(),
            Arc::new(Watch::default()),
        );
        let engine = ProbeEngine::over(
            ServedStore::new(store, Epoch::new("ep-1").unwrap()),
            ServerClock::new(0, 0).unwrap(),
            EpochMs::new(1_000_000).unwrap(),
            ProbeBinding::new().unwrap().into_binding(),
            InlineRuntime::new(),
        );
        engine.err()
    });

    let foreign = BindingError::ForeignRegistry {
        store: "probe".into(),
        foreign_registry: other_registry.fingerprint(),
        binding: "probe".into(),
        registry: binding.registry().fingerprint(),
    };
    assert_eq!(started, [None, Some(foreign)]);
}

#[test]
fn an_engine_starts_while_its_registrys_widest_hello_is_within_hello_response_max_bytes_and_not_one_byte_past()
 {
    let probe = Json::parse(ProbeBinding::REGISTRY).unwrap();
    let probe: BTreeMap<Box<str>, Json> =
        probe.as_object().unwrap().members().iter().cloned().collect();

    let refusal = |name_bytes: usize| {
        let mut products: BTreeMap<Box<str>, Json> =
            probe["products"].as_object().unwrap().members().iter().cloned().collect();
        products.insert(
            "n".repeat(name_bytes).into(),
            Json::parse(br#"{"surfaces": ["web"]}"#).unwrap(),
        );

        let mut members = probe.clone();
        members.insert("products".into(), Json::Object(Object::new(products)));

        let registry = Arc::new(Registry::load(&Json::Object(Object::new(members))).unwrap());
        let binding = Binding::new(
            Arc::clone(&registry),
            ProbeRules::new(&registry).unwrap(),
            ProbeCommands::new(&registry).unwrap(),
            ProbeInverses::new(&registry).unwrap(),
            NothingElsewhere,
            ProbeProjection::new(&registry).unwrap(),
            RevisionsKept::Latest(1),
        )
        .unwrap();

        let engine = ProbeEngine::new(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &Arc::new(Watch::default()),
            binding,
            InlineRuntime::new(),
        );
        engine.err().map(|error| error.to_string())
    };

    assert_eq!(
        [refusal(65_193), refusal(65_194)],
        [
            None,
            Some(
                "the registry \"probe\" answers a hello of 65537 bytes at its widest, past \
                 HELLO_RESPONSE_MAX_BYTES (65536)"
                    .to_string()
            ),
        ]
    );
}

#[test]
fn a_command_finds_an_id_the_product_holds_elsewhere_taken_before_its_writes_are_counted() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let board = registry.type_decl("board").unwrap().id();
    let held_elsewhere = ["b_0000000a", "b_0000000b"]
        .map(|id| RecordKey::new(board, RecordId::new(&Json::String(id.into())).unwrap()));
    let binding = Binding::new(
        Arc::clone(&registry),
        ProbeRules::new(&registry).unwrap(),
        ProbeCommands::new(&registry).unwrap(),
        ProbeInverses::new(&registry).unwrap(),
        HeldElsewhere::new(held_elsewhere.to_vec()),
        ProbeProjection::new(&registry).unwrap(),
        RevisionsKept::Latest(1),
    )
    .unwrap();
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        binding,
        InlineRuntime::new(),
    )
    .unwrap();
    let engine = engine.with_bounds(Bounds::new().shrink_effects(ByteCount::new(1)));

    let john = AccountId::new("John Doe").unwrap();
    let sprouted = ["b_0000000a", "b_0000000b", "b_0000000c"].map(|child| {
        let sprout = format!(
            r#"{{"scope": "self/probe", "cmd": {{"name": "probe.sprout",
                "args": {{"board": "b_00000001", "tag": "oak", "child": "{child}"}}}}}}"#
        );
        let sprout = Json::parse(sprout.as_bytes()).unwrap();
        let admitted = finished(engine.admit(&john, &Origin::Server { request: None }, &sprout));
        Canonical::new(&admitted.unwrap().to_json()).as_str().to_string()
    });

    assert_eq!(
        sprouted,
        [
            r#"{"code":"id-taken","s":"refused"}"#,
            r#"{"code":"id-taken","s":"refused"}"#,
            r#"{"code":"too-large","s":"refused"}"#,
        ]
    );
}

#[test]
fn the_deltas_a_command_and_a_check_generate_share_one_bound() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let parent = ScopeKey::new(&ScopeRef::new("tree/b_0000000a").unwrap(), None).unwrap();
    let branched = |effects: usize| {
        let binding = Binding::new(
            Arc::clone(&registry),
            ScriptedRules::new(&registry, &[], &[], Some(parent.clone())),
            ProbeCommands::new(&registry).unwrap(),
            ProbeInverses::new(&registry).unwrap(),
            NothingElsewhere,
            ProbeProjection::new(&registry).unwrap(),
            RevisionsKept::Latest(1),
        )
        .unwrap();
        let engine = ProbeEngine::new(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &Arc::new(Watch::default()),
            binding,
            InlineRuntime::new(),
        );
        let bounds = Bounds::new().shrink_effects(ByteCount::new(effects));
        let engine = engine.unwrap().with_bounds(bounds);

        let john = AccountId::new("John Doe").unwrap();
        let branch = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "board", "id": "b_0000000a", "born": null, "life": ["alive", null]}],
                "cmd": {"name": "probe.branch", "args": {"parent": "b_0000000a", "child": "b_0000000b", "title": "Plan"}}}"#,
        )
        .unwrap();
        let admitted = finished(engine.admit(&john, &Origin::Server { request: None }, &branch));
        let admitted = admitted.unwrap().to_json();
        admitted.get("code").or(admitted.get("s")).and_then(Json::as_str).unwrap().to_string()
    };

    let child_board = r#"{"delta":{"born":null,"id":"b_0000000b","life":["alive",null],"t":"board"},"scope":"acct:John Doe/probe"}"#;
    let parents_title = r#"{"delta":{"f":{"title":["Plan",null]},"id":"meta","t":"meta"},"scope":"tree:b_0000000a"}"#;
    let childs_title = r#"{"delta":{"f":{"title":["Plan",null]},"id":"meta","t":"meta"},"scope":"tree:b_0000000b"}"#;
    let by_command = child_board.len() + parents_title.len() + childs_title.len();
    let by_check = parents_title.len();
    assert_eq!(
        [by_command + by_check, by_command + by_check - 1].map(branched),
        ["ok", "too-large"]
    );
}

// Commands that run a call once and answer it sent again, arguments for arguments, as a replay.
struct RunOnce {
    ran: Mutex<Option<Json>>,
}

impl ResolvedPart for RunOnce {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T: Send> Commands<T> for RunOnce {
    type Replay = CommandOutcome;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        call: &CommandCall<'_>,
        _own: &mut O,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        let ran = self.ran.lock().unwrap_or_else(PoisonError::into_inner);
        let replays = ran.as_ref() == Some(call.sent_args());

        let replayed = Json::String("replayed".into());
        let outcome = CommandOutcome::new(Effects::new(), Vec::new(), Some(replayed));
        Ok(replays.then_some(outcome))
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        replay: CommandOutcome,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        Ok(replay)
    }

    async fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let mut ran = self.ran.lock().unwrap_or_else(PoisonError::into_inner);
        *ran = Some(call.sent_args().clone());

        let started_at = call.args().get("startedAt").cloned();
        Ok(CommandOutcome::new(Effects::new(), Vec::new(), started_at))
    }
}

#[test]
fn a_command_tells_a_call_sent_again_by_its_arguments_as_sent_while_it_writes_the_clamped_ones() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let binding = Binding::new(
        Arc::clone(&registry),
        ProbeRules::new(&registry).unwrap(),
        RunOnce {
            ran: Mutex::new(None),
        },
        ProbeInverses::new(&registry).unwrap(),
        NothingElsewhere,
        ProbeProjection::new(&registry).unwrap(),
        RevisionsKept::Latest(1),
    )
    .unwrap();
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        binding,
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let started = |server_now: u64, started_at: u64| {
        engine.wall().set(EpochMs::new(server_now).unwrap());
        let start = format!(
            r#"{{"scope": "self/probe", "cmd": {{"name": "probe.start", "args": {{"id": "run00001", "startedAt": {started_at}, "join": false}}}}}}"#
        );
        let start = Json::parse(start.as_bytes()).unwrap();
        let admitted = finished(engine.admit(&john, &Origin::Server { request: None }, &start));
        let admitted = admitted.unwrap().to_json();
        Canonical::new(admitted.get("detail").unwrap()).as_str().to_string()
    };

    let first = started(1_000_000, 900_000_000);
    let sent_again = started(2_000_000, 900_000_000);
    let another_late_one = started(2_000_000, 900_000_001);
    let in_time = started(2_000_000, 1_500_000);

    assert_eq!(
        [first, sent_again, another_late_one, in_time],
        ["1000000", r#""replayed""#, "2000000", "1500000"]
    );
}

// Titles a tree it declares: a command by answering every call as a replay, an inverse by what it undoes.
struct Retitling {
    registry: Arc<Registry>,
    tree: ScopeKey,
}

impl Retitling {
    fn titled(&self) -> Effects<CommandDelta> {
        let meta = self.registry.type_decl("meta").unwrap();
        let title = Json::String("Big plan".into());
        let titled = ServerDelta::new(Arc::clone(meta), RecordId::named("meta"));
        let titled =
            titled.with_register(meta.field("title").unwrap(), title, WriteStamp::Minted).unwrap();

        let mut effects = Effects::new();
        effects.push(self.tree.clone(), CommandDelta::new(titled));
        effects
    }

    // What its call wrote, as the caller's write map names it.
    fn write(&self) -> Vec<WriteEntry> {
        let meta = self.registry.type_decl("meta").unwrap();
        let written = WriteEntry::new(Arc::clone(meta), RecordId::named("meta"));
        vec![written.with_field(meta.field("title").unwrap(), WriteStamp::Minted).unwrap()]
    }
}

impl ResolvedPart for Retitling {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.registry.fingerprint())
    }
}

impl<T: Send> Commands<T> for Retitling {
    type Replay = ();

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        _own: &mut O,
    ) -> Result<Option<()>, RuleError> {
        Ok(Some(()))
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::new(BTreeSet::from([self.tree.clone()])))
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _replay: (),
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        Ok(CommandOutcome::new(self.titled(), self.write(), None))
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        unreachable!("every call is a replay")
    }
}

impl<T: Send> Inverses<T> for Retitling {
    async fn declare<D: Discovery<T>>(
        &self,
        _call: &InverseCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::new(BTreeSet::from([self.tree.clone()])))
    }

    fn proves(&self, _call: &InverseCall<'_>) -> bool {
        true
    }

    async fn undo<L: Locked<T>>(
        &self,
        _call: &InverseCall<'_>,
        _locked: &mut L,
    ) -> Result<Undo, RuleError> {
        Ok(Undo::Applied {
            effects: self.titled(),
            write: self.write(),
        })
    }
}

#[test]
fn a_replay_of_a_command_and_an_inverse_write_the_deltas_and_the_write_map_they_answer() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let john = AccountId::new("John Doe").unwrap();
    let tree = ScopeKey::tree(&TreeId::new("b_00000004").unwrap());
    let retitling = || Retitling {
        registry: Arc::clone(&registry),
        tree: tree.clone(),
    };
    let written_by = |cmd: &str| {
        let binding = Binding::new(
            Arc::clone(&registry),
            ProbeRules::new(&registry).unwrap(),
            retitling(),
            retitling(),
            NothingElsewhere,
            ProbeProjection::new(&registry).unwrap(),
            RevisionsKept::Latest(1),
        )
        .unwrap();
        let engine = ProbeEngine::new(
            &four_trees(),
            EpochMs::new(1_000_000).unwrap(),
            &Arc::new(Watch::default()),
            binding,
            InlineRuntime::new(),
        )
        .unwrap();

        let intent = format!(r#"{{"scope": "self/probe", "cmd": {cmd}}}"#);
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let admitted = finished(engine.admit(&john, &Origin::Server { request: None }, &intent));
        let admitted = admitted.unwrap().to_json();
        let write_map = Canonical::new(admitted.get("write").unwrap()).as_str().to_string();

        let dumped = Json::parse(engine.dumped().unwrap().as_bytes()).unwrap();
        let rows = dumped.get("rows").and_then(|rows| rows.get("tree:b_00000004")).unwrap();
        let meta = rows
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row.get("t").and_then(Json::as_str) == Some("meta"));
        let title = meta.and_then(|row| row.get("f")).and_then(|fields| fields.get("title"));
        (
            Canonical::new(title.unwrap()).as_str().to_string(),
            write_map,
        )
    };

    let command = written_by(
        r#"{"name": "probe.sprout", "args": {"board": "b_00000004", "tag": "oak", "child": "b_0000000d"}}"#,
    );
    let inverse = written_by(
        r#"{"name": "probe.unbranch", "args": {"input": {"parent": "b_00000004", "child": "b_00000004", "title": "Plan"},
            "evidence": {"expectedEpoch": "ep-1", "ownedFields": [], "unchangedCreatedRecords": [], "unchangedCreatedScopes": []}}}"#,
    );

    let title = r#"["Big plan","1000000:0:srv"]"#.to_string();
    let write_map = r#"[{"f":{"title":"1000000:0:srv"},"id":"meta","t":"meta"}]"#.to_string();
    let titled = (title, write_map);
    assert_eq!([&command, &inverse], [&titled, &titled]);
}
