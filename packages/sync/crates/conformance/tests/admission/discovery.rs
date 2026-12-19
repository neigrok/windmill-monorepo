use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use sqlx::postgres::PgPoolOptions;
use sync_core::clock::EpochMs;
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::digest::RegistryFingerprint;
use sync_core::errors::{ForeignDeclaration, RefFieldError};
use sync_core::id::{AccountId, RecordId, RecordKey, ScopeKey, ScopeRef, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::row::Row;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::projection::ProbeProjection;
use sync_server::errors::{AdmitError, FaultCause, FaultCount, Panic, RuleError, StoreFault};
use sync_server::ports::inverse::Inverses;
use sync_server::ports::product::{
    Binding, Change, CommandCall, CommandOutcome, Commands, Declared, Discovery, Effects,
    Elsewhere, IntentView, Locked, Origin, OwnScope, Projection, ResolvedPart, RevisionsKept,
    Rules, ServerDelta,
};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::Store;
use sync_server::runtimes::InlineRuntime;

use crate::commands::let_go_at_a_lock_wait;
use crate::database::with_database;
use crate::strangers::johns_phone;
use crate::watched::{Watch, WatchedProductStorage};
use crate::{ProbeEngine, Unanswered};

// A read by ref the product makes: in his overlays of these trees, at these ids.
#[derive(Clone)]
struct RefAsk {
    trees: Vec<TreeId>,
    ids: Vec<RecordId>,
}

impl RefAsk {
    fn new(trees: &[&str], ids: &[&str]) -> Self {
        Self {
            trees: trees.iter().map(|tree| TreeId::new(tree).unwrap()).collect(),
            ids: ids.iter().map(|id| RecordId::named(id)).collect(),
        }
    }
}

// A product noting what its discovery reads of the caller's own, which declares his alive trees; its run answers tags.
#[derive(Clone)]
struct Discovering {
    types: Vec<Arc<TypeDecl>>,
    tree_type: Arc<TypeDecl>,
    tree_ids: BTreeMap<TreeId, BTreeSet<RecordId>>,
    ref_type: Arc<TypeDecl>,
    ref_field: &'static str,
    ref_asks: Vec<RefAsk>,
    trees: Vec<TreeId>,
    tag: Arc<TypeDecl>,
    notes: Arc<Mutex<Vec<String>>>,
}

impl Discovering {
    // Reading these types, the tree type at these ids, marks opening boards 1 and 3 in trees 2 to 5 and 9, and trees.
    fn new(
        registry: &Registry,
        types: &[&str],
        tree_type: &str,
        tree_ids: BTreeMap<TreeId, BTreeSet<RecordId>>,
    ) -> Self {
        let ref_trees = [
            "b_00000002",
            "b_00000003",
            "b_00000004",
            "b_00000005",
            "b_00000009",
        ];
        let ref_ids = ["b_00000001", "b_00000003"];
        let ref_asks = vec![
            RefAsk::new(&[], &ref_ids),
            RefAsk::new(&ref_trees, &[]),
            RefAsk::new(&ref_trees, &ref_ids),
        ];
        let trees = [
            "b_00000001",
            "b_00000002",
            "b_00000003",
            "b_00000004",
            "b_00000009",
        ];

        Self {
            types: types.iter().map(|name| Arc::clone(registry.type_decl(name).unwrap())).collect(),
            tree_type: Arc::clone(registry.type_decl(tree_type).unwrap()),
            tree_ids,
            ref_type: Arc::clone(registry.type_decl("mark").unwrap()),
            ref_field: "opens",
            ref_asks,
            trees: trees.iter().map(|tree| TreeId::new(tree).unwrap()).collect(),
            tag: Arc::clone(registry.type_decl("tag").unwrap()),
            notes: Arc::new(Mutex::new(Vec::new())),
        }
    }

    // Reading rows by this field of this type once, as this ask asks.
    fn with_ref(self, ref_type: &Arc<TypeDecl>, ref_field: &'static str, ref_ask: RefAsk) -> Self {
        Self {
            ref_type: Arc::clone(ref_type),
            ref_field,
            ref_asks: vec![ref_ask],
            ..self
        }
    }

    // A line for a row: its scope, type, id and life.
    fn noted(scope: &ScopeKey, row: &Row) -> String {
        let life = match row.record().is_alive() {
            true => "alive",
            false => "dead",
        };
        let id = row.id().canonical().as_str().to_string();
        format!("{scope} {} {id} {life}", row.type_decl().name())
    }
}

impl ResolvedPart for Discovering {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.tree_type.registry_fingerprint())
    }
}

impl<T: Send> Rules<T> for Discovering {
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let mut notes = Vec::new();
        for type_decl in &self.types {
            let rows = discovery.find_own_rows(type_decl).await?;
            notes.extend(rows.iter().map(|(address, row)| Self::noted(address.scope(), row)));
        }

        let rows = discovery.find_own_tree_rows(&self.tree_type, &self.tree_ids).await?;
        notes.extend(rows.iter().map(|(address, row)| Self::noted(address.scope(), row)));

        let unasked = discovery.find_own_tree_rows(&self.tree_type, &BTreeMap::new()).await?;
        notes.extend(unasked.iter().map(|(address, row)| Self::noted(address.scope(), row)));

        let field = self.ref_type.field(self.ref_field).unwrap();
        for ask in &self.ref_asks {
            let found = discovery.find_own_by_ref(&ask.trees, field, &ask.ids).await?;
            notes.extend(
                found
                    .iter()
                    .map(|(address, row)| format!("by ref {}", Self::noted(address.scope(), row))),
            );
        }

