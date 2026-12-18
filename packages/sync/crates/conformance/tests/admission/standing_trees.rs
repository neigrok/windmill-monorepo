use std::sync::Arc;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_probe::tables::ProbeTables;
use sync_server::admission::result::Admitted;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, Inverses, Undo};
use sync_server::ports::product::{
    Binding, Commands, Declared, Discovery, Elsewhere, Locked, Origin, Projection, RevisionsKept,
    Rules,
};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::Store;
use sync_server::runtimes::InlineRuntime;
use tokio::sync::OwnedMutexGuard;

use crate::commands::let_go_at_a_lock_wait;
use crate::database::with_database;
use crate::watched::{Watch, WatchedProductStorage};
use crate::{ProbeEngine, Unanswered};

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

// John's undo of the branch that made `child`, at `row_seq`, under `parent`.
fn unbranch(parent: &str, child: &str, row_seq: u64) -> Json {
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
}

fn canonical(admitted: Result<Admitted, Unanswered>) -> String {
    let answer = admitted.unwrap().to_json();
    Canonical::new(&answer).as_str().to_string()
}

// John's undos of the branches under an absent tree, Jane's private one, her open one and his own: each answer whole,
// and the global ids each locked.
async fn unbranched<S, R, C, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, Standing, E, P, Rt>,
    watch: &Watch,
) -> Vec<(String, usize)>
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
    let calls = [
        unbranch("b_00000009", "b_00000002", 2),
        unbranch("b_00000003", "b_00000005", 3),
        unbranch("b_00000004", "b_00000006", 4),
        unbranch("b_00000001", "b_00000006", 4),
    ];

    let mut answers = Vec::new();
    for call in &calls {
        watch.clear();
        let answer = canonical(engine.admit(&john, &server, call).await);
        let locked_ids = watch.calls().iter().filter(|call| **call == "rows.lock_ids").count();
        answers.push((answer, locked_ids));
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

    let answers = crate::finished(unbranched(&engine, &watch));

    assert_eq!(
        answers,
        [
            (
                concat!(
                    r#"{"detail":{"command":{"inverse":{"outcomes":[{"index":0,"s":"applied"}]}},"windmillKit":{"effects":["#,
                    r#"{"beforeSeq":4,"rows":[{"beforeRowSeq":2,"id":"b_00000002","rowSeq":5,"slots":[{"slot":{"kind":"life"},"#,
                    r#""version":{"kind":"stamp","stamp":"1000000:0:srv"}}],"t":"board"}],"scope":"self/probe","seq":5},"#,
                    r#"{"beforeSeq":1,"rows":[],"scope":"tree/b_00000002","seq":1}],"v":1}},"s":"ok","seq":5,"write":[]}"#,
                )
                .to_string(),
                1
            ),
            (
                concat!(
                    r#"{"detail":{"command":{"inverse":{"outcomes":[{"index":0,"s":"applied"}]}},"windmillKit":{"effects":["#,
                    r#"{"beforeSeq":5,"rows":[{"beforeRowSeq":3,"id":"b_00000005","rowSeq":6,"slots":[{"slot":{"kind":"life"},"#,
                    r#""version":{"kind":"stamp","stamp":"1000000:1:srv"}}],"t":"board"}],"scope":"self/probe","seq":6},"#,
                    r#"{"beforeSeq":1,"rows":[],"scope":"tree/b_00000005","seq":1}],"v":1}},"s":"ok","seq":6,"write":[]}"#,
                )
                .to_string(),
                0
            ),
            (r#"{"code":"forbidden","s":"refused"}"#.to_string(), 0),
            (
                concat!(
                    r#"{"detail":{"command":{"inverse":{"outcomes":[{"index":0,"s":"applied"}]}},"windmillKit":{"effects":["#,
                    r#"{"beforeSeq":6,"rows":[{"beforeRowSeq":4,"id":"b_00000006","rowSeq":7,"slots":[{"slot":{"kind":"life"},"#,
                    r#""version":{"kind":"stamp","stamp":"1000000:2:srv"}}],"t":"board"}],"scope":"self/probe","seq":7},"#,
                    r#"{"beforeSeq":2,"rows":[],"scope":"tree/b_00000001","seq":2},"#,
                    r#"{"beforeSeq":1,"rows":[],"scope":"tree/b_00000006","seq":1}],"v":1}},"s":"ok","seq":7,"write":[]}"#,
                )
                .to_string(),
                0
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
        let in_postgres = Server::new(&options).await;

        let from_memory = unbranched(&in_memory, &in_memory_watch).await;
        let from_postgres = unbranched(&in_postgres.engine, &in_postgres.watch).await;

        assert_eq!(from_postgres, from_memory);
        assert_eq!(
            in_postgres.engine.dumped().await.unwrap(),
            in_memory.dumped().unwrap()
        );
    })
    .await;
}

// One process serving the branched boards from PostgreSQL, beside others over the same database.
struct Server {
    engine: ProbeEngine<
        PgStore,
        ProbeRules,
        ProbeCommands,
        Standing,
        ProbeElsewhere,
        ProbeProjection,
        InlineRuntime,
    >,
    watch: Arc<Watch>,
}

impl Server {
    // The first process, over an empty database it migrates and seeds.
    async fn new(options: &PgConnectOptions) -> Self {
        let state = branched_boards();
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            standing(),
            InlineRuntime::new(),
        );
        let engine = engine.await.unwrap();
        Self { engine, watch }
    }

    async fn beside(options: &PgConnectOptions) -> Self {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::beside(
            options.clone(),
            PgPoolOptions::new(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            standing(),
            InlineRuntime::new(),
        );
        let engine = engine.await.unwrap();
        Self { engine, watch }
    }

    // Holds the store call by this name that comes after `passes` others, until the guard drops.
    async fn held(&self, passes: usize, at: &'static str) -> OwnedMutexGuard<()> {
        let valve = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        self.watch.pause_after(passes, at, valve);
        held
    }

    // Holds the very next store call, until the guard drops.
    async fn held_next(&self) -> OwnedMutexGuard<()> {
        let valve = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        self.watch.pause_next(valve);
        held
    }

    async fn answers(&self, caller: &str, intent: &Json) -> String {
        let caller = AccountId::new(caller).unwrap();
        let server = Origin::Server { request: None };
        canonical(self.engine.admit(&caller, &server, intent).await)
    }
}

// Jane plants board 9 and opens it after John's undo read it absent and before it locks its governing id: the read
// again under that lock sees her open tree, so the undo is forbidden.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_tree_made_open_between_its_read_and_the_lock_of_its_governing_id_is_seen_so_the_undo_is_forbidden()
 {
    with_database("standing_made_before_lock", async |options, _| {
        let johns = Server::new(&options).await;
        let janes = Server::beside(&options).await;
        let planted = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "board", "id": "b_00000009", "born": null,
                "life": ["alive", null]}]}"#,
        )
        .unwrap();
        let opened = Json::parse(
            br#"{"scope": "tree/b_00000009", "d": [{"t": "meta", "id": "meta",
                "f": {"visibility": ["public", null]}}]}"#,
        )
        .unwrap();

        let at_read = johns.held(0, "scopes.find").await;
        let undo = unbranch("b_00000009", "b_00000002", 2);
        let undone = johns.answers("John Doe", &undo);
        let made = async {
            johns.watch.reach_pause().await;
            let after_read = johns.held_next().await;
            drop(at_read);
            johns.watch.reach_pause().await;
            let calls_after_read = johns.watch.calls();

            let planted = janes.answers("Jane Doe", &planted).await;
            let opened = janes.answers("Jane Doe", &opened).await;
            drop(after_read);
            (calls_after_read, planted, opened)
        };
        let (undone, (calls_after_read, planted, opened)) = tokio::join!(undone, made);

        assert_eq!(
            calls_after_read,
            ["write", "scopes.lock", "scopes.find", "rows.lock_ids"]
        );
        assert_eq!(
            [planted, opened, undone],
            [
                r#"{"s":"ok","seq":3}"#,
                r#"{"s":"ok","seq":1}"#,
                r#"{"code":"forbidden","s":"refused"}"#,
            ]
        );
    })
    .await;
}

