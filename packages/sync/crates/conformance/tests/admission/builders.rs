use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use sqlx::postgres::PgPoolOptions;
use sync_core::clock::EpochMs;
use sync_core::codes::RefusalCode;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, GestureId, RecordId, ScopeKey, ScopeRef, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::ProbeInverses;
use sync_probe::rules::ProbeRules;
use sync_server::admission::result::Admitted;
use sync_server::errors::{CallError, RuleError, StoreFault};
use sync_server::ports::call::{
    Built, BuiltDeltas, CallAdmits, FixedIntent, InOrder, Initial, IntentBuilder,
};
use sync_server::ports::product::{
    Binding, CallNote, CommandCall, CommandOutcome, Commands, Committed, Declared, Discovery,
    Effects, IdState, Locked, NothingElsewhere, OwnScope, Projection, ResolvedPart,
};
use sync_server::refusal::Refusal;
use sync_server::runtimes::{InlineRuntime, TokioRuntime};

use crate::calls::{canonical, lock_waiters};
use crate::database::with_database;
use crate::reads::four_trees;
use crate::watched::{Injected, Watch};
use crate::{ProbeEngine, finished};

// Opens a scope, reads the own scopes it reads, and answers as scripted, counting each time it is asked.
#[derive(Clone)]
struct Scripted {
    scope: ScopeRef,
    trees: Vec<TreeId>,
    own: Vec<ScopeRef>,
    reads: Vec<ScopeRef>,
    built: Result<Built, Refusal>,
    asked: Arc<AtomicUsize>,
}

impl Scripted {
    fn new(scope: &str, trees: &[&str], built: Result<Built, Refusal>) -> Self {
        Self {
            scope: ScopeRef::new(scope).unwrap(),
            trees: trees.iter().map(|tree| TreeId::new(tree).unwrap()).collect(),
            own: Vec::new(),
            reads: Vec::new(),
            built,
            asked: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn reading(self, own: &[&str]) -> Self {
        let own: Vec<ScopeRef> = own.iter().map(|scope| ScopeRef::new(scope).unwrap()).collect();
        Self {
            reads: own.clone(),
            own,
            ..self
        }
    }

    fn reading_unnamed(self, reads: &[&str]) -> Self {
        Self {
            reads: reads.iter().map(|scope| ScopeRef::new(scope).unwrap()).collect(),
            ..self
        }
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::Relaxed)
    }
}

fn built(intent: &str) -> Built {
    Built::Intent(Json::parse(intent.as_bytes()).unwrap())
}

impl<T> IntentBuilder<T> for Scripted {
    fn initial(&self) -> Initial<'_> {
        Initial::Scope {
            scope: &self.scope,
            trees: &self.trees,
            own: &self.own,
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        self.asked.fetch_add(1, Ordering::Relaxed);

        for own in &self.reads {
            locked.named_own(own)?;
        }
        self.built.clone().map_err(RuleError::Refused)
    }
}

// Reads each scope as John's own, naming his overlay of Jane's tree 3 alone, and tells what each read answered.
#[derive(Clone)]
struct ToldOwnReads {
    scope: ScopeRef,
    trees: Vec<TreeId>,
    own: Vec<ScopeRef>,
    reads: Vec<ScopeRef>,
}

impl ToldOwnReads {
    fn new(reads: &[&str]) -> Self {
        Self {
            scope: ScopeRef::new("self/probe").unwrap(),
            trees: vec![TreeId::new("b_00000003").unwrap()],
            own: vec![ScopeRef::new("self/overlay/b_00000003").unwrap()],
            reads: reads.iter().map(|scope| ScopeRef::new(scope).unwrap()).collect(),
        }
    }
}

impl<T> IntentBuilder<T> for ToldOwnReads {
    fn initial(&self) -> Initial<'_> {
        Initial::Scope {
            scope: &self.scope,
            trees: &self.trees,
            own: &self.own,
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        let told = self.reads.iter().map(|scope| match locked.named_own(scope) {
            Ok(read) => read.key().to_string(),
            Err(fault) => fault.to_string(),
        });
        let told = told.map(|told| Json::String(told.into())).collect();

        Ok(Built::Nothing {
            detail: Some(Json::Array(told)),
        })
    }
}

// Adds a record of John's under the first of two ids nothing holds, and answers which and when.
#[derive(Clone)]
struct NextRecord {
    scope: ScopeRef,
    type_decl: Arc<TypeDecl>,
    ids: [RecordId; 2],
    fields: String,
}

impl NextRecord {
    fn new(registry: &Registry, type_name: &str, ids: [&str; 2], fields: &str) -> Self {
        Self {
            scope: ScopeRef::new("self/probe").unwrap(),
            type_decl: Arc::clone(registry.type_decl(type_name).unwrap()),
            ids: ids.map(|id| RecordId::new(&Json::String(id.into())).unwrap()),
            fields: fields.to_string(),
        }
    }