        let trees = discovery.find_own_trees(&self.trees).await?;
        let alive = trees.iter().filter(|tree| tree.is_alive());
        let declared: BTreeSet<ScopeKey> = alive.map(|tree| tree.key().clone()).collect();
        for tree in &trees {
            let state = tree.state().name();
            notes.push(format!("{} {state}", tree.key()));
        }

        self.notes.lock().unwrap().extend(notes);
        Ok(Declared::new(declared))
    }

    async fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        _joined: &[Change],
        _locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        Ok(Effects::new())
    }
}

impl<T: Send> Commands<T> for Discovering {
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
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let tree = locked.own_scope();
        let tags = locked.find_rows(&tree, &self.tag).await?;

        let tags: Vec<String> = tags.iter().map(|tag| Self::noted(tree.key(), tag)).collect();
        let detail = Json::String(tags.join(", ").into());
        Ok(CommandOutcome::new(
            Effects::new(),
            Vec::new(),
            Some(detail),
        ))
    }
}

// Discovery declares the caller's scope and each alive board's tree, as roadmap's reach does; its check reads boards.
struct Reaching {
    board: Arc<TypeDecl>,
    notes: Arc<Mutex<Vec<String>>>,
}

impl ResolvedPart for Reaching {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.board.registry_fingerprint())
    }
}

impl<T: Send> Rules<T> for Reaching {
    async fn declare<D: Discovery<T>>(
        &self,
        intent: &IntentView<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let boards = discovery.find_own_rows(&self.board).await?;

        let product = ScopeKey::new(&ScopeRef::new("self/probe").unwrap(), Some(intent.caller()));
        let mut declared = BTreeSet::from([product.unwrap()]);
        let mut notes = Vec::new();
        for (address, board) in &boards {
            let governing = RecordKey::new(self.board.id(), board.id().clone());
            if board.record().is_alive() {
                declared.extend(governing.governed_tree());
            }
            notes.push(format!(
                "discovered {}",
                Discovering::noted(address.scope(), board)
            ));
        }

        self.notes.lock().unwrap().extend(notes);
        Ok(Declared::new(declared))
    }

    async fn check<L: Locked<T>>(
        &self,
        intent: &IntentView<'_>,
        _joined: &[Change],
        locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        let product = ScopeKey::new(&ScopeRef::new("self/probe").unwrap(), Some(intent.caller()));
        let product = locked.declared(&product.unwrap())?;
        let boards = locked.find_rows(&product, &self.board).await?;

        let notes = boards
            .iter()
            .map(|board| format!("checked {}", Discovering::noted(product.key(), board)));
        self.notes.lock().unwrap().extend(notes);
        Ok(Effects::new())
    }
}

// John's boards 1 to 3 and 5 and Jane's 4, with their trees, their tags and the marks in each overlay the two keep.
fn johns_and_janes_boards() -> String {
    let zero = "0".repeat(64);
    let tree = |id: &str, owner: &str, state: &str| {
        format!(
            r#""tree:{id}": {{"kind": "tree", "owner": "{owner}", {state}, "seq": 3, "counters": {{}}, "digest": "{zero}",
                "governedBy": "acct:{owner}/probe#board#{id}"}}"#
        )
    };
    let overlay = |owner: &str, id: &str, state: &str| {
        format!(
            r#""acct:{owner}/overlay/{id}": {{"kind": "overlay", "owner": "{owner}", {state}, "seq": 1, "counters": {{}},
                "digest": "{zero}", "governedBy": "tree:{id}"}}"#
        )
    };
    let product = |owner: &str| {
        format!(
            r#""acct:{owner}/probe": {{"kind": "product", "owner": "{owner}", "state": "alive", "seq": 1, "counters": {{}},
                "digest": "{zero}"}}"#
        )
    };
    let board = |id: &str, life: &str| {
        format!(
            r#"{{"t": "board", "id": "{id}", "life": ["{life}", "1000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
                "seq": 1, "rc": 1000, "ru": 1000}}"#
        )
    };
    let meta = |visibility: &str| {
        format!(
            r#"{{"t": "meta", "id": "meta", "f": {{"visibility": ["{visibility}", "1000:0:srv"]}}, "seq": 1, "rc": 1000,
                "ru": 1000}}"#
        )
    };
    let mark = |tag: &str, opens: &str| {
        format!(
            r#"{{"t": "mark", "id": "{tag}", "f": {{"opens": ["{opens}", "1000:0:r_bbbbbbbbbbbb"]}}, "seq": 1, "rc": 1000,
                "ru": 1000}}"#
        )
    };
    let tag = |tag: &str, label: &str| {
        format!(
            r#"{{"t": "tag", "id": "{tag}", "life": ["alive", "1000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
                "f": {{"label": ["{label}", "1000:0:r_bbbbbbbbbbbb"]}}, "seq": 2, "rc": 1000, "ru": 1000}}"#
        )
    };
    let tags = r#"{"t": "tag", "id": "oak", "life": ["alive", "1000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
            "f": {"label": ["Oak", "1000:0:r_bbbbbbbbbbbb"]}, "seq": 2, "rc": 1000, "ru": 1000},
        {"t": "tag", "id": "elm", "life": ["dead", "2000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
            "f": {"label": ["Elm", "1000:0:r_bbbbbbbbbbbb"]}, "seq": 3, "rc": 1000, "ru": 2000}"#;

    let dead = r#""state": "dead", "deadAt": 3000"#;
    let alive = r#""state": "alive""#;
    let heads = [
        product("John Doe"),
        product("Jane Doe"),
        tree("b_00000001", "John Doe", alive),
        tree("b_00000002", "John Doe", alive),
        tree("b_00000003", "John Doe", dead),
        tree("b_00000004", "Jane Doe", alive),
        tree("b_00000005", "John Doe", alive),
        overlay("John Doe", "b_00000001", alive),
        overlay("John Doe", "b_00000002", alive),
        overlay("John Doe", "b_00000003", dead),
        overlay("John Doe", "b_00000004", alive),
        overlay("John Doe", "b_00000005", dead),
        overlay("Jane Doe", "b_00000001", alive),
        overlay("Jane Doe", "b_00000004", alive),
    ];
    let johns_boards = [
        board("b_00000001", "alive"),
        board("b_00000002", "alive"),
        board("b_00000003", "dead"),
        board("b_00000005", "alive"),
    ];
    let rows = [
        format!(r#""acct:John Doe/probe": [{}]"#, johns_boards.join(", ")),
        format!(
            r#""acct:Jane Doe/probe": [{}]"#,
            board("b_00000004", "alive")
        ),
        format!(r#""tree:b_00000001": [{}, {tags}]"#, meta("private")),
        format!(r#""tree:b_00000002": [{}]"#, meta("private")),
        // His dead tree 3, Jane's tree 4 and his tree 5 hold a live tag each.
        format!(
            r#""tree:b_00000003": [{}, {}]"#,
            meta("private"),
            tag("oak", "Oak")
        ),
        format!(
            r#""tree:b_00000004": [{}, {}]"#,
            meta("public"),
            tag("oak", "Oak")
        ),
        format!(
            r#""tree:b_00000005": [{}, {}]"#,
            meta("private"),
            tag("pine", "Pine")
        ),
        format!(
            r#""acct:John Doe/overlay/b_00000001": [{}, {}]"#,
            mark("oak", "b_00000002"),
            mark("birch", "b_00000003")
        ),
        format!(
            r#""acct:John Doe/overlay/b_00000002": [{}]"#,
            mark("fir", "b_00000003")
        ),
        format!(
            r#""acct:John Doe/overlay/b_00000003": [{}]"#,
            mark("ash", "b_00000001")
        ),
        format!(
            r#""acct:John Doe/overlay/b_00000004": [{}]"#,
            mark("yew", "b_00000001")
        ),
        format!(
            r#""acct:John Doe/overlay/b_00000005": [{}]"#,
            mark("pine", "b_00000001")
        ),
        format!(
            r#""acct:Jane Doe/overlay/b_00000001": [{}]"#,
            mark("oak", "b_00000004")
        ),
        format!(
            r#""acct:Jane Doe/overlay/b_00000004": [{}]"#,
            mark("elm", "b_00000001")
        ),
    ];
    format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 0, "counter": 0}},
            "accounts": {{"Jane Doe": {{"name": "Jane Doe"}}, "John Doe": {{"name": "John Doe"}}}},
            "scopes": {{{}}}, "rows": {{{}}}}}"#,
        heads.join(", "),
        rows.join(", "),
    )
}

