use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use sqlx::postgres::PgPoolOptions;
use sync_core::clock::EpochMs;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{AccountId, RecordKey, ScopeKey, ScopeRef, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::row::Row;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_probe::tables::ProbeTables;
use sync_server::errors::{AdmitError, FaultCause, FaultCount, RuleError, StoreFault};
use sync_server::ports::inverse::{InverseCall, Inverses, Undo};
use sync_server::ports::product::{
    Binding, Change, CommandCall, CommandOutcome, Commands, Declared, Discovery, Effects,
    Elsewhere, IntentView, Locked, Origin, Projection, Replay, RevisionsKept, Rules, ServerDelta,
};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::Store;
use sync_server::runtimes::InlineRuntime;

use crate::commands::let_go_at_a_lock_wait;
use crate::database::with_database;
use crate::strangers::johns_phone;
use crate::watched::{Watch, WatchedProductStorage};
use crate::{ProbeEngine, Unanswered};

// A product whose rules' discovery reads the caller's own rows of some types and the heads of some trees, notes what
// it found, and declares the trees it found alive; and whose command's run answers every tag of its tree.
#[derive(Clone)]
struct Discovering {
    types: Vec<Arc<TypeDecl>>,
    trees: Vec<TreeId>,
    tag: Arc<TypeDecl>,
    notes: Arc<Mutex<Vec<String>>>,
}

impl Discovering {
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
    async fn find_replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> Result<Option<Replay>, RuleError> {
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let tree = locked.own_scope();
        let tags = locked.find_rows(&tree, self.tag.id()).await?;

        let tags: Vec<String> = tags.iter().map(|tag| Self::noted(tree.key(), tag)).collect();
        let detail = Json::String(tags.join(", ").into());
        Ok(CommandOutcome::new(
            Effects::new(),
            Vec::new(),
            Some(detail),
        ))
    }
}

// A product whose rules' discovery declares the caller's scope of the product and the tree of each alive board in
// it, as roadmap's reach declares the subtrees it repaints, and whose check reads the boards there once that scope
// is locked.
struct Reaching {
    board: Arc<TypeDecl>,
    notes: Arc<Mutex<Vec<String>>>,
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
        let boards = locked.find_rows(&product, self.board.id()).await?;

        let notes = boards
            .iter()
            .map(|board| format!("checked {}", Discovering::noted(product.key(), board)));
        self.notes.lock().unwrap().extend(notes);
        Ok(Effects::new())
    }
}