    fn card(registry: &Registry, title: &str) -> Self {
        let fields = format!(r#", "f": {{"title": ["{title}", null]}}"#);
        Self::new(registry, "card", ["card0001", "card0002"], &fields)
    }
}

impl<T> IntentBuilder<T> for NextRecord {
    fn initial(&self) -> Initial<'_> {
        Initial::Scope {
            scope: &self.scope,
            trees: &[],
            own: &[],
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        let johns = locked.own_scope();
        let states = locked.find_id_states(&johns, &self.type_decl, &self.ids).await?;
        let Some(id) = self.ids.iter().find(|id| states.get(*id) == Some(&IdState::None)) else {
            let held = Json::String("both ids are held".into());
            return Ok(Built::Nothing { detail: Some(held) });
        };
        let id = id.canonical().as_str();

        let record = format!(
            r#"{{"t": "{}", "id": {id}, "born": null, "life": ["alive", null]{}}}"#,
            self.type_decl.name(),
            self.fields
        );
        let detail = format!(r#"{{"id": {id}, "at": {}}}"#, server_now.get());
        let deltas = BuiltDeltas::new(vec![Json::parse(record.as_bytes()).unwrap()]);
        let deltas = deltas.with_detail(Json::parse(detail.as_bytes()).unwrap());
        Ok(Built::Deltas(deltas))
    }
}

// One card, then another titled with the time the first one's result keeps.
struct TwoCards<'r> {
    registry: &'r Registry,
}

impl<T> CallAdmits<T> for TwoCards<'_> {
    type Builder = NextRecord;

    fn note(&self) -> Option<&CallNote> {
        None
    }

    fn first(&self) -> NextRecord {
        NextRecord::card(self.registry, "Big task")
    }

    fn next(&self, results: &[Json]) -> Option<NextRecord> {
        let [first] = results else {
            return None;
        };
        let at = first.get("detail").and_then(|detail| detail.get("at")).unwrap();
        let title = format!("at {}", Canonical::new(at).as_str());
        Some(NextRecord::card(self.registry, &title))
    }
}

// Commands that write nothing and say who answered.
struct SilentCommands;

impl ResolvedPart for SilentCommands {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T: Send> Commands<T> for SilentCommands {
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
        _call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let detail = Json::String("the command's".into());
        Ok(CommandOutcome::new(
            Effects::new(),
            Vec::new(),
            Some(detail),
        ))
    }
}

// A read model of what each committed admission tells it: its gesture, its call's note, changes and created scopes.
struct Told {
    committed: Arc<Mutex<Vec<String>>>,
}

impl Told {
    fn new(committed: &Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            committed: Arc::clone(committed),
        }
    }
}

impl ResolvedPart for Told {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T: Send> Projection<T> for Told {
    type Writes = ();