// The ids of tags asked: oak, elm and absent ash in John's tree 1, oak in his dead 3, Jane's 4 and absent 9, pine in 5.
fn asked_tags() -> BTreeMap<TreeId, BTreeSet<RecordId>> {
    let asked = [
        ("b_00000001", ["oak", "elm", "ash"].as_slice()),
        ("b_00000003", ["oak"].as_slice()),
        ("b_00000004", ["oak"].as_slice()),
        ("b_00000005", ["pine"].as_slice()),
        ("b_00000009", ["oak"].as_slice()),
    ];
    let ids = |ids: &[&str]| ids.iter().map(|id| RecordId::named(id)).collect();
    asked.iter().map(|(tree, tags)| (TreeId::new(tree).unwrap(), ids(tags))).collect()
}

// The product reading his rows of these types, the tree type's rows at these ids, and his marks and trees.
fn discovering(
    types: &[&str],
    tree_type: &str,
    tree_ids: BTreeMap<TreeId, BTreeSet<RecordId>>,
) -> Binding<Discovering, Discovering, ProbeInverses, ProbeElsewhere, ProbeProjection> {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let discovering = Discovering::new(&registry, types, tree_type, tree_ids);
    bound(&registry, discovering)
}

// Each port that reads by a declaration, as a rule's discovery may call it.
#[derive(Clone, Copy)]
enum ReadPort {
    Children,
    Stored,
    Rows,
    OwnRows,
    OwnTreeRows,
}

// Rules that read by one declaration at one port before anything else, answering the registry they are told.
struct ReadingBy {
    port: ReadPort,
    declaration: Arc<TypeDecl>,
    registry_fingerprint: RegistryFingerprint,
}

impl ResolvedPart for ReadingBy {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.registry_fingerprint)
    }
}

impl<T: Send> Rules<T> for ReadingBy {
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let own = discovery.own_scope();
        let board = RecordId::named("b_00000001");
        let tree = TreeId::new("b_00000001").unwrap();

        match self.port {
            ReadPort::Children => {
                let parents = [(own, RecordKey::new(self.declaration.id(), board))];
                discovery.find_children(&parents, &self.declaration).await?;
            }
            ReadPort::Stored => {
                discovery.find_stored(&own, &self.declaration, &[board]).await?;
            }
            ReadPort::Rows => {
                discovery.find_rows(&own, &self.declaration).await?;
            }
            ReadPort::OwnRows => {
                discovery.find_own_rows(&self.declaration).await?;
            }
            ReadPort::OwnTreeRows => {
                let ids = BTreeMap::from([(tree, BTreeSet::from([board]))]);
                discovery.find_own_tree_rows(&self.declaration, &ids).await?;
            }
        }
        Ok(Declared::default())
    }

    async fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        _joined: &[Change],
        _locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        Ok(Effects::new())
    }
}