// John's boards 1 and 2 and dead board 3, each with its tree and his overlay of it, holding a mark; his board 5, whose
// tree stands while his overlay of it is closed, holding a mark still; Jane's open board 4, with John's overlay of it
// and hers of John's tree 1, each holding a mark too. John's tree 1 holds a live and a dead tag.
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
            r#"[{{"t": "mark", "id": "{tag}", "f": {{"opens": ["{opens}", "1000:0:r_bbbbbbbbbbbb"]}}, "seq": 1, "rc": 1000,
                "ru": 1000}}]"#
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
        format!(r#""tree:b_00000003": [{}]"#, meta("private")),
        format!(r#""tree:b_00000004": [{}]"#, meta("public")),
        format!(r#""tree:b_00000005": [{}]"#, meta("private")),
        format!(
            r#""acct:John Doe/overlay/b_00000001": {}"#,
            mark("oak", "b_00000002")
        ),
        format!(
            r#""acct:John Doe/overlay/b_00000002": {}"#,
            mark("fir", "b_00000003")
        ),
        format!(
            r#""acct:John Doe/overlay/b_00000003": {}"#,
            mark("ash", "b_00000001")
        ),
        format!(
            r#""acct:John Doe/overlay/b_00000004": {}"#,
            mark("yew", "b_00000001")
        ),
        format!(
            r#""acct:John Doe/overlay/b_00000005": {}"#,
            mark("pine", "b_00000001")
        ),
        format!(
            r#""acct:Jane Doe/overlay/b_00000001": {}"#,
            mark("oak", "b_00000004")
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

// The product reading the caller's own rows of these types and the heads of trees 1, 2, 3, Jane's 4 and absent 9.
fn discovering(
    types: &[&str],
) -> Binding<Discovering, Discovering, ProbeInverses, ProbeElsewhere, ProbeProjection> {
    let binding = ProbeBinding::new().unwrap();
    let registry = Arc::clone(binding.registry());
    let trees = [
        "b_00000001",
        "b_00000002",
        "b_00000003",
        "b_00000004",
        "b_00000009",
    ];
    let discovering = Discovering {
        types: types.iter().map(|name| Arc::clone(registry.type_decl(name).unwrap())).collect(),
        trees: trees.iter().map(|tree| TreeId::new(tree).unwrap()).collect(),
        tag: Arc::clone(registry.type_decl("tag").unwrap()),
        notes: Arc::new(Mutex::new(Vec::new())),
    };

    Binding::new(
        Arc::clone(&registry),
        discovering.clone(),
        discovering,
        ProbeInverses::new(&registry).unwrap(),
        ProbeElsewhere::new(),
        ProbeProjection::new(&registry).unwrap(),
        RevisionsKept::Latest(1),
    )
}

// John's card in his scope and his tag adopted in his tree 1: what discovery noted and the rows calls it made for the
// card, and each answer.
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
    let calls = watch.calls().into_iter().filter(|call| call.starts_with("rows.find_")).collect();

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
fn discovery_reads_the_callers_own_boards_the_marks_of_his_trees_and_his_trees_and_a_run_every_tag_dead_or_alive()
 {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        &johns_and_janes_boards(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        discovering(&["board", "mark"]),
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
            r#"acct:John Doe/overlay/b_00000001 mark "oak" alive"#,
            r#"acct:John Doe/overlay/b_00000002 mark "fir" alive"#,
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
            "rows.find_in_overlays"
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
fn discovery_of_a_tree_types_rows_is_a_fault_naming_the_type() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        &johns_and_janes_boards(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        discovering(&["tag"]),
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
            discovering(&["board", "mark"]),
            InlineRuntime::new(),
        )
        .unwrap();
        let in_postgres_watch = Arc::new(Watch::default());
        let in_postgres = ProbeEngine::in_postgres(
            options,
            &state,
            now,
            &in_postgres_watch,
            discovering(&["board", "mark"]),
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
}

// Two servers share no gate: John's account lock, which his card holds from its BEGIN to its commit, holds his mark
// off on the second one until the marks his card's discovery read stand no more in its way.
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
            discovering(&["mark"]),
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
            let (marked, ()) = tokio::join!(marked, let_go_at_a_lock_wait(&pool, held));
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
                r#"acct:John Doe/overlay/b_00000001 mark "oak" alive"#,
                r#"acct:John Doe/overlay/b_00000002 mark "fir" alive"#,
                "tree:b_00000001 alive",
                "tree:b_00000002 alive",
                "tree:b_00000003 dead",
            ]
        );
        assert_eq!(
            stored,
            [
                r#"acct:John Doe/overlay/b_00000001 "oak""#,
                r#"acct:John Doe/overlay/b_00000002 "ash""#,
                r#"acct:John Doe/overlay/b_00000002 "fir""#,
                r#"acct:John Doe/overlay/b_00000004 "yew""#,
            ]
        );
    })
    .await;
}

// Two servers share no gate: John's account lock, which his retitling holds from its BEGIN, holds off a board planted
// on the second one between his discovery of his boards and the lock of his scope, so his check reads what it declared.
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
            let (planted, ()) = tokio::join!(planted, let_go_at_a_lock_wait(&pool, held));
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

// The probe's inverses, but an unbranch declares the trees it names only where they stand, as roadmap's Undo of a
// subtree declares the trees its input names.
struct Standing {
    inverses: ProbeInverses,
}

impl<T: ProbeTables> Inverses<T> for Standing {
    async fn declare<D: Discovery<T>>(
        &self,
        call: &InverseCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let named = self.inverses.declare(call, discovery).await?;

        let trees = named.scopes().iter().filter_map(|scope| scope.place().tree().cloned());
        Ok(Declared::default().with_standing_trees(trees.collect()))
    }

    fn proves(&self, call: &InverseCall<'_>) -> bool {
        Inverses::<T>::proves(&self.inverses, call)
    }

    async fn undo<L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        self.inverses.undo(call, locked).await
    }
}

// The probe, its unbranch declaring the trees it names where they stand.
fn standing() -> Binding<ProbeRules, ProbeCommands, Standing, ProbeElsewhere, ProbeProjection> {
    let binding = ProbeBinding::new().unwrap();
    let registry = Arc::clone(binding.registry());

    Binding::new(
        Arc::clone(&registry),
        ProbeRules::new(&registry).unwrap(),
        ProbeCommands::new(&registry).unwrap(),
        Standing {
            inverses: ProbeInverses::new(&registry).unwrap(),
        },
        ProbeElsewhere::new(),
        ProbeProjection::new(&registry).unwrap(),
        RevisionsKept::Latest(1),
    )
}

