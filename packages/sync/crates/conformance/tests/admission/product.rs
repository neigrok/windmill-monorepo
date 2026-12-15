use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, RecordId, RecordKey, ReplicaId, ScopeKey, ScopeRef};
use sync_core::json::Json;
use sync_core::seq::{IntentNumber, Seq};
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::ProbeCommands;
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::admission::locked::LockedView;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::admission::shape;
use sync_server::admission::working::Working;
use sync_server::errors::{AdmitError, FaultCause, FaultCount, RuleError, StoreFault};
use sync_server::ports::product::{
    Binding, Change, Committed, Declared, Effects, Elsewhere, IntentView, Locked, Origin,
    Projection, RevisionsKept, Rules, ServerDelta, WriteStamp,
};
use sync_server::ports::publisher::Frame;
use sync_server::ports::store::{RowAddress, Store};
use sync_server::refusal::{Refusal, RefusalCode};
use sync_server::runtimes::InlineRuntime;

use crate::watched::Watch;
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

impl<T> Elsewhere<T> for HeldElsewhere {
    async fn held<L: Locked<T>>(
        &self,
        keys: &[RecordKey],
        _locked: &mut L,
    ) -> Result<Vec<RecordKey>, StoreFault> {
        Ok(keys.iter().filter(|key| self.held.contains(key)).cloned().collect())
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

impl<T: Send> Projection<T> for CreatedScopes {
    type Writes = ();

    fn project(&self, committed: &Committed) {
        let mut created = self.created.lock().unwrap_or_else(PoisonError::into_inner);
        created.extend(committed.created().iter().cloned());
    }

    async fn write(&self, _writes: (), _storage: &mut T) -> Result<(), StoreFault> {
        Ok(())
    }
}

// Rules that declare some scopes, read others, and title the meta of one scope.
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

impl<T: Send> Rules<T> for ScriptedRules {
    async fn declare<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError> {
        if !self.read.is_empty() {
            locked.find_scopes(&self.read).await.map_err(RuleError::Store)?;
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
        HeldElsewhere::new(vec![held_elsewhere]),
        CreatedScopes::new(Arc::clone(&created_scopes)),
        RevisionsKept::Latest(1),
    );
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
        ProbeElsewhere::new(),
        ProbeProjection::new(),
        RevisionsKept::Latest(1),
    );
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
            Frame::Change { scope, seq, .. } => (scope, seq.get()),
            Frame::Death { .. } => unreachable!("no scope dies here"),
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
fn a_product_reaching_past_what_the_admission_declared_and_locked_is_a_fault_naming_the_scope() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let jane = AccountId::new("Jane Doe").unwrap();
    let janes_product = ScopeKey::new(&ScopeRef::new("self/probe").unwrap(), Some(&jane)).unwrap();
    let engine = |rules: ScriptedRules| {
        let binding = Binding::new(
            Arc::clone(&registry),
            rules,
            ProbeCommands::new(&registry).unwrap(),
            ProbeElsewhere::new(),
            ProbeProjection::new(),
            RevisionsKept::Latest(1),
        );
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
fn a_parent_read_or_a_child_read_outside_the_locked_scopes_is_a_fault_naming_the_scope() {
    let binding = ProbeBinding::new().unwrap();
    let registry = Arc::clone(binding.registry());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
        "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        binding.into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let jane = AccountId::new("Jane Doe").unwrap();
    let product = ScopeRef::new("self/probe").unwrap();
    let janes_product = ScopeKey::new(&product, Some(&jane)).unwrap();
    let run = registry.type_decl("run").unwrap().id();
    let lap = registry.type_decl("lap").unwrap().id();
    let run_id = RecordId::new(&Json::String("run00001".into())).unwrap();
    let janes_run = RowAddress::new(janes_product.clone(), RecordKey::new(run, run_id));

    let big_task = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
            "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
    )
    .unwrap();
    let server_now = EpochMs::new(1_000_000).unwrap();
    let server = Origin::Server { request: None };
    let intent = shape::check(&registry, &john, &server, &big_task, server_now).unwrap();
    let working = Working::new(intent, server_now);
    let mut transaction = finished(engine.engine().store().write()).unwrap();
    let declared = BTreeSet::new();
    let mut locked = LockedView::new(&mut transaction, &working, &john, &declared);

    let parents = finished(locked.lock_rows(std::slice::from_ref(&janes_run)));
    let children = finished(locked.find_children(std::slice::from_ref(&janes_run), lap));

    let unconfined = || {
        let scope = Box::new(janes_product.clone());
        Err(StoreFault::Fault(FaultCause::UnconfinedRead { scope }))
    };
    assert_eq!(parents.map(|parents| parents.len()), unconfined());
    assert_eq!(children.map(|children| children.len()), unconfined());
}