    fn project(&self, committed: &Committed) {
        let gesture = committed.gesture().map_or("none", GestureId::as_str);
        let note = committed.note().map_or("no note", CallNote::as_str);
        let created: Vec<String> = committed.created().iter().map(ScopeKey::to_string).collect();
        let told = format!(
            "{gesture}, {note}: {} changed, {created:?} created",
            committed.changes().len()
        );
        self.committed.lock().unwrap_or_else(PoisonError::into_inner).push(told);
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

fn answer(called: Result<Admitted, CallError>) -> String {
    match called {
        Ok(answer) => Canonical::new(&answer.to_json()).as_str().to_string(),
        Err(error) => error.to_string(),
    }
}

#[test]
fn a_built_intent_must_keep_to_its_opening_and_pass_every_check_a_sent_one_passes() {
    let state = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
        "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}},
        "scopes": {
            "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
                "digest": "0000000000000000000000000000000000000000000000000000000000000000"},
            "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 4, "counters": {},
                "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                "governedBy": "acct:John Doe/probe#board#b_00000001"}},
        "rows": {
            "acct:John Doe/probe": [{"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                "born": "1000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}]}}"#;
    let watch = Arc::new(Watch::default());
    let probe = ProbeBinding::new().unwrap();
    let registry = probe.registry();
    let binding = Binding::new(
        Arc::clone(registry),
        ProbeRules::new(registry).unwrap(),
        SilentCommands,
        ProbeInverses::new(registry).unwrap(),
        NothingElsewhere,
        Told::new(&Arc::default()),
        ProbeBinding::REVISIONS_KEPT,
    )
    .unwrap();
    let now = EpochMs::new(1_000_000).unwrap();
    let engine = ProbeEngine::new(state, now, &watch, binding, InlineRuntime::new()).unwrap();
    let john = AccountId::new("John Doe").unwrap();

    let day =
        r#"{"t": "day", "id": "2000-01-01", "life": ["alive", null], "f": {"score": [5, null]}}"#;
    let guard = r#"{"t": "day", "id": "2000-01-01", "field": "score", "stamp": "1000:0:srv"}"#;
    let guarded = BuiltDeltas::new(vec![Json::parse(day.as_bytes()).unwrap()]);
    let guarded = guarded.with_guards(vec![Json::parse(guard.as_bytes()).unwrap()]);

    let copy = r#"{"scope": "self/probe", "cmd": {"name": "probe.copy", "args": {"src": "b_00000001", "dst": "b_00000002"}}}"#;
    let admits = [
        (
            "another scope",
            Scripted::new(
                "self/probe",
                &[],
                Ok(built(
                    r#"{"scope": "tree/b_00000001", "d": [{"t": "tag", "id": "tag00001", "born": null,
                    "life": ["alive", null], "f": {"label": ["Oak", null]}}]}"#,
                )),
            ),
        ),
        (
            "no tree held",
            Scripted::new("self/probe", &[], Ok(built(copy))),
        ),
        (
            "one tree of two held",
            Scripted::new("self/probe", &["b_00000001"], Ok(built(copy))),
        ),
        (
            "both held, one absent",
            Scripted::new("self/probe", &["b_00000001", "b_00000002"], Ok(built(copy))),
        ),
        (
            "an unknown member",
            Scripted::new(
                "self/probe",
                &[],
                Ok(built(
                    r#"{"scope": "self/probe", "d": [], "colour": "red"}"#,
                )),
            ),
        ),
        (
            "a replica's type",
            Scripted::new(
                "self/overlay/b_00000001",
                &[],
                Ok(built(
                    r#"{"scope": "self/overlay/b_00000001", "d": [{"t": "mark", "id": "oak", "f": {"done": [true, null]}}]}"#,
                )),
            ),
        ),
        (
            "a lap of no run",
            Scripted::new(
                "self/probe",
                &[],
                Ok(built(
                    r#"{"scope": "self/probe", "d": [{"t": "lap", "id": "lap00001", "born": null,
                    "life": ["alive", null], "f": {"runId": ["run00001", null], "at": [1000, null]}}]}"#,
                )),
            ),
        ),
        (
            "a guard no stored day meets",
            Scripted::new("self/probe", &[], Ok(Built::Deltas(guarded))),
        ),
        (
            "nothing of a bare scope",
            Scripted::new("self/probe", &[], Ok(Built::Initial)),
        ),
        (
            "a tree read as own",
            Scripted::new("self/probe", &[], Ok(Built::Nothing { detail: None }))
                .reading(&["tree/b_00000001"]),
        ),
        (
            "an own scope read unnamed",
            Scripted::new("self/probe", &[], Ok(Built::Nothing { detail: None }))
                .reading_unnamed(&["self/probe"]),
        ),
    ];
    let args = Json::parse(b"{}").unwrap();
    let answers: Vec<String> = admits
        .iter()
        .map(|(name, builder)| {
            let admits = InOrder::new(builder.clone());
            let called = finished(engine.engine().call(&john, None, "build", &args, &admits));
            format!("{name}, asked {}: {}", builder.asked(), answer(called))
        })
        .collect();

    assert_eq!(
        answers,
        [
            r#"another scope, asked 1: {"code":"invalid","s":"refused"}"#,
            r#"no tree held, asked 1: {"code":"invalid","s":"refused"}"#,
            r#"one tree of two held, asked 1: {"code":"invalid","s":"refused"}"#,
            r#"both held, one absent, asked 1: {"detail":"the command's","s":"ok","seq":1,"write":[]}"#,
            r#"an unknown member, asked 1: {"code":"invalid","s":"refused"}"#,
            r#"a replica's type, asked 1: {"code":"forbidden","s":"refused"}"#,
            r#"a lap of no run, asked 1: {"code":"parent-dead","s":"refused"}"#,
            r#"a guard no stored day meets, asked 1: {"code":"stale","detail":{"current":null,"field":"score","id":"2000-01-01","t":"day"},"s":"refused"}"#,
            r#"nothing of a bare scope, asked 1: {"code":"invalid","s":"refused"}"#,
            r#"a tree read as own, asked 0: {"code":"internal","s":"refused"}"#,
            r#"an own scope read unnamed, asked 1: {"code":"internal","s":"refused"}"#,
        ]
    );
    assert!(engine.frames().is_empty());
    let only_the_clock_moved = state.replace(r#""ms": 0"#, r#""ms": 1000000"#);
    assert_eq!(engine.dumped().unwrap(), canonical(&only_the_clock_moved));
}