// The product bound over this registry, which the types it reads are of.
fn bound(
    registry: &Arc<Registry>,
    discovering: Discovering,
) -> Binding<Discovering, Discovering, ProbeInverses, ProbeElsewhere, ProbeProjection> {
    Binding::new(
        Arc::clone(registry),
        discovering.clone(),
        discovering,
        ProbeInverses::new(registry).unwrap(),
        ProbeElsewhere::new(),
        ProbeProjection::new(registry).unwrap(),
        RevisionsKept::Latest(1),
    )
    .unwrap()
}

// John's card and tag adopted in his tree 1: what discovery noted, the rows calls for the card, and each answer.
async fn discovered<S, I, E, P, Rt>(
    engine: &ProbeEngine<S, Discovering, Discovering, I, E, P, Rt>,
    watch: &Watch,
) -> (Vec<String>, Vec<&'static str>, Vec<String>)
where
    S: Store,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let john = AccountId::new("John Doe").unwrap();
    let server = Origin::Server { request: None };

    let card = r#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null, "life": ["alive", null],
        "f": {"title": ["Big task", null]}}]}"#;
    watch.clear();
    let carded = engine.admit(&john, &server, &Json::parse(card.as_bytes()).unwrap()).await;
    let calls = watch.calls().into_iter().filter(|call| call.starts_with("rows.find")).collect();

    let notes = engine.engine().binding().rules().notes.lock().unwrap().clone();

    let adopt = r#"{"scope": "tree/b_00000001", "cmd": {"name": "probe.adopt", "args": {"tag": "fir", "label": "Fir"}}}"#;
    let adopted = engine.admit(&john, &server, &Json::parse(adopt.as_bytes()).unwrap()).await;

    let answers = [carded, adopted].map(|admitted| {
        let answer = admitted.unwrap().to_json();
        Canonical::new(&answer).as_str().to_string()
    });
    (notes, calls, answers.into())
}

#[test]
fn discovery_reads_the_callers_own_boards_the_marks_of_his_trees_his_alive_trees_tags_by_id_and_his_trees_and_a_run_every_tag()
 {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        &johns_and_janes_boards(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        discovering(&["board", "mark"], "tag", asked_tags()),
        InlineRuntime::new(),
    )
    .unwrap();

    let (notes, calls, answers) = crate::finished(discovered(&engine, &watch));

    assert_eq!(
        notes,
        [
            r#"acct:John Doe/probe board "b_00000001" alive"#,
            r#"acct:John Doe/probe board "b_00000002" alive"#,
            r#"acct:John Doe/probe board "b_00000003" dead"#,
            r#"acct:John Doe/probe board "b_00000005" alive"#,
            r#"acct:John Doe/overlay/b_00000001 mark "birch" alive"#,
            r#"acct:John Doe/overlay/b_00000001 mark "oak" alive"#,
            r#"acct:John Doe/overlay/b_00000002 mark "fir" alive"#,
            r#"tree:b_00000001 tag "elm" dead"#,
            r#"tree:b_00000001 tag "oak" alive"#,
            r#"tree:b_00000005 tag "pine" alive"#,
            r#"by ref acct:John Doe/overlay/b_00000002 mark "fir" alive"#,
            "tree:b_00000001 alive",
            "tree:b_00000002 alive",
            "tree:b_00000003 dead",
        ]
    );
    assert_eq!(
        calls,
        [
            "rows.find_holders",
            "rows.find_by_type",
            "rows.find_in_overlays",
            "rows.find",
            "rows.find_by_ref_in_overlays"
        ]
    );
    assert_eq!(
        answers,
        [
            r#"{"s":"ok","seq":2}"#,
            r#"{"detail":"tree:b_00000001 tag \"elm\" dead, tree:b_00000001 tag \"oak\" alive","s":"ok","seq":3,"write":[]}"#,
        ]
    );
}

#[test]
fn discovery_of_every_row_of_a_tree_type_is_a_fault_naming_the_type() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        &johns_and_janes_boards(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        discovering(&["tag"], "tag", BTreeMap::new()),
        InlineRuntime::new(),
    )
    .unwrap();

    let john = AccountId::new("John Doe").unwrap();
    let card = r#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
        "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]}"#;
    let carded = crate::finished(engine.admit(
        &john,
        &johns_phone(1),
        &Json::parse(card.as_bytes()).unwrap(),
    ));

    let tag = FaultCause::TreeTypeDiscovered {
        type_name: "tag".into(),
    };
    let faulted = Err(Unanswered::Replica(AdmitError::Faulted {
        fault: StoreFault::Fault(tag),
        count: FaultCount::Counted(1),
    }));
    assert_eq!(carded, faulted);
}