// John's board 1 and boards 2, 5 and 6 that branches of it made, each with its tree; Jane's private board 3 and open
// board 4, each with hers.
fn branched_boards() -> String {
    let zero = "0".repeat(64);
    let head = |id: &str, owner: &str, seq: u64| {
        format!(
            r#""tree:{id}": {{"kind": "tree", "owner": "{owner}", "state": "alive", "seq": {seq}, "counters": {{}},
                "digest": "{zero}", "governedBy": "acct:{owner}/probe#board#{id}"}}"#
        )
    };
    let product = |owner: &str, seq: u64| {
        format!(
            r#""acct:{owner}/probe": {{"kind": "product", "owner": "{owner}", "state": "alive", "seq": {seq},
                "counters": {{}}, "digest": "{zero}"}}"#
        )
    };
    let board = |id: &str, stamp: &str, seq: u64| {
        format!(
            r#"{{"t": "board", "id": "{id}", "life": ["alive", "{stamp}"], "born": "{stamp}", "seq": {seq},
                "rc": 1000, "ru": 1000}}"#
        )
    };
    let meta = |id: &str, visibility: &str| {
        format!(
            r#""tree:{id}": [{{"t": "meta", "id": "meta", "f": {{"title": ["Plan", "5000:0:srv"],
                "visibility": ["{visibility}", "1000:0:srv"]}}, "seq": 1, "rc": 1000, "ru": 1000}}]"#
        )
    };

    let heads = [
        product("John Doe", 4),
        product("Jane Doe", 2),
        head("b_00000001", "John Doe", 2),
        head("b_00000002", "John Doe", 1),
        head("b_00000005", "John Doe", 1),
        head("b_00000006", "John Doe", 1),
        head("b_00000003", "Jane Doe", 2),
        head("b_00000004", "Jane Doe", 2),
    ];
    let johns_boards = [
        board("b_00000001", "1000:0:r_bbbbbbbbbbbb", 1),
        board("b_00000002", "5000:0:srv", 2),
        board("b_00000005", "5000:0:srv", 3),
        board("b_00000006", "5000:0:srv", 4),
    ];
    let janes_boards = [
        board("b_00000003", "1000:0:r_bbbbbbbbbbbb", 1),
        board("b_00000004", "1000:0:r_bbbbbbbbbbbb", 2),
    ];
    let trees = [
        meta("b_00000001", "private"),
        meta("b_00000002", "private"),
        meta("b_00000005", "private"),
        meta("b_00000006", "private"),
        meta("b_00000003", "private"),
        meta("b_00000004", "public"),
    ];
    format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 0, "counter": 0}},
            "accounts": {{"Jane Doe": {{"name": "Jane Doe"}}, "John Doe": {{"name": "John Doe"}}}},
            "scopes": {{{}}},
            "rows": {{"acct:John Doe/probe": [{}], "acct:Jane Doe/probe": [{}], {}}}}}"#,
        heads.join(", "),
        johns_boards.join(", "),
        janes_boards.join(", "),
        trees.join(", "),
    )
}

// John's undo of the branch that made `child` under `parent`, an absent tree, Jane's private one, her open one and his
// own: each answer whole.
async fn unbranched<S, R, C, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, Standing, E, P, Rt>,
) -> Vec<String>
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    Standing: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let john = AccountId::new("John Doe").unwrap();
    let server = Origin::Server { request: None };
    let unbranch = |parent: &str, child: &str, row_seq: u64| {
        let intent = format!(
            r#"{{"scope": "self/probe", "cmd": {{"name": "probe.unbranch", "args": {{
                "input": {{"parent": "{parent}", "child": "{child}", "title": "Root"}},
                "evidence": {{"expectedEpoch": "ep-1", "ownedFields": [],
                    "unchangedCreatedRecords": [{{"record": {{"scope": "self/probe", "t": "board", "id": "{child}"}},
                        "rowSeq": {row_seq}, "footprint": [
                            {{"slot": {{"kind": "born"}}, "version": {{"kind": "stamp", "stamp": "5000:0:srv"}}}},
                            {{"slot": {{"kind": "life"}}, "version": {{"kind": "stamp", "stamp": "5000:0:srv"}}}}]}}],
                    "unchangedCreatedScopes": [{{"scope": "tree/{child}", "seq": 1}}]}}}}}}}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };

    let calls = [
        unbranch("b_00000009", "b_00000002", 2),
        unbranch("b_00000003", "b_00000005", 3),
        unbranch("b_00000004", "b_00000006", 4),
        unbranch("b_00000001", "b_00000006", 4),
    ];
    let mut answers = Vec::new();
    for call in &calls {
        let answer = engine.admit(&john, &server, call).await.unwrap().to_json();
        answers.push(Canonical::new(&answer).as_str().to_string());
    }
    answers
}

