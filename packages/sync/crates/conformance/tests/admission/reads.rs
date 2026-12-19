use std::collections::BTreeSet;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, RecordId, ScopeKey, ScopePlace, ScopeRef, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::errors::RuleError;
use sync_server::ports::call::{Built, InOrder, Initial, IntentBuilder};
use sync_server::ports::product::{
    Binding, Change, CommandCall, CommandOutcome, Commands, Declared, Discovery, Effects,
    IntentView, Locked, Origin, OwnScope, ReadScope, ResolvedPart, RevisionsKept, Rules,
    ServerDelta,
};
use sync_server::runtimes::InlineRuntime;

use crate::watched::Watch;
use crate::{ProbeEngine, finished};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AskedAt {
    Replay,
    Declare,
    Run,
    DeclaredRun,
    DeclaresRun,
    UndeclaredRun,
    OverlaysRun,
    DeclaredCheck,
}

// A scope as its proof opens it: its alive rows, and its head's seq.
async fn read<T, L: Locked<T>>(scope: &ReadScope<L>, locked: &mut L) -> Result<Json, RuleError> {
    let rows = locked.find_alive_rows(scope).await?;
    let seq = locked.head(scope).map(|head| head.seq().get());

    let read = format!("{} rows at {seq:?}", rows.len());
    Ok(Json::String(read.into()))
}

// A product that asks for one tree at one step, and answers what its command read last.
#[derive(Clone)]
struct Asking {
    at: AskedAt,
    tree: TreeId,
}

impl ResolvedPart for Asking {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T: Send> Commands<T> for Asking {
    type Replay = ();

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        _own: &mut O,
    ) -> Result<Option<()>, RuleError> {
        Ok((self.at == AskedAt::Replay).then_some(()))
    }

    async fn declare<D: Discovery<T>>(
        &self,
        call: &CommandCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        match self.at {
            AskedAt::Replay | AskedAt::Run | AskedAt::UndeclaredRun | AskedAt::DeclaredCheck => {
                Ok(Declared::default())
            }
            AskedAt::Declare => {
                discovery.readable(&self.tree)?;
                Ok(Declared::default())
            }
            AskedAt::DeclaredRun | AskedAt::DeclaresRun => {
                let tree = ScopeKey::tree(&self.tree);
                Ok(Declared::new(BTreeSet::from([tree])))
            }
            AskedAt::OverlaysRun => {
                let overlay = ScopeKey::named(&ScopePlace::Overlay {
                    account: call.intent().caller().clone(),
                    tree: self.tree.clone(),
                });
                Ok(Declared::new(BTreeSet::from([overlay])))
            }
        }
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _replay: (),
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let tree = locked.readable(&self.tree)?;
        let read = read(&tree, locked).await?;
        Ok(CommandOutcome::new(Effects::new(), Vec::new(), Some(read)))
    }

    async fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        if self.at == AskedAt::DeclaresRun {
            let own_scope = locked.own_scope();
            let declared_tree = ScopeKey::tree(&self.tree);
            let undeclared_overlay = ScopeKey::named(&ScopePlace::Overlay {
                account: call.intent().caller().clone(),
                tree: self.tree.clone(),
            });

            let scopes = [own_scope.key(), &declared_tree, &undeclared_overlay];
            let answers = scopes.map(|scope| Json::Bool(locked.declares(scope)));
            let detail = Json::Array(Box::new(answers));
            return Ok(CommandOutcome::new(
                Effects::new(),
                Vec::new(),
                Some(detail),
            ));
        }

        let tree = match self.at {
            AskedAt::Replay => unreachable!("a replay is answered, never run"),
            AskedAt::DeclaresRun => unreachable!("what is declared is its whole answer"),
            AskedAt::Declare | AskedAt::DeclaredCheck => locked.own_scope(),
            AskedAt::Run | AskedAt::OverlaysRun => locked.readable(&self.tree)?,
            AskedAt::DeclaredRun | AskedAt::UndeclaredRun => {
                locked.declared(&ScopeKey::tree(&self.tree))?
            }
        };
        let read = read(&tree, locked).await?;
        Ok(CommandOutcome::new(Effects::new(), Vec::new(), Some(read)))
    }
}