#[test]
fn a_scope_read_as_his_own_that_its_builder_never_named_own_is_a_fault_worded_from_that_read() {
    let engine = ProbeEngine::new(
        &four_trees(),
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let args = Json::parse(b"{}").unwrap();

    let reads = ToldOwnReads::new(&[
        "self/overlay/b_00000003",
        "self/probe",
        "tree/b_00000003",
        "device/probe",
    ]);
    let called = finished(engine.engine().call(&john, None, "own", &args, &InOrder::new(reads)));

    let unnamed = |scope: &str| {
        format!(
            r#""fault: the product read {scope} as its caller's own, which its builder's `Initial::Scope::own` does not name""#
        )
    };
    assert_eq!(
        answer(called),
        format!(
            r#"{{"detail":["acct:John Doe/overlay/b_00000003",{},{},{}],"s":"ok","seq":1}}"#,
            unnamed("self/probe"),
            unnamed("tree/b_00000003"),
            unnamed("device/probe")
        )
    );
}

#[test]
fn a_builder_is_asked_only_past_the_access_check_and_never_for_a_stored_part() {
    let state = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
        "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}},
        "scopes": {"tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 4, "counters": {},
            "digest": "0000000000000000000000000000000000000000000000000000000000000000",
            "governedBy": "acct:John Doe/probe#board#b_00000001"}}}"#;
    let engine = ProbeEngine::new(
        state,
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let jane = AccountId::new("Jane Doe").unwrap();
    let args = Json::parse(b"{}").unwrap();

    let builder = Scripted::new(
        "tree/b_00000001",
        &[],
        Ok(built(
            r#"{"scope": "tree/b_00000001", "d": [{"t": "tag", "id": "tag00001", "born": null,
            "life": ["alive", null], "f": {"label": ["Oak", null]}}]}"#,
        )),
    );
    let admits = InOrder::new(builder.clone());
    let call = |caller| {
        let called =
            engine.engine().call(caller, Some("Original request"), "build", &args, &admits);
        format!(
            "{} after {} asked",
            answer(finished(called)),
            builder.asked()
        )
    };
    let told = [call(&jane), call(&john), call(&john)];

    assert_eq!(
        told,
        [
            r#"{"code":"not-found","s":"refused"} after 0 asked"#,
            r#"{"s":"ok","seq":5} after 1 asked"#,
            r#"{"s":"ok","seq":5} after 1 asked"#,
        ]
    );
}