// Jane plants board 9 once John's undo holds its governing id: her create waits for his commit, and his undo names
// it nowhere.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_tree_made_after_the_lock_of_its_governing_id_waits_for_the_undo_which_names_it_nowhere()
{
    with_database("standing_made_after_lock", async |options, pool| {
        let johns = Server::new(&options).await;
        let janes = Server::beside(&options).await;
        let planted = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "board", "id": "b_00000009", "born": null,
                "life": ["alive", null]}]}"#,
        )
        .unwrap();

        let at_commit = johns.held(0, "commit").await;
        let undo = unbranch("b_00000009", "b_00000002", 2);
        let undone = johns.answers("John Doe", &undo);
        let planted = async {
            johns.watch.reach_pause().await;
            let planted = janes.answers("Jane Doe", &planted);
            let (planted, ()) = tokio::join!(planted, let_go_at_a_lock_wait(&pool, &["advisory"], at_commit));
            planted
        };
        let (undone, planted) = tokio::join!(undone, planted);

        assert_eq!(
            [undone.as_str(), planted.as_str()],
            [
                concat!(
                    r#"{"detail":{"command":{"inverse":{"outcomes":[{"index":0,"s":"applied"}]}},"windmillKit":{"effects":["#,
                    r#"{"beforeSeq":4,"rows":[{"beforeRowSeq":2,"id":"b_00000002","rowSeq":5,"slots":[{"slot":{"kind":"life"},"#,
                    r#""version":{"kind":"stamp","stamp":"1000000:0:srv"}}],"t":"board"}],"scope":"self/probe","seq":5},"#,
                    r#"{"beforeSeq":1,"rows":[],"scope":"tree/b_00000002","seq":1}],"v":1}},"s":"ok","seq":5,"write":[]}"#,
                ),
                r#"{"s":"ok","seq":3}"#,
            ]
        );
    })
    .await;
}