impl<T: Send> Rules<T> for Asking {
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        if self.at != AskedAt::DeclaredCheck {
            return Ok(Declared::default());
        }

        let tree = ScopeKey::tree(&self.tree);
        Ok(Declared::new(BTreeSet::from([tree])))
    }

    async fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        _joined: &[Change],
        locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        if self.at == AskedAt::DeclaredCheck {
            let tree = locked.declared(&ScopeKey::tree(&self.tree))?;
            read(&tree, locked).await?;
        }
        Ok(Effects::new())
    }
}

// A builder that names trees, and answers what it read in the one it asks for.
#[derive(Clone)]
struct AskingBuilder {
    scope: ScopeRef,
    named: Vec<TreeId>,
    tree: TreeId,
}

impl<T> IntentBuilder<T> for AskingBuilder {
    fn initial(&self) -> Initial<'_> {
        Initial::Scope {
            scope: &self.scope,
            trees: &self.named,
            own: &[],
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        let tree = locked.readable(&self.tree)?;
        let read = read(&tree, locked).await?;
        Ok(Built::Nothing { detail: Some(read) })
    }
}

// A builder in its scope that answers the ids of the rows whose field names one of the ids, or the fault the read is.
#[derive(Clone)]
struct ByRefBuilder {
    scope: ScopeRef,
    type_decl: Arc<TypeDecl>,
    field: &'static str,
    ids: Vec<RecordId>,
}

impl<T> IntentBuilder<T> for ByRefBuilder {
    fn initial(&self) -> Initial<'_> {
        Initial::Scope {
            scope: &self.scope,
            trees: &[],
            own: &[],
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        let Some(field) = self.type_decl.field(self.field) else {
            unreachable!("the builder asks by a field of its type");
        };
        let scope = locked.own_scope();

        let detail = match locked.find_by_ref(&scope, field, &self.ids).await {
            Ok(rows) => {
                let ids: Vec<&str> = rows.iter().map(|row| row.id().canonical().as_str()).collect();
                ids.join(" ")
            }
            Err(fault) => fault.to_string(),
        };
        Ok(Built::Nothing {
            detail: Some(Json::String(detail.into())),
        })
    }
}

// Jane's private, dead and open trees 1 to 3 and John's tree 4, each a meta and a tag, with his overlays of two.
pub(crate) fn four_trees() -> String {
    let zero = "0".repeat(64);
    let head = |id: &str, owner: &str, state: &str| {
        format!(
            r#""tree:{id}": {{"kind": "tree", "owner": "{owner}", {state}, "seq": 2, "counters": {{}}, "digest": "{zero}",
                "governedBy": "acct:{owner}/probe#board#{id}"}}"#
        )
    };
    let board = |id: &str, life: &str| {
        format!(
            r#"{{"t": "board", "id": "{id}", "life": ["{life}", "1000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
                "seq": 1, "rc": 1000, "ru": 1000}}"#
        )
    };
    let rows = |id: &str, visibility: &str| {
        format!(
            r#""tree:{id}": [
                {{"t": "meta", "id": "meta", "f": {{"visibility": ["{visibility}", "1000:0:srv"]}}, "seq": 1, "rc": 1000, "ru": 1000}},
                {{"t": "tag", "id": "oak", "life": ["alive", "1000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
                  "f": {{"label": ["Oak", "1000:0:r_bbbbbbbbbbbb"]}}, "seq": 2, "rc": 1000, "ru": 1000}}]"#
        )
    };
    let overlay = |id: &str| {
        format!(
            r#""acct:John Doe/overlay/{id}": {{"kind": "overlay", "owner": "John Doe", "state": "alive", "seq": 1,
                "counters": {{}}, "digest": "{zero}", "governedBy": "tree:{id}"}}"#
        )
    };
    let product = |owner: &str| {
        format!(
            r#""acct:{owner}/probe": {{"kind": "product", "owner": "{owner}", "state": "alive", "seq": 1, "counters": {{}},
                "digest": "{zero}"}}"#
        )
    };

    let heads = [
        product("Jane Doe"),
        product("John Doe"),
        head("b_00000001", "Jane Doe", r#""state": "alive""#),
        head(
            "b_00000002",
            "Jane Doe",
            r#""state": "dead", "deadAt": 3000"#,
        ),
        head("b_00000003", "Jane Doe", r#""state": "alive""#),
        head("b_00000004", "John Doe", r#""state": "alive""#),
        overlay("b_00000003"),
        overlay("b_00000004"),
    ];
    let janes_boards = [
        board("b_00000001", "alive"),
        board("b_00000002", "dead"),
        board("b_00000003", "alive"),
    ];
    let trees = [
        rows("b_00000001", "private"),
        rows("b_00000002", "public"),
        rows("b_00000003", "public"),
        rows("b_00000004", "private"),
    ];
    format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 0, "counter": 0}},
            "accounts": {{"Jane Doe": {{"name": "Jane Doe"}}, "John Doe": {{"name": "John Doe"}}}},
            "scopes": {{{}}},
            "rows": {{"acct:Jane Doe/probe": [{}], "acct:John Doe/probe": [{}], {}}}}}"#,
        heads.join(", "),
        janes_boards.join(", "),
        board("b_00000004", "alive"),
        trees.join(", "),
    )
}