#[test]
fn a_builder_with_nothing_to_write_advances_and_publishes_nothing_and_its_answer_is_kept() {
    let committed = Arc::default();
    let probe = ProbeBinding::new().unwrap();
    let registry = probe.registry();
    let binding = Binding::new(
        Arc::clone(registry),
        ProbeRules::new(registry).unwrap(),
        SilentCommands,
        ProbeInverses::new(registry).unwrap(),
        NothingElsewhere,
        Told::new(&committed),
        ProbeBinding::REVISIONS_KEPT,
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
    let args = Json::parse(b"{}").unwrap();

    let read = Built::Nothing {
        detail: Some(Json::String("already so".into())),
    };
    let builder = Scripted::new("self/probe", &[], Ok(read));
    let admits = InOrder::new(builder.clone());
    let call = || {
        let called = engine.engine().call(&john, Some("Original request"), "build", &args, &admits);
        answer(finished(called))
    };
    let answers = [call(), call()];

    assert_eq!(answers, [r#"{"detail":"already so","s":"ok","seq":0}"#; 2]);
    assert_eq!(builder.asked(), 1);
    assert!(engine.frames().is_empty());
    assert_eq!(
        *committed.lock().unwrap(),
        [r#"Original request, no note: 0 changed, ["acct:John Doe/probe"] created"#]
    );
    assert_eq!(
        engine.dumped().unwrap(),
        canonical(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
                "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 0,
                    "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"}},
                "requests": {"John Doe": [{"requestId": "Original request",
                    "digest": "af6e14900ecd660bb8cf8485416f8040996dbf44c2da282078873b828473b572",
                    "state": "done", "result": {"s": "ok", "seq": 0, "detail": "already so"}, "startedAt": 1000000,
                    "parts": [{"k": 1, "result": {"s": "ok", "seq": 0, "detail": "already so"}}]}]}}"#
        )
    );
}

#[test]
fn a_builders_refusal_is_its_part_its_fault_ends_the_call_and_its_transient_failure_stores_nothing()
{
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let args = Json::parse(b"{}").unwrap();

    let refusal = Refusal::new(RefusalCode::NotFound);
    let refuses = Scripted::new("self/probe", &[], Err(refusal));
    let admits = InOrder::new(refuses.clone()).then(refuses.clone());
    let refused = engine.engine().call(&john, Some("refused"), "build", &args, &admits);
    let refused = answer(finished(refused));

    let two_cards = TwoCards {
        registry: engine.engine().binding().registry(),
    };
    watch.inject(Some(Injected::Fault("rows.lock_ids")));
    let faulted = engine.engine().call(&john, Some("faulted"), "build", &args, &two_cards);
    let faulted = answer(finished(faulted));

    watch.inject(Some(Injected::Transient("rows.lock_ids")));
    let transient = engine.engine().call(&john, Some("transient"), "build", &args, &two_cards);
    let transient = answer(finished(transient));

    assert_eq!(
        [refused, faulted, transient],
        [
            r#"{"code":"not-found","s":"refused"}"#,
            r#"{"code":"internal","s":"refused"}"#,
            "an admit of the call failed, and those before it stand: transient deadlock (watched: a deadlock injected at rows.lock_ids)",
        ]
    );
    assert_eq!(refuses.asked(), 1);
    assert!(engine.frames().is_empty());
    assert_eq!(
        engine.dumped().unwrap(),
        canonical(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
                "requests": {"John Doe": [
                    {"requestId": "faulted", "digest": "af6e14900ecd660bb8cf8485416f8040996dbf44c2da282078873b828473b572",
                     "state": "done", "result": {"s": "refused", "code": "internal"}, "startedAt": 1000000,
                     "parts": [{"k": 1, "result": {"s": "refused", "code": "internal"}}]},
                    {"requestId": "refused", "digest": "af6e14900ecd660bb8cf8485416f8040996dbf44c2da282078873b828473b572",
                     "state": "done", "result": {"s": "refused", "code": "not-found"}, "startedAt": 1000000,
                     "parts": [{"k": 1, "result": {"s": "refused", "code": "not-found"}}]}]}}"#
        )
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_resumed_call_builds_its_later_admits_from_the_details_its_first_run_stored() {
    let watch = Arc::new(Watch::default());
    let first = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let args = Json::parse(b"{}").unwrap();

    let two_cards = TwoCards {
        registry: first.engine().binding().registry(),
    };
    let valve = Arc::new(tokio::sync::Mutex::new(()));
    let _never_dropped = Arc::clone(&valve).lock_owned().await;
    watch.pause_after(1, "commit", valve);
    tokio::select! {
        _ = first.engine().call(&john, Some("Original request"), "build", &args, &two_cards) => {
            unreachable!("the call waits before its second commit")
        }
        () = watch.reach_pause() => {}
    }

    let later = ProbeEngine::new(
        &first.dumped().unwrap(),
        EpochMs::new(1_060_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let two_cards = TwoCards {
        registry: later.engine().binding().registry(),
    };
    let resumed = later.engine().call(&john, Some("Original request"), "build", &args, &two_cards);
    let resumed = answer(resumed.await);

    assert_eq!(
        resumed,
        r#"{"detail":{"at":1060000,"id":"card0002"},"s":"ok","seq":2}"#
    );
    assert_eq!(
        later.dumped().unwrap(),
        canonical(
            r#"{"epoch": "ep-1", "clock": {"ms": 1060000, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
                "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 2,
                    "counters": {"card": 2}, "digest": "8128991f85cde2227b1485f3ee1bbde81be8870f5705f4a5a99619edb257e439"}},
                "rows": {"acct:John Doe/probe": [
                    {"t": "card", "id": "card0001", "born": "1000000:0:srv", "life": ["alive", "1000000:0:srv"],
                     "f": {"title": ["Big task", "1000000:0:srv"]}, "seq": 1, "rc": 1000000, "ru": 1000000},
                    {"t": "card", "id": "card0002", "born": "1060000:0:srv", "life": ["alive", "1060000:0:srv"],
                     "f": {"title": ["at 1000000", "1060000:0:srv"]}, "seq": 2, "rc": 1060000, "ru": 1060000}]},
                "requests": {"John Doe": [{"requestId": "Original request",
                    "digest": "af6e14900ecd660bb8cf8485416f8040996dbf44c2da282078873b828473b572", "state": "done",
                    "result": {"s": "ok", "seq": 2, "detail": {"id": "card0002", "at": 1060000}}, "startedAt": 1060000,
                    "parts": [{"k": 1, "result": {"s": "ok", "seq": 1, "detail": {"id": "card0001", "at": 1000000}}},
                        {"k": 2, "result": {"s": "ok", "seq": 2, "detail": {"id": "card0002", "at": 1060000}}}]}]}}"#
        )
    );
}

#[test]
fn a_builder_reads_an_id_another_scope_holds_or_whose_tree_another_governs_as_foreign() {
    let watch = Arc::new(Watch::default());
    let server = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
            "accounts": {"Jane Roe": {"name": "Jane Roe"}, "John Doe": {"name": "John Doe"}},
            "scopes": {
                "acct:Jane Roe/probe": {"kind": "product", "owner": "Jane Roe", "state": "alive", "seq": 1,
                    "counters": {"card": 1}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"},
                "tree:b_00000001": {"kind": "tree", "owner": "Jane Roe", "state": "alive", "seq": 1, "counters": {},
                    "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:Jane Roe/probe#board#b_00000001"}},
            "rows": {"acct:Jane Roe/probe": [{"t": "card", "id": "card0001", "born": "1000:0:srv",
                "life": ["alive", "1000:0:srv"], "f": {"title": ["Jane's", "1000:0:srv"]}, "seq": 1, "rc": 1000,
                "ru": 1000}]}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let args = Json::parse(b"{}").unwrap();
    let registry = server.engine().binding().registry();

    let next_card = InOrder::new(NextRecord::card(registry, "Big task"));
    let card = server.engine().call(&john, None, "build", &args, &next_card);
    let card = answer(finished(card));

    let next_board = NextRecord::new(registry, "board", ["b_00000001", "b_00000002"], "");
    let next_board = InOrder::new(next_board);
    let board = server.engine().call(&john, None, "build", &args, &next_board);
    let board = answer(finished(board));

    assert_eq!(
        [card, board],
        [
            r#"{"detail":{"at":1000000,"id":"card0002"},"s":"ok","seq":1}"#,
            r#"{"detail":{"at":1000000,"id":"b_00000002"},"s":"ok","seq":2}"#
        ]
    );
}

#[test]
fn every_intent_of_a_call_carries_the_calls_gesture_and_its_note_whatever_it_names_itself() {
    let committed = Arc::default();
    let probe = ProbeBinding::new().unwrap();
    let registry = probe.registry();
    let binding = Binding::new(
        Arc::clone(registry),
        ProbeRules::new(registry).unwrap(),
        SilentCommands,
        ProbeInverses::new(registry).unwrap(),
        NothingElsewhere,
        Told::new(&committed),
        ProbeBinding::REVISIONS_KEPT,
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
    let args = Json::parse(b"{}").unwrap();

    let card = Json::parse(
        br#"{"scope": "self/probe", "gestureId": "its own", "d": [{"t": "card", "id": "card0001", "born": null,
            "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
    )
    .unwrap();
    let day = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "day", "id": "2000-01-01", "life": ["alive", null], "f": {"score": [5, null]}}]}"#,
    )
    .unwrap();
    let copy = Json::parse(
        br#"{"scope": "self/probe", "cmd": {"name": "probe.copy", "args": {"src": "b_00000001", "dst": "b_00000002"}}}"#,
    )
    .unwrap();
    let card_and_day = InOrder::new(FixedIntent::new(&card))
        .then(FixedIntent::new(&day))
        .with_note(CallNote::new("from Big laptop"));
    let same_day_twice = InOrder::new(FixedIntent::new(&day)).then(FixedIntent::new(&day));
    let copied = InOrder::new(Scripted::new(
        "self/probe",
        &["b_00000001", "b_00000002"],
        Ok(Built::Intent(copy)),
    ));
    let engine = engine.engine();
    let answers = [
        finished(engine.call(
            &john,
            Some("Original request"),
            "fixed",
            &args,
            &card_and_day,
        )),
        finished(engine.call(&john, None, "fixed", &args, &same_day_twice)),
        finished(engine.call(&john, None, "built", &args, &copied)),
    ];

    assert_eq!(
        answers.map(answer),
        [
            r#"{"s":"ok","seq":2}"#,
            r#"{"s":"ok","seq":4}"#,
            r#"{"detail":"the command's","s":"ok","seq":4,"write":[]}"#,
        ]
    );
    assert_eq!(
        *committed.lock().unwrap(),
        [
            r#"Original request, from Big laptop: 1 changed, ["acct:John Doe/probe"] created"#,
            "Original request, from Big laptop: 1 changed, [] created",
            "srv_00000000000000000000000000000001, no note: 1 changed, [] created",
            "srv_00000000000000000000000000000001, no note: 1 changed, [] created",
            "srv_00000000000000000000000000000002, no note: 0 changed, [] created",
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn two_processes_build_one_after_the_other_under_the_scope_lock() {
    with_database("calls_builders", async |options, pool| {
        let watch = Arc::new(Watch::default());
        let first = ProbeEngine::in_postgres(
            options.clone(),
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let first = first.await.unwrap();
        let unwatched = Arc::new(Watch::default());
        let second = ProbeEngine::beside(
            options,
            PgPoolOptions::new(),
            EpochMs::new(1_000_001).unwrap(),
            &unwatched,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let second = second.await.unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let args = Json::parse(b"{}").unwrap();

        let valve = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        watch.pause("commit", valve);
        let firsts = NextRecord::card(first.engine().binding().registry(), "First");
        let firsts = InOrder::new(firsts);
        let seconds = NextRecord::card(second.engine().binding().registry(), "Second");
        let seconds = InOrder::new(seconds);
        let release = async {
            lock_waiters(&pool, 1).await;
            drop(held);
        };
        let (first_called, second_called, ()) = tokio::join!(
            first.engine().call(&john, Some("first"), "build", &args, &firsts),
            async {
                watch.reach_pause().await;
                second.engine().call(&john, Some("second"), "build", &args, &seconds).await
            },
            release,
        );
        let third = second.engine().call(&john, None, "build", &args, &seconds).await;

        assert_eq!(
            [first_called, second_called, third].map(answer),
            [
                r#"{"detail":{"at":1000000,"id":"card0001"},"s":"ok","seq":1}"#,
                r#"{"detail":{"at":1000001,"id":"card0002"},"s":"ok","seq":2}"#,
                r#"{"detail":"both ids are held","s":"ok","seq":2}"#,
            ]
        );
    })
    .await;
}