#[test]
fn a_read_by_a_declaration_of_another_registry_shifting_its_ids_is_a_fault_at_every_port_naming_the_type_and_both()
 {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let probe = str::from_utf8(ProbeBinding::REGISTRY).unwrap();
    let almanac = r#"{"type": "almanac", "scope": "product:probe", "identity": "keyed", "idPattern": "^a[0-9]$",
        "life": false, "origins": ["replica"], "fields": {"done": {"kind": "lww", "writer": "client"}}},"#;
    let with_almanac = probe.replacen(r#""types": ["#, &format!(r#""types": [{almanac}"#), 1);
    let other_registry = Registry::load(&Json::parse(with_almanac.as_bytes()).unwrap()).unwrap();
    let others_board = other_registry.type_decl("board").unwrap();
    assert_ne!(
        others_board.id(),
        registry.type_decl("board").unwrap().id(),
        "the almanac shifts the ids of the types after it"
    );

    let john = AccountId::new("John Doe").unwrap();
    let card = r#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
        "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]}"#;
    let card = Json::parse(card.as_bytes()).unwrap();
    let ports = [
        ReadPort::Children,
        ReadPort::Stored,
        ReadPort::Rows,
        ReadPort::OwnRows,
        ReadPort::OwnTreeRows,
    ];
    let carded = ports.map(|port| {
        let reading = ReadingBy {
            port,
            declaration: Arc::clone(others_board),
            registry_fingerprint: registry.fingerprint(),
        };
        let binding = Binding::new(
            Arc::clone(&registry),
            reading,
            ProbeCommands::new(&registry).unwrap(),
            ProbeInverses::new(&registry).unwrap(),
            ProbeElsewhere::new(),
            ProbeProjection::new(&registry).unwrap(),
            RevisionsKept::Latest(1),
        )
        .unwrap();
        let engine = ProbeEngine::new(
            &johns_and_janes_boards(),
            EpochMs::new(1_000_000).unwrap(),
            &Arc::new(Watch::default()),
            binding,
            InlineRuntime::new(),
        )
        .unwrap();
        crate::finished(engine.admit(&john, &johns_phone(1), &card))
    });

    let faulted = || {
        let foreign = ForeignDeclaration::new(
            "board",
            registry.fingerprint(),
            other_registry.fingerprint(),
        );
        Err(Unanswered::Replica(AdmitError::Faulted {
            fault: StoreFault::foreign_read(foreign),
            count: FaultCount::Counted(1),
        }))
    };
    assert_eq!(
        carded,
        [faulted(), faulted(), faulted(), faulted(), faulted()]
    );
}

#[test]
fn discovery_of_rows_in_his_trees_of_a_type_no_tree_holds_faults_naming_it_before_any_read_with_ids_or_none()
 {
    let john = AccountId::new("John Doe").unwrap();
    let card = r#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
        "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]}"#;
    let card = Json::parse(card.as_bytes()).unwrap();

    let asking_watch = Arc::new(Watch::default());
    let asking = ProbeEngine::new(
        &johns_and_janes_boards(),
        EpochMs::new(1_000_000).unwrap(),
        &asking_watch,
        discovering(&[], "mark", asked_tags()),
        InlineRuntime::new(),
    )
    .unwrap();
    asking_watch.clear();
    let asked = crate::finished(asking.admit(&john, &johns_phone(1), &card));
    let asking_calls: Vec<&str> =
        asking_watch.calls().into_iter().filter(|call| call.starts_with("rows.")).collect();

    let unasking_watch = Arc::new(Watch::default());
    let unasking = ProbeEngine::new(
        &johns_and_janes_boards(),
        EpochMs::new(1_000_000).unwrap(),
        &unasking_watch,
        discovering(&[], "mark", BTreeMap::new()),
        InlineRuntime::new(),
    )
    .unwrap();
    unasking_watch.clear();
    let unasked = crate::finished(unasking.admit(&john, &johns_phone(1), &card));
    let unasking_calls: Vec<&str> =
        unasking_watch.calls().into_iter().filter(|call| call.starts_with("rows.")).collect();

    let faulted = || {
        let mark = FaultCause::TreelessTypeDiscovered {
            type_name: "mark".into(),
        };
        Err(Unanswered::Replica(AdmitError::Faulted {
            fault: StoreFault::Fault(mark),
            count: FaultCount::Counted(1),
        }))
    };
    assert_eq!([asked, unasked], [faulted(), faulted()]);
    let before_discovery = ["rows.lock", "rows.lock_ids", "rows.find_holders"];
    assert_eq!(
        [asking_calls, unasking_calls],
        [before_discovery, before_discovery]
    );
}

#[test]
fn discovery_by_a_field_no_read_by_ref_finds_or_of_a_type_no_overlay_holds_faults_naming_it_before_any_read_whatever_it_asks()
 {
    let probe = String::from_utf8(ProbeBinding::REGISTRY.to_vec()).unwrap();
    let title = r#""title": { "kind": "lww", "writer": "client", "unit": "chars", "max": 12, "domain": { "type": "string" } }"#;
    let title_ref = r#""title": { "kind": "lww", "writer": "client", "ref": "board", "unit": "chars", "max": 12, "domain": { "type": "string" } }"#;
    let document = probe.replacen(title, title_ref, 1);
    assert_ne!(
        document, probe,
        "the probe's metas hold a title as read here"
    );
    let registry = Arc::new(Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap());

    let john = AccountId::new("John Doe").unwrap();
    let card = r#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
        "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]}"#;
    let card = Json::parse(card.as_bytes()).unwrap();
    let discovered = |ref_type: &str, ref_field: &'static str, ref_ask: RefAsk| {
        let ref_type = registry.type_decl(ref_type).unwrap();
        let discovering = Discovering::new(&registry, &[], "tag", BTreeMap::new())
            .with_ref(ref_type, ref_field, ref_ask);
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::new(
            &johns_and_janes_boards(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            bound(&registry, discovering),
            InlineRuntime::new(),
        )
        .unwrap();

        watch.clear();
        let carded = crate::finished(engine.admit(&john, &johns_phone(1), &card));
        let calls: Vec<&str> =
            watch.calls().into_iter().filter(|call| call.starts_with("rows.")).collect();
        (carded, calls)
    };

    let trees = ["b_00000002"];
    let ids = ["b_00000001"];
    let by_parent_asked = discovered("lap", "runId", RefAsk::new(&trees, &ids));
    let by_parent_treeless = discovered("lap", "runId", RefAsk::new(&[], &ids));
    let by_parent_idless = discovered("lap", "runId", RefAsk::new(&trees, &[]));
    let by_title_asked = discovered("meta", "title", RefAsk::new(&trees, &ids));
    let by_title_treeless = discovered("meta", "title", RefAsk::new(&[], &ids));
    let by_title_idless = discovered("meta", "title", RefAsk::new(&trees, &[]));

    let faulted = |cause: FaultCause| {
        let answer = Err(Unanswered::Replica(AdmitError::Faulted {
            fault: StoreFault::Fault(cause),
            count: FaultCount::Counted(1),
        }));
        (
            answer,
            vec!["rows.lock", "rows.lock_ids", "rows.find_holders"],
        )
    };
    let parent = || {
        FaultCause::RefField(RefFieldError::Parent {
            type_name: "lap".into(),
            field: "runId".into(),
        })
    };
    let overlayless = || FaultCause::OverlaylessTypeDiscovered {
        type_name: "meta".into(),
        field: "title".into(),
    };
    assert_eq!(
        [
            by_parent_asked,
            by_parent_treeless,
            by_parent_idless,
            by_title_asked,
            by_title_treeless,
            by_title_idless
        ],
        [
            faulted(parent()),
            faulted(parent()),
            faulted(parent()),
            faulted(overlayless()),
            faulted(overlayless()),
            faulted(overlayless())
        ]
    );
}