// What John's copy of the tree `named` answers while the product asks for `tree` at a step.
fn asked(at: AskedAt, named: &str, tree: &str) -> String {
    let binding = ProbeBinding::new().unwrap();
    let registry = Arc::clone(binding.registry());
    let asking = Asking {
        at,
        tree: TreeId::new(tree).unwrap(),
    };
    let binding = Binding::new(
        Arc::clone(&registry),
        asking.clone(),
        asking,
        ProbeInverses::new(&registry).unwrap(),
        ProbeElsewhere::new(),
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

    let copy = format!(
        r#"{{"scope": "self/probe", "cmd": {{"name": "probe.copy", "args": {{"src": "{named}", "dst": "b_0000000a"}}}}}}"#
    );
    let copy = Json::parse(copy.as_bytes()).unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let admitted = finished(engine.admit(&john, &Origin::Server { request: None }, &copy));
    match admitted {
        Ok(admitted) => Canonical::new(&admitted.to_json()).as_str().to_string(),
        Err(error) => format!("{error:?}"),
    }
}

// What John's builder in `scope`, naming the trees `named`, answers while it asks for `tree`.
fn built(scope: &str, named: &[&str], tree: &str) -> String {
    let engine = ProbeEngine::new(
        &four_trees(),
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();

    let admits = InOrder::new(AskingBuilder {
        scope: ScopeRef::new(scope).unwrap(),
        named: named.iter().map(|tree| TreeId::new(tree).unwrap()).collect(),
        tree: TreeId::new(tree).unwrap(),
    });
    let john = AccountId::new("John Doe").unwrap();
    let args = Json::parse(b"{}").unwrap();
    let called = finished(engine.engine().call(&john, None, "read", &args, &admits));
    Canonical::new(&called.unwrap().to_json()).as_str().to_string()
}

#[test]
fn a_tree_the_caller_cannot_read_is_not_found_whether_private_dead_or_absent_wherever_a_product_asks_for_it()
 {
    let trees = [
        "b_00000001",
        "b_00000002",
        "b_00000009",
        "b_00000003",
        "b_00000004",
    ];

    let at_replay = trees.map(|tree| asked(AskedAt::Replay, tree, tree));
    let at_declare = trees.map(|tree| asked(AskedAt::Declare, tree, tree));
    let at_run = trees.map(|tree| asked(AskedAt::Run, tree, tree));
    let at_declared_run = trees.map(|tree| asked(AskedAt::DeclaredRun, tree, tree));
    let at_overlays_run = trees.map(|tree| asked(AskedAt::OverlaysRun, "b_0000000b", tree));
    let at_declared_check = trees.map(|tree| asked(AskedAt::DeclaredCheck, "b_0000000b", tree));
    let in_a_builder = trees.map(|tree| built("self/probe", &[tree], tree));
    let in_an_overlays_builder =
        trees.map(|tree| built(&format!("self/overlay/{tree}"), &[], tree));

    let not_found = r#"{"code":"not-found","s":"refused"}"#;
    let forbidden = r#"{"code":"forbidden","s":"refused"}"#;
    let one_row = r#"{"detail":"1 rows at Some(1)","s":"ok","seq":1,"write":[]}"#;
    let two_rows = r#"{"detail":"2 rows at Some(2)","s":"ok","seq":1,"write":[]}"#;
    let two_rows_built = r#"{"detail":"2 rows at Some(2)","s":"ok","seq":1}"#;
    assert_eq!(
        at_replay,
        [not_found, not_found, not_found, two_rows, two_rows]
    );
    assert_eq!(
        at_declare,
        [not_found, not_found, not_found, one_row, one_row]
    );
    assert_eq!(
        at_run,
        [not_found, not_found, not_found, two_rows, two_rows]
    );
    assert_eq!(
        at_declared_run,
        [not_found, not_found, not_found, forbidden, two_rows]
    );
    assert_eq!(
        at_overlays_run,
        [not_found, not_found, not_found, two_rows, two_rows]
    );
    assert_eq!(
        at_declared_check,
        [not_found, not_found, not_found, forbidden, one_row]
    );
    assert_eq!(
        in_a_builder,
        [
            not_found,
            not_found,
            not_found,
            two_rows_built,
            two_rows_built
        ]
    );
    assert_eq!(in_an_overlays_builder, in_a_builder);
}

#[test]
fn a_tree_the_intent_names_nowhere_is_the_same_fault_whether_private_dead_absent_open_or_the_callers()
 {
    let trees = [
        "b_00000001",
        "b_00000002",
        "b_00000009",
        "b_00000003",
        "b_00000004",
    ];

    let asked = trees.map(|tree| asked(AskedAt::Run, "b_0000000b", tree));
    let built = trees.map(|tree| built("self/probe", &["b_0000000b"], tree));

    let internal = r#"{"code":"internal","s":"refused"}"#;
    assert_eq!(asked, [internal; 5]);
    assert_eq!(built, [internal; 5]);
}

#[test]
fn a_tree_the_intent_names_and_nobody_declared_is_not_read_as_a_declared_one() {
    let trees = [
        "b_00000001",
        "b_00000002",
        "b_00000009",
        "b_00000003",
        "b_00000004",
    ];

    let asked = trees.map(|tree| asked(AskedAt::UndeclaredRun, tree, tree));

    assert_eq!(asked, [r#"{"code":"internal","s":"refused"}"#; 5]);
}

#[test]
fn a_run_is_told_its_own_scope_and_its_discoverys_are_declared_and_one_nobody_declared_is_not() {
    let asked = asked(AskedAt::DeclaresRun, "b_00000004", "b_00000004");

    assert_eq!(
        asked,
        r#"{"detail":[true,true,false],"s":"ok","seq":1,"write":[]}"#
    );
}

#[test]
fn a_read_by_ref_answers_in_one_store_read_the_alive_rows_naming_the_ids_and_any_other_field_is_a_fault_before_any()
 {
    let zero = "0".repeat(64);
    let mark = |tag: &str, board: &str| {
        format!(
            r#"{{"t": "mark", "id": "{tag}", "f": {{"opens": ["{board}", "1000:0:r_bbbbbbbbbbbb"]}}, "seq": 1, "rc": 1000,
                "ru": 1000}}"#
        )
    };
    let marks = [
        mark("oak", "b_00000001"),
        mark("elm", "b_00000002"),
        mark("ash", "b_00000001"),
    ];
    let state = format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 0, "counter": 0}}, "accounts": {{"John Doe": {{"name": "John Doe"}}}},
            "scopes": {{
                "acct:John Doe/probe": {{"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1,
                    "counters": {{}}, "digest": "{zero}"}},
                "tree:b_00000004": {{"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {{}},
                    "digest": "{zero}", "governedBy": "acct:John Doe/probe#board#b_00000004"}},
                "acct:John Doe/overlay/b_00000004": {{"kind": "overlay", "owner": "John Doe", "state": "alive",
                    "seq": 1, "counters": {{}}, "digest": "{zero}", "governedBy": "tree:b_00000004"}}}},
            "rows": {{
                "acct:John Doe/probe": [{{"t": "board", "id": "b_00000004", "life": ["alive", "1000:0:r_bbbbbbbbbbbb"],
                    "born": "1000:0:r_bbbbbbbbbbbb", "seq": 1, "rc": 1000, "ru": 1000}}],
                "acct:John Doe/overlay/b_00000004": [{}]}}}}"#,
        marks.join(", ")
    );
    let probe = String::from_utf8(ProbeBinding::REGISTRY.to_vec()).unwrap();
    let memo = r#""memo": { "kind": "text", "writer": "client", "unit": "bytes", "max": 40 }"#;
    let memo_ref = r#""memo": { "kind": "text", "writer": "client", "ref": "board", "unit": "bytes", "max": 40 }"#;
    let document = probe.replacen(memo, memo_ref, 1);
    assert_ne!(
        document, probe,
        "the probe's marks hold a memo as read here"
    );
    let registry = Arc::new(Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap());
    let binding = Binding::new(
        Arc::clone(&registry),
        ProbeRules::new(&registry).unwrap(),
        ProbeCommands::new(&registry).unwrap(),
        ProbeInverses::new(&registry).unwrap(),
        ProbeElsewhere::new(),
        ProbeProjection::new(&registry).unwrap(),
        ProbeBinding::REVISIONS_KEPT,
    )
    .unwrap();
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        &state,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        binding,
        InlineRuntime::new(),
    )
    .unwrap();
    let second_load = Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap();
    let other_registry = Arc::clone(ProbeBinding::new().unwrap().registry());

    let john = AccountId::new("John Doe").unwrap();
    let first_board = RecordId::new(&Json::String("b_00000001".into())).unwrap();
    let read = |type_decl: &Arc<TypeDecl>, field: &'static str| {
        let admits = InOrder::new(ByRefBuilder {
            scope: ScopeRef::new("self/overlay/b_00000004").unwrap(),
            type_decl: Arc::clone(type_decl),
            field,
            ids: vec![first_board.clone()],
        });
        let args = Json::parse(b"{}").unwrap();

        watch.clear();
        let called = finished(engine.engine().call(&john, None, "read", &args, &admits));
        let answer = Canonical::new(&called.unwrap().to_json()).as_str().to_string();
        let reads_by_ref = watch.calls().iter().filter(|call| **call == "rows.find_by_ref").count();
        format!("{reads_by_ref} reads by ref: {answer}")
    };

    let by_opens = read(registry.type_decl("mark").unwrap(), "opens");
    let by_run = read(registry.type_decl("lap").unwrap(), "runId");
    let by_title = read(registry.type_decl("card").unwrap(), "title");
    let by_memo = read(registry.type_decl("mark").unwrap(), "memo");
    let by_second_loads_opens = read(second_load.type_decl("mark").unwrap(), "opens");
    let by_other_registrys_opens = read(other_registry.type_decl("mark").unwrap(), "opens");

    let foreign = format!(
        r#"0 reads by ref: {{"detail":"a product's rule or command stopped: fault: the product asked for rows by their opens, a field of the registry {}, which is not the store's registry {}","s":"ok","seq":1}}"#,
        other_registry.fingerprint(),
        registry.fingerprint()
    );
    assert_eq!(
        [
            by_opens,
            by_run,
            by_title,
            by_memo,
            by_second_loads_opens,
            by_other_registrys_opens
        ],
        [
            r#"1 reads by ref: {"detail":"\"ash\" \"oak\"","s":"ok","seq":1}"#,
            r#"0 reads by ref: {"detail":"a product's rule or command stopped: fault: the product asked for lap rows by their runId, their parent, which a read of children answers","s":"ok","seq":1}"#,
            r#"0 reads by ref: {"detail":"a product's rule or command stopped: fault: the product asked for card rows by their title, which declares no `ref`","s":"ok","seq":1}"#,
            r#"0 reads by ref: {"detail":"a product's rule or command stopped: fault: the product asked for mark rows by their memo, a text field, whose `ref` holds no id: only an lww, fww or const one does","s":"ok","seq":1}"#,
            r#"1 reads by ref: {"detail":"\"ash\" \"oak\"","s":"ok","seq":1}"#,
            &foreign,
        ]
    );
}