#[test]
fn a_tree_declared_where_it_stands_is_named_only_where_its_caller_reads_it_and_one_he_only_reads_is_forbidden()
 {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        &branched_boards(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        standing(),
        InlineRuntime::new(),
    )
    .unwrap();

    let answers = crate::finished(unbranched(&engine));

    assert_eq!(
        answers,
        [
            concat!(
                r#"{"detail":{"command":{"inverse":{"outcomes":[{"index":0,"s":"applied"}]}},"windmillKit":{"effects":["#,
                r#"{"beforeSeq":4,"rows":[{"beforeRowSeq":2,"id":"b_00000002","rowSeq":5,"slots":[{"slot":{"kind":"life"},"#,
                r#""version":{"kind":"stamp","stamp":"1000000:0:srv"}}],"t":"board"}],"scope":"self/probe","seq":5},"#,
                r#"{"beforeSeq":1,"rows":[],"scope":"tree/b_00000002","seq":1}],"v":1}},"s":"ok","seq":5,"write":[]}"#,
            ),
            concat!(
                r#"{"detail":{"command":{"inverse":{"outcomes":[{"index":0,"s":"applied"}]}},"windmillKit":{"effects":["#,
                r#"{"beforeSeq":5,"rows":[{"beforeRowSeq":3,"id":"b_00000005","rowSeq":6,"slots":[{"slot":{"kind":"life"},"#,
                r#""version":{"kind":"stamp","stamp":"1000000:1:srv"}}],"t":"board"}],"scope":"self/probe","seq":6},"#,
                r#"{"beforeSeq":1,"rows":[],"scope":"tree/b_00000005","seq":1}],"v":1}},"s":"ok","seq":6,"write":[]}"#,
            ),
            r#"{"code":"forbidden","s":"refused"}"#,
            concat!(
                r#"{"detail":{"command":{"inverse":{"outcomes":[{"index":0,"s":"applied"}]}},"windmillKit":{"effects":["#,
                r#"{"beforeSeq":6,"rows":[{"beforeRowSeq":4,"id":"b_00000006","rowSeq":7,"slots":[{"slot":{"kind":"life"},"#,
                r#""version":{"kind":"stamp","stamp":"1000000:2:srv"}}],"t":"board"}],"scope":"self/probe","seq":7},"#,
                r#"{"beforeSeq":2,"rows":[],"scope":"tree/b_00000001","seq":2},"#,
                r#"{"beforeSeq":1,"rows":[],"scope":"tree/b_00000006","seq":1}],"v":1}},"s":"ok","seq":7,"write":[]}"#,
            ),
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn trees_declared_where_they_stand_answer_in_postgres_as_in_memory() {
    with_database("standing_trees_parity", async |options, _| {
        let now = EpochMs::new(1_000_000).unwrap();
        let state = branched_boards();
        let in_memory_watch = Arc::new(Watch::default());
        let in_memory = ProbeEngine::new(
            &state,
            now,
            &in_memory_watch,
            standing(),
            InlineRuntime::new(),
        )
        .unwrap();
        let in_postgres_watch = Arc::new(Watch::default());
        let in_postgres = ProbeEngine::in_postgres(
            options,
            &state,
            now,
            &in_postgres_watch,
            standing(),
            InlineRuntime::new(),
        );
        let in_postgres = in_postgres.await.unwrap();

        let from_memory = unbranched(&in_memory).await;
        let from_postgres = unbranched(&in_postgres).await;

        assert_eq!(from_postgres, from_memory);
        assert_eq!(
            in_postgres.dumped().await.unwrap(),
            in_memory.dumped().unwrap()
        );
    })
    .await;
}