#[test]
fn discovery_by_ref_answers_none_of_the_rows_a_store_answers_of_another_owners_overlays() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        &johns_and_janes_boards(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        discovering(&[], "tag", BTreeMap::new()),
        InlineRuntime::new(),
    )
    .unwrap();
    watch.answer_as(AccountId::new("Jane Doe").unwrap());

    let (notes, calls, _) = crate::finished(discovered(&engine, &watch));

    // The store answers Jane's mark in her overlay of her tree 4, which opens board 1, and the engine keeps none of it.
    assert_eq!(
        notes,
        [
            "tree:b_00000001 alive",
            "tree:b_00000002 alive",
            "tree:b_00000003 dead"
        ]
    );
    assert_eq!(calls, ["rows.find_holders", "rows.find_by_ref_in_overlays"]);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn discovery_and_a_runs_rows_of_a_type_read_in_postgres_what_they_read_in_memory() {
    with_database("discovery_parity", async |options, _| {
        let now = EpochMs::new(1_000_000).unwrap();
        let state = johns_and_janes_boards();
        let in_memory_watch = Arc::new(Watch::default());
        let in_memory = ProbeEngine::new(
            &state,
            now,
            &in_memory_watch,
            discovering(&["board", "mark"], "tag", asked_tags()),
            InlineRuntime::new(),
        )
        .unwrap();
        let in_postgres_watch = Arc::new(Watch::default());
        let in_postgres = ProbeEngine::in_postgres(
            options,
            &state,
            now,
            &in_postgres_watch,
            discovering(&["board", "mark"], "tag", asked_tags()),
            InlineRuntime::new(),
        );
        let in_postgres = in_postgres.await.unwrap();

        let from_memory = discovered(&in_memory, &in_memory_watch).await;
        let from_postgres = discovered(&in_postgres, &in_postgres_watch).await;

        assert_eq!(from_postgres, from_memory);
        assert_eq!(
            in_postgres.dumped().await.unwrap(),
            in_memory.dumped().unwrap()
        );
    })
    .await;
}

// The probe's commands beside rules that reach the trees of the caller's boards.
fn reaching() -> Binding<Reaching, ProbeCommands, ProbeInverses, ProbeElsewhere, ProbeProjection> {
    let binding = ProbeBinding::new().unwrap();
    let registry = Arc::clone(binding.registry());
    let reaching = Reaching {
        board: Arc::clone(registry.type_decl("board").unwrap()),
        notes: Arc::new(Mutex::new(Vec::new())),
    };

    Binding::new(
        Arc::clone(&registry),
        reaching,
        ProbeCommands::new(&registry).unwrap(),
        ProbeInverses::new(&registry).unwrap(),
        ProbeElsewhere::new(),
        ProbeProjection::new(&registry).unwrap(),
        RevisionsKept::Latest(1),
    )
    .unwrap()
}