// Jane opens her private board 3 after John's undo read it hidden and before its lock pass: it stays hidden to the
// admission's end, so the undo names it nowhere.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_hidden_tree_opened_between_its_read_and_the_lock_pass_stays_hidden() {
    with_database("standing_opened_before_lock", async |options, _| {
        let johns = Server::new(&options).await;
        let janes = Server::beside(&options).await;
        let opened = Json::parse(
            br#"{"scope": "tree/b_00000003", "d": [{"t": "meta", "id": "meta",
                "f": {"visibility": ["public", null]}}]}"#,
        )
        .unwrap();

        let at_lock_pass = johns.held(1, "scopes.lock").await;
        let undo = unbranch("b_00000003", "b_00000005", 3);
        let undone = johns.answers("John Doe", &undo);
        let opened = async {
            johns.watch.reach_pause().await;
            let calls_before_lock_pass = johns.watch.calls();

            let opened = janes.answers("Jane Doe", &opened).await;
            drop(at_lock_pass);
            (calls_before_lock_pass, opened)
        };
        let (undone, (calls_before_lock_pass, opened)) = tokio::join!(undone, opened);

        assert_eq!(calls_before_lock_pass, ["write", "scopes.lock", "scopes.find", "scopes.lock"]);
        assert_eq!(
            [opened.as_str(), undone.as_str()],
            [
                r#"{"s":"ok","seq":3}"#,
                concat!(
                    r#"{"detail":{"command":{"inverse":{"outcomes":[{"index":0,"s":"applied"}]}},"windmillKit":{"effects":["#,
                    r#"{"beforeSeq":4,"rows":[{"beforeRowSeq":3,"id":"b_00000005","rowSeq":5,"slots":[{"slot":{"kind":"life"},"#,
                    r#""version":{"kind":"stamp","stamp":"1000000:0:srv"}}],"t":"board"}],"scope":"self/probe","seq":5},"#,
                    r#"{"beforeSeq":1,"rows":[],"scope":"tree/b_00000005","seq":1}],"v":1}},"s":"ok","seq":5,"write":[]}"#,
                ),
            ]
        );
    })
    .await;
}

// Jane kills her open board 4 after John's undo declared it and before it read it: the undo reads it dead, so it is
// no target and the undo names it nowhere.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_open_tree_killed_before_its_read_is_named_nowhere() {
    with_database("standing_killed_before_read", async |options, _| {
        let johns = Server::new(&options).await;
        let janes = Server::beside(&options).await;
        let killed = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "board", "id": "b_00000004",
                "born": "1000:0:r_bbbbbbbbbbbb", "life": ["dead", null]}]}"#,
        )
        .unwrap();

        let at_read = johns.held(0, "scopes.find").await;
        let undo = unbranch("b_00000004", "b_00000006", 4);
        let undone = johns.answers("John Doe", &undo);
        let killed = async {
            johns.watch.reach_pause().await;
            let killed = janes.answers("Jane Doe", &killed).await;
            drop(at_read);
            killed
        };
        let (undone, killed) = tokio::join!(undone, killed);

        assert_eq!(
            [killed.as_str(), undone.as_str()],
            [
                r#"{"s":"ok","seq":3}"#,
                concat!(
                    r#"{"detail":{"command":{"inverse":{"outcomes":[{"index":0,"s":"applied"}]}},"windmillKit":{"effects":["#,
                    r#"{"beforeSeq":4,"rows":[{"beforeRowSeq":4,"id":"b_00000006","rowSeq":5,"slots":[{"slot":{"kind":"life"},"#,
                    r#""version":{"kind":"stamp","stamp":"1000000:0:srv"}}],"t":"board"}],"scope":"self/probe","seq":5},"#,
                    r#"{"beforeSeq":1,"rows":[],"scope":"tree/b_00000006","seq":1}],"v":1}},"s":"ok","seq":5,"write":[]}"#,
                ),
            ]
        );
    })
    .await;
}