// No gate is shared: John's account lock, held by his card from BEGIN to commit, holds his mark off on the second.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_mark_sent_to_a_second_server_waits_for_the_card_whose_discovery_read_his_marks() {
    with_database("discovered_marks_race", async |options, pool| {
        let now = EpochMs::new(1_000_000).unwrap();
        let state = johns_and_janes_boards();
        let first_watch = Arc::new(Watch::default());
        let first = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &first_watch,
            discovering(&["mark"], "tag", asked_tags()),
            InlineRuntime::new(),
        );
        let first = first.await.unwrap();

        let second_watch = Arc::new(Watch::default());
        let second = ProbeEngine::beside(
            options,
            PgPoolOptions::new(),
            now,
            &second_watch,
            ProbeBinding::new().unwrap().into_binding(),
            InlineRuntime::new(),
        );
        let second = second.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let card = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null, "life": ["alive", null],
                "f": {"title": ["Big task", null]}}]}"#,
        )
        .unwrap();
        let ash = Json::parse(
            br#"{"scope": "self/overlay/b_00000002", "d": [{"t": "mark", "id": "ash",
                "f": {"opens": ["b_00000001", "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
        )
        .unwrap();

        let before_commit = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&before_commit).lock_owned().await;
        first_watch.pause("commit", before_commit);
        let carded = first.admit(&john, &Origin::Server { request: None }, &card);
        let marked = async {
            first_watch.reach_pause().await;
            let johns_first = johns_phone(1);
            let marked = second.admit(&john, &johns_first, &ash);
            let (marked, ()) = tokio::join!(marked, let_go_at_a_lock_wait(&pool, &["advisory"], held));
            marked
        };
        let (carded, marked) = tokio::join!(carded, marked);

        let answers = [carded, marked].map(|admitted| {
            let answer = admitted.unwrap().to_json();
            Canonical::new(&answer).as_str().to_string()
        });

        let notes = first.engine().binding().rules().notes.lock().unwrap().clone();
        let stored: Vec<String> = sqlx::query_scalar(
            "select s.key || ' ' || convert_from(r.id, 'UTF8') from sync.rows r
             join sync.scopes s on s.id = r.scope_id
             where r.type = 'mark' and s.owner = 'John Doe' and s.state = 'alive' order by 1",
        )
        .fetch_all(&pool)
        .await
        .unwrap();

        assert_eq!(answers, [r#"{"s":"ok","seq":2}"#; 2]);
        assert_eq!(
            notes,
            [
                r#"acct:John Doe/overlay/b_00000001 mark "birch" alive"#,
            r#"acct:John Doe/overlay/b_00000001 mark "oak" alive"#,
                r#"acct:John Doe/overlay/b_00000002 mark "fir" alive"#,
                r#"tree:b_00000001 tag "elm" dead"#,
                r#"tree:b_00000001 tag "oak" alive"#,
                r#"tree:b_00000005 tag "pine" alive"#,
                r#"by ref acct:John Doe/overlay/b_00000002 mark "fir" alive"#,
                "tree:b_00000001 alive",
                "tree:b_00000002 alive",
                "tree:b_00000003 dead",
            ]
        );
        assert_eq!(
            stored,
            [
                r#"acct:John Doe/overlay/b_00000001 "birch""#,
                r#"acct:John Doe/overlay/b_00000001 "oak""#,
                r#"acct:John Doe/overlay/b_00000002 "ash""#,
                r#"acct:John Doe/overlay/b_00000002 "fir""#,
                r#"acct:John Doe/overlay/b_00000004 "yew""#,
            ]
        );
    })
    .await;
}

// Two servers share no gate: his tag's death in tree 5, which the card never locks, waits for the card's account lock.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_tag_killed_on_a_second_server_waits_for_the_card_whose_discovery_read_it_in_his_tree() {
    with_database("discovered_tags_race", async |options, pool| {
        let now = EpochMs::new(1_000_000).unwrap();
        let state = johns_and_janes_boards();
        let first_watch = Arc::new(Watch::default());
        let first = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &first_watch,
            discovering(&[], "tag", asked_tags()),
            InlineRuntime::new(),
        );
        let first = first.await.unwrap();

        let second_watch = Arc::new(Watch::default());
        let second = ProbeEngine::beside(
            options,
            PgPoolOptions::new(),
            now,
            &second_watch,
            ProbeBinding::new().unwrap().into_binding(),
            InlineRuntime::new(),
        );
        let second = second.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let card = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null, "life": ["alive", null],
                "f": {"title": ["Big task", null]}}]}"#,
        )
        .unwrap();
        let felled = Json::parse(
            br#"{"scope": "tree/b_00000005", "d": [{"t": "tag", "id": "pine", "born": "1000:0:r_bbbbbbbbbbbb",
                "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]}]}"#,
        )
        .unwrap();

        let before_commit = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&before_commit).lock_owned().await;
        first_watch.pause("commit", before_commit);
        let carded = first.admit(&john, &Origin::Server { request: None }, &card);
        let killed = async {
            first_watch.reach_pause().await;
            let johns_first = johns_phone(1);
            let killed = second.admit(&john, &johns_first, &felled);
            let (killed, ()) = tokio::join!(killed, let_go_at_a_lock_wait(&pool, &["advisory"], held));
            killed
        };
        let (carded, killed) = tokio::join!(carded, killed);

        let answers = [carded, killed].map(|admitted| {
            let answer = admitted.unwrap().to_json();
            Canonical::new(&answer).as_str().to_string()
        });

        let notes = first.engine().binding().rules().notes.lock().unwrap().clone();
        let stored: Vec<String> = sqlx::query_scalar(
            "select s.key || ' ' || convert_from(r.id, 'UTF8') || ' ' || r.state::text from sync.rows r
             join sync.scopes s on s.id = r.scope_id
             where r.type = 'tag' and s.owner = 'John Doe' and s.state = 'alive' order by 1",
        )
        .fetch_all(&pool)
        .await
        .unwrap();

        assert_eq!(answers, [r#"{"s":"ok","seq":2}"#, r#"{"s":"ok","seq":4}"#]);
        assert_eq!(
            notes,
            [
                r#"tree:b_00000001 tag "elm" dead"#,
                r#"tree:b_00000001 tag "oak" alive"#,
                r#"tree:b_00000005 tag "pine" alive"#,
                r#"by ref acct:John Doe/overlay/b_00000002 mark "fir" alive"#,
                "tree:b_00000001 alive",
                "tree:b_00000002 alive",
                "tree:b_00000003 dead",
            ]
        );
        assert_eq!(
            stored,
            [
                r#"tree:b_00000001 "elm" dead"#,
                r#"tree:b_00000001 "oak" present"#,
                r#"tree:b_00000005 "pine" dead"#,
            ]
        );
    })
    .await;
}

// No gate is shared: John's account lock, held from BEGIN, keeps a board planted on the second out of his check.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_board_planted_on_a_second_server_waits_for_the_intent_whose_discovery_read_his_boards() {
    with_database("discovered_boards_race", async |options, pool| {
        let now = EpochMs::new(1_000_000).unwrap();
        let state = johns_and_janes_boards();
        let first_watch = Arc::new(Watch::default());
        let first = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &first_watch,
            reaching(),
            InlineRuntime::new(),
        );
        let first = first.await.unwrap();

        let second_watch = Arc::new(Watch::default());
        let second = ProbeEngine::beside(
            options,
            PgPoolOptions::new(),
            now,
            &second_watch,
            ProbeBinding::new().unwrap().into_binding(),
            InlineRuntime::new(),
        );
        let second = second.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let server = Origin::Server { request: None };
        let titled = Json::parse(
            br#"{"scope": "tree/b_00000001", "d": [{"t": "meta", "id": "meta", "f": {"title": ["Plan", null]}}]}"#,
        )
        .unwrap();
        let planted = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "board", "id": "b_00000006", "born": null,
                "life": ["alive", null]}]}"#,
        )
        .unwrap();

        let notes = Arc::clone(&first.engine().binding().rules().notes);
        let before_locks = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&before_locks).lock_owned().await;
        first_watch.pause_after(1, "scopes.lock", before_locks);
        let retitled = first.admit(&john, &server, &titled);
        let planted = async {
            first_watch.reach_pause().await;
            let read_before_locks = notes.lock().unwrap().clone();
            let planted = second.admit(&john, &server, &planted);
            let (planted, ()) = tokio::join!(planted, let_go_at_a_lock_wait(&pool, &["advisory"], held));
            (read_before_locks, planted)
        };
        let (retitled, (read_before_locks, planted)) = tokio::join!(retitled, planted);

        let answers = [retitled, planted].map(|admitted| {
            let answer = admitted.unwrap().to_json();
            Canonical::new(&answer).as_str().to_string()
        });

        let boards: Vec<String> = sqlx::query_scalar(
            "select convert_from(r.id, 'UTF8') from sync.rows r
             join sync.scopes s on s.id = r.scope_id
             where r.type = 'board' and s.key = 'acct:John Doe/probe' order by 1",
        )
        .fetch_all(&pool)
        .await
        .unwrap();

        assert_eq!(answers, [r#"{"s":"ok","seq":4}"#, r#"{"s":"ok","seq":2}"#]);

        let discovered = [
            r#"discovered acct:John Doe/probe board "b_00000001" alive"#,
            r#"discovered acct:John Doe/probe board "b_00000002" alive"#,
            r#"discovered acct:John Doe/probe board "b_00000003" dead"#,
            r#"discovered acct:John Doe/probe board "b_00000005" alive"#,
        ];
        assert_eq!(read_before_locks, discovered);
        assert_eq!(
            notes.lock().unwrap().clone(),
            [
                discovered.as_slice(),
                &[
                    r#"checked acct:John Doe/probe board "b_00000001" alive"#,
                    r#"checked acct:John Doe/probe board "b_00000002" alive"#,
                    r#"checked acct:John Doe/probe board "b_00000003" dead"#,
                    r#"checked acct:John Doe/probe board "b_00000005" alive"#,
                ],
            ]
            .concat()
        );
        assert_eq!(
            boards,
            [
                r#""b_00000001""#,
                r#""b_00000002""#,
                r#""b_00000003""#,
                r#""b_00000005""#,
                r#""b_00000006""#,
            ]
        );
    })
    .await;
}

// Rules that answer the registry of the boards they find, then read each by a field of another registry.
struct ReadingAnothersField {
    board: Arc<TypeDecl>,
    others_parent: FieldDecl,
}

impl ResolvedPart for ReadingAnothersField {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.board.registry_fingerprint())
    }
}

impl<T: Send> Rules<T> for ReadingAnothersField {
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let boards = discovery.find_own_rows(&self.board).await?;
        for board in boards.values() {
            board.record().lattices().register(&self.others_parent);
        }
        Ok(Declared::default())
    }

    async fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        _joined: &[Change],
        _locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        Ok(Effects::new())
    }
}

#[test]
fn a_part_answering_its_registry_falsely_that_reads_a_field_of_another_stops_its_admission_as_a_counted_fault()
 {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let probe = str::from_utf8(ProbeBinding::REGISTRY).unwrap();
    let almanac = r#"{"type": "almanac", "scope": "product:probe", "identity": "keyed", "idPattern": "^a[0-9]$",
        "life": false, "origins": ["replica"], "fields": {"done": {"kind": "lww", "writer": "client"}}},"#;
    let with_almanac = probe.replacen(r#""types": ["#, &format!(r#""types": [{almanac}"#), 1);
    let other_registry = Registry::load(&Json::parse(with_almanac.as_bytes()).unwrap()).unwrap();

    let reading = ReadingAnothersField {
        board: Arc::clone(registry.type_decl("board").unwrap()),
        others_parent: other_registry.type_decl("board").unwrap().field("parent").unwrap().clone(),
    };
    let binding = Binding::new(
        Arc::clone(&registry),
        reading,
        ProbeCommands::new(&registry).unwrap(),
        ProbeInverses::new(&registry).unwrap(),
        ProbeElsewhere::new(),
        ProbeProjection::new(&registry).unwrap(),
        RevisionsKept::Latest(1),
    )
    .unwrap();
    let engine = ProbeEngine::new(
        &johns_and_janes_boards(),
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        binding,
        InlineRuntime::new(),
    )
    .unwrap();

    let john = AccountId::new("John Doe").unwrap();
    let card = r#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
        "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]}"#;
    let card = Json::parse(card.as_bytes()).unwrap();
    let carded = crate::finished(engine.admit(&john, &johns_phone(1), &card));

    let stopped = format!(
        "the field parent read by a declaration of the registry {} on a board record of {}: a product part answered \
         its registry falsely, or its caller holds two registries",
        other_registry.fingerprint(),
        registry.fingerprint()
    );
    let faulted = Err(Unanswered::Replica(AdmitError::Faulted {
        fault: StoreFault::from(Panic::new(&stopped)),
        count: FaultCount::Counted(1),
    }));
    assert_eq!(carded, faulted);
}
