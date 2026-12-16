use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, PgPool};
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ProductName, ScopeKey, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::row::Row;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::access::Reader;
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::actions::sweep::Sweep;
use sync_server::envelope::Received;
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::product::Origin;
use sync_server::ports::store::{
    Batch, RowWrite, ScopeHead, ScopeLocks, ScopeRepository, Store, WriteTransaction,
};
use sync_server::runtimes::TokioRuntime;
use tokio::sync::OwnedMutexGuard;
use tokio::task::JoinHandle;
use tokio::time::sleep;

use crate::ProbeEngine;
use crate::calls::lock_waiters;
use crate::database::with_database;
use crate::pushes::{PhonePush, push, scored_day};
use crate::swept::told;
use crate::watched::{Cut, Injected, Watch};

// One process at 40,000,000,000 ms, past every horizon of what is dated 1, beside others over the same
// database.
struct Process {
    engine: Arc<
        ProbeEngine<
            PgStore,
            ProbeRules,
            ProbeCommands,
            ProbeInverses,
            ProbeElsewhere,
            ProbeProjection,
            TokioRuntime,
        >,
    >,
    watch: Arc<Watch>,
}

impl Process {
    // The first process, over an empty database it migrates.
    async fn new(options: &PgConnectOptions) -> Self {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options.clone(),
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
            EpochMs::new(40_000_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let engine = Arc::new(engine.await.unwrap());
        Self { engine, watch }
    }

    async fn beside(options: &PgConnectOptions) -> Self {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::beside(
            options.clone(),
            PgPoolOptions::new(),
            EpochMs::new(40_000_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let engine = Arc::new(engine.await.unwrap());
        Self { engine, watch }
    }

    fn pushes(&self, sent: &PhonePush) -> JoinHandle<String> {
        let engine = Arc::clone(&self.engine);
        let body = sent.body();
        tokio::spawn(async move { push(&engine, &body).await })
    }

    // John's call under this request that scores the two days, one admit for each.
    fn calls(&self, request: &str, days: [&str; 2]) -> JoinHandle<String> {
        let engine = Arc::clone(&self.engine);
        let request = request.to_string();
        let days = days.map(|day| {
            let scored = format!(
                r#"{{"scope": "self/probe", "d": [{{"t": "day", "id": "{day}", "life": ["alive", null],
                    "f": {{"score": [5, null]}}}}]}}"#
            );
            Json::parse(scored.as_bytes()).unwrap()
        });

        tokio::spawn(async move {
            let john = AccountId::new("John Doe").unwrap();
            let args = Json::parse(b"{}").unwrap();
            let admits = InOrder::new(FixedIntent::new(&days[0])).then(FixedIntent::new(&days[1]));
            let called = engine.engine().call(&john, Some(&request), "score", &args, &admits);
            match called.await {
                Ok(answer) => Canonical::new(&answer.to_json()).as_str().to_string(),
                Err(error) => error.to_string(),
            }
        })
    }

    // The server's own intent for John, by its answer's code.
    fn admits(&self, intent: &str) -> JoinHandle<String> {
        let engine = Arc::clone(&self.engine);
        let intent = Json::parse(intent.as_bytes()).unwrap();
        tokio::spawn(async move {
            let john = AccountId::new("John Doe").unwrap();
            let admitted = engine.admit(&john, &Origin::Server { request: None }, &intent).await;
            admitted.map_or_else(
                |stopped| stopped.to_string(),
                |answer| answer.code().to_string(),
            )
        })
    }

    // John's phone pulls the scope from its start: the page's kind.
    fn pulls(&self, scope: &str) -> JoinHandle<String> {
        let engine = Arc::clone(&self.engine);
        let body = format!(r#"{{"scopes": [{{"scope": "{scope}", "cursor": null}}]}}"#);
        tokio::spawn(async move {
            let engine = engine.engine();
            let server_now = engine.clock().server_now();
            let john = AccountId::new("John Doe").unwrap();
            let expires_at = EpochMs::new(server_now.get() + 1_000).unwrap();
            let session = Session::new(SessionId::new("s_john"), john, expires_at);
            let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(server_now)));
            let credentials = credentials.with_session("john-phone", session);

            let headers = [("Authorization", b"Bearer john-phone".as_slice())];
            let version = engine.binding().registry().version().to_string();
            let received = Received::new(Some(&version), &headers, body.as_bytes());
            let pull = Pull::new(engine.store(), &credentials, engine, PullLimits::new());
            let answer = pull.run(&received, server_now).await.unwrap();

            let answer = Json::parse(answer.body().as_str().as_bytes()).unwrap();
            let page = &answer.get("pages").unwrap().as_array().unwrap()[0];
            page.get("kind").unwrap().as_str().unwrap().to_string()
        })
    }

    fn sweeps(&self) -> JoinHandle<Vec<String>> {
        let engine = Arc::clone(&self.engine);
        tokio::spawn(async move {
            let engine = engine.engine();
            told(&Sweep::new(engine).run(engine.clock().server_now()).await)
        })
    }

    // Holds the store call by this name that comes after `passes` others, until the guard drops.
    async fn held(&self, passes: usize, at: &'static str) -> OwnedMutexGuard<()> {
        let valve = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        self.watch.pause_after(passes, at, valve);
        held
    }
}

// Two tasks at once, the first one ahead in the early rounds of each twelve and the second in the late
// ones, so their statements cross at many places; the first and the last round run them in turn.
async fn race<A, B>(
    round: u64,
    first: impl AsyncFnOnce() -> A,
    second: impl AsyncFnOnce() -> B,
) -> (A, B) {
    match round % 12 {
        0 => (first().await, second().await),
        11 => {
            let second = second().await;
            (first().await, second)
        }
        step => {
            let first = async {
                sleep(Duration::from_micros(400 * step.saturating_sub(6))).await;
                first().await
            };
            let second = async {
                sleep(Duration::from_micros(400 * 6_u64.saturating_sub(step))).await;
                second().await
            };
            tokio::join!(first, second)
        }
    }
}

async fn run(pool: &PgPool, sql: &str) {
    sqlx::raw_sql(AssertSqlSafe(sql)).execute(pool).await.unwrap();
}

async fn lines(pool: &PgPool, sql: &str) -> Vec<String> {
    sqlx::query_scalar(AssertSqlSafe(sql)).fetch_all(pool).await.unwrap()
}

// Every replica with its last number and the results it has.
async fn replicas(pool: &PgPool) -> Vec<String> {
    lines(
        pool,
        "select ltrim(coalesce(r.id, s.replica), 'rp_0') || ' at ' || coalesce(r.last_n::text, 'none')
                || ' with ' || coalesce(string_agg(s.n::text, ' ' order by s.n), 'none')
         from sync.replicas r full join sync.results s on s.replica = r.id
         group by r.id, s.replica, r.last_n order by 1",
    )
    .await
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_push_crossing_the_sweep_of_its_replica_keeps_it_whole_or_meets_a_fresh_one() {
    with_database("sweep_push", async |options, pool| {
        let phone = Process::new(&options).await;
        let sweeper = Process::beside(&options).await;

        let mut endings = BTreeMap::new();
        for round in 1..=120 {
            phone.pushes(&PhonePush::new(round, 1..=2, scored_day)).await.unwrap();
            run(&pool, "update sync.replicas set last_seen = 1").await;

            let replayed_and_next = PhonePush::new(round, 2..=3, scored_day);
            let (answer, swept) = race(
                round,
                async || phone.pushes(&replayed_and_next).await.unwrap(),
                async || sweeper.sweeps().await.unwrap(),
            )
            .await;

            let oks = answer.replace(char::is_numeric, "").matches("ok").count();
            let left = replicas(&pool).await;
            let left = left.iter().map(|left| left.split_once(' ').unwrap().1);
            let left = left.collect::<Vec<&str>>().join(", ");
            let status = answer.split(':').next().unwrap();
            let ending = format!("{status} with {oks} ok; {}; left {left}", swept[0]);
            *endings.entry(ending).or_insert(0) += 1;
            run(&pool, "delete from sync.results; delete from sync.replicas").await;
        }

        let seen: Vec<&str> = endings.keys().map(String::as_str).collect();
        assert_eq!(
            seen,
            [
                "200 lastN 3 with 2 ok; replicas: nothing; left at 3 with 1 2 3",
                "409 gap with 0 ok; replicas: 1 replicas 2 results; left ",
            ],
            "{endings:?}"
        );
    })
    .await;
}

// The two orders the race above only meets by chance: a bind between the sweep's look and its lock, and
// one that waits for the sweep's commit.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_replica_seen_after_the_sweep_found_it_stays_and_a_bind_behind_the_sweep_starts_afresh() {
    with_database("sweep_bind", async |options, pool| {
        let phone = Process::new(&options).await;
        let sweeper = Process::beside(&options).await;
        phone.pushes(&PhonePush::new(1, 1..=2, scored_day)).await.unwrap();
        run(&pool, "update sync.replicas set last_seen = 1").await;

        let before_its_locks = sweeper.held(0, "replicas.lock_all").await;
        let swept = sweeper.sweeps();
        sweeper.watch.reach_pause().await;
        let seen = phone.pushes(&PhonePush::new(1, 3..=3, scored_day)).await.unwrap();
        drop(before_its_locks);
        let swept = swept.await.unwrap();
        assert_eq!(
            (seen.as_str(), swept[0].as_str()),
            ("200 lastN 3: 3 ok 3", "replicas: nothing")
        );
        assert_eq!(replicas(&pool).await, ["1 at 3 with 1 2 3"]);

        run(&pool, "update sync.replicas set last_seen = 1").await;
        let before_its_commit = sweeper.held(0, "commit").await;
        let swept = sweeper.sweeps();
        sweeper.watch.reach_pause().await;
        let behind = phone.pushes(&PhonePush::new(1, 4..=4, scored_day));
        lock_waiters(&pool, 1).await;
        drop(before_its_commit);
        let swept = swept.await.unwrap();
        assert_eq!(behind.await.unwrap(), "409 gap");
        assert_eq!(swept[0], "replicas: 1 replicas 3 results");
        assert_eq!(replicas(&pool).await, Vec::<String>::new());

        let identified_again = phone.pushes(&PhonePush::new(2, 1..=1, scored_day)).await.unwrap();
        assert_eq!(identified_again, "200 lastN 1: 1 ok 4");
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_call_crossing_the_sweep_of_its_request_gets_its_whole_answer_or_runs_whole_again() {
    with_database("sweep_call", async |options, pool| {
        let tool = Process::new(&options).await;
        let sweeper = Process::beside(&options).await;
        let days = ["2001-01-01", "2001-01-02"];

        let mut endings = BTreeMap::new();
        for round in 1..=120 {
            let request = format!("request {round}");
            let answered = tool.calls(&request, days).await.unwrap();
            run(&pool, "update sync.requests set started_at = 1").await;
            let before = lines(&pool, "select seq::text from sync.scopes").await;

            let (answer, swept) = race(
                round,
                async || tool.calls(&request, days).await.unwrap(),
                async || sweeper.sweeps().await.unwrap(),
            )
            .await;

            let after = lines(&pool, "select seq::text from sync.scopes").await;
            let ran = after[0].parse::<u64>().unwrap() - before[0].parse::<u64>().unwrap();
            let answer = if answer == answered { "the first answer" } else { "another answer" };
            let left = lines(
                &pool,
                "select state::text || ' since ' || started_at || ' with ' || jsonb_array_length(parts::jsonb) || ' parts'
                 from sync.requests",
            )
            .await;
            let ending = format!("{answer}, {ran} admitted; {}; left {left:?}", swept[1]);
            *endings.entry(ending).or_insert(0) += 1;
            run(&pool, "delete from sync.requests").await;
        }

        let seen: Vec<&str> = endings.keys().map(String::as_str).collect();
        assert_eq!(
            seen,
            [
                r#"another answer, 2 admitted; requests: 1 requests; left ["done since 40000000000 with 2 parts"]"#,
                "the first answer, 0 admitted; requests: 1 requests; left []",
            ],
            "{endings:?}"
        );
    })
    .await;
}

// A call resumed past its horizon renews its lease with the next part it stores: the sweep leaves it from
// then on. Before that its row may go, and the part it has replayed no longer stands for it. A call that
// comes while the sweep holds the row waits, and runs whole as new.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_resumed_call_keeps_its_request_from_its_next_part_on_and_is_refused_if_swept_before_it()
{
    with_database("sweep_resumed", async |options, pool| {
        let tool = Process::new(&options).await;
        let sweeper = Process::beside(&options).await;
        let days = ["2001-01-01", "2001-01-02"];
        let stopped_after_one_part =
            "update sync.requests r set started_at = 1, state = 'running', result = null,
            result_hash = null, parts = stopped.parts, parts_hash = sha256(stopped.parts::bytea)
            from (select jsonb_build_array(parts::jsonb -> 0)::text as parts from sync.requests) stopped";
        tool.calls("request 1", days).await.unwrap();
        run(&pool, stopped_after_one_part).await;

        let before_its_locks = sweeper.held(0, "requests.lock_started").await;
        let swept = sweeper.sweeps();
        sweeper.watch.reach_pause().await;
        tool.calls("request 1", days).await.unwrap();
        drop(before_its_locks);
        let renewed = swept.await.unwrap();
        let kept = lines(
            &pool,
            "select state || ' since ' || started_at from sync.requests",
        )
        .await;

        run(&pool, stopped_after_one_part).await;
        let before_its_next_part = tool.held(1, "write").await;
        let resumed = tool.calls("request 1", days);
        tool.watch.reach_pause().await;
        let swept = sweeper.sweeps().await.unwrap();
        drop(before_its_next_part);
        let resumed = resumed.await.unwrap();
        let left = lines(&pool, "select request_id from sync.requests").await;
        let again = tool.calls("request 1", days).await.unwrap();

        run(&pool, stopped_after_one_part).await;
        let before_its_commit = sweeper.held(1, "commit").await;
        let swept_first = sweeper.sweeps();
        sweeper.watch.reach_pause().await;
        let behind = tool.calls("request 1", days);
        lock_waiters(&pool, 1).await;
        drop(before_its_commit);
        let swept_first = swept_first.await.unwrap();
        let behind = behind.await.unwrap();
        let parts = "select state || ' of ' || jsonb_array_length(parts::jsonb) from sync.requests";
        let begun_again = lines(&pool, parts).await;

        assert_eq!(renewed[1], "requests: nothing");
        assert_eq!(kept, ["done since 40000000000"]);
        assert_eq!(swept[1], "requests: 1 requests");
        assert_eq!(resumed, r#"{"code":"internal","s":"refused"}"#);
        assert_eq!(left, Vec::<String>::new());
        assert!(again.contains(r#""s":"ok""#), "{again}");
        assert_eq!(swept_first[1], "requests: 1 requests");
        assert!(behind.contains(r#""s":"ok""#), "{behind}");
        assert_eq!(begun_again, ["done of 2"]);
    })
    .await;
}

// A call holds its request from the read of it on: a sweep that found the request expired waits for the part
// the call stores, and then finds the lease renewed. Were the read's lock its own, the sweep would delete
// the request and the call write it back.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_sweep_waits_for_a_call_that_has_read_its_request_and_then_leaves_it() {
    with_database("sweep_read_call", async |options, pool| {
        let tool = Process::new(&options).await;
        let sweeper = Process::beside(&options).await;
        let days = ["2001-01-01", "2001-01-02"];
        tool.calls("request 1", days).await.unwrap();
        run(
            &pool,
            "update sync.requests r set started_at = 1, state = 'running', result = null, result_hash = null,
             parts = stopped.parts, parts_hash = sha256(stopped.parts::bytea)
             from (select jsonb_build_array(parts::jsonb -> 0)::text as parts from sync.requests) stopped",
        )
        .await;

        let before_its_next_part = tool.held(0, "commit").await;
        let resumed = tool.calls("request 1", days);
        tool.watch.reach_pause().await;
        let swept = sweeper.sweeps();
        lock_waiters(&pool, 1).await;
        drop(before_its_next_part);
        let swept = swept.await.unwrap();
        let resumed = resumed.await.unwrap();
        let left = "select state || ' since ' || started_at || ' with ' || jsonb_array_length(parts::jsonb) from sync.requests";

        assert_eq!(swept[1], "requests: nothing");
        assert!(resumed.contains(r#""s":"ok""#), "{resumed}");
        assert_eq!(lines(&pool, left).await, ["done since 40000000000 with 2"]);
    })
    .await;
}

// Every round a tree of John's and a product scope of another account, dead since 1, each with a row.
async fn bury(process: &Process, round: u64) {
    let registry = process.engine.engine().binding().registry();
    let john = AccountId::new("John Doe").unwrap();
    let other = AccountId::new(&format!("Account {round}")).unwrap();
    let probe = ProductName::new("probe").unwrap();
    let johns = ScopeHead::product(john.clone(), probe.clone());
    let board = registry.type_decl("board").unwrap().id();
    let tree = TreeId::new(&format!("b_{round:08x}")).unwrap();
    let tree = ScopeHead::tree(tree, john, johns.key().clone(), board).unwrap();
    let others = ScopeHead::product(other, probe);

    let tag = r#"{"t": "tag", "id": "oak", "life": ["alive", "1:0:r_aaaaaaaaaaaa"], "born": "1:0:r_aaaaaaaaaaaa",
        "f": {"label": ["Oak", "1:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1, "ru": 1}"#;
    let card = format!(
        r#"{{"t": "card", "id": "card{round:04}", "life": ["alive", "1:0:r_aaaaaaaaaaaa"], "born": "1:0:r_aaaaaaaaaaaa",
            "f": {{"title": ["Big task", "1:0:r_aaaaaaaaaaaa"]}}, "seq": 1, "rc": 1, "ru": 1}}"#
    );

    let mut batch = Batch::new();
    for (head, row) in [(tree, tag), (others, &card)] {
        let row = Row::decode(registry, &Json::parse(row.as_bytes()).unwrap()).unwrap();
        batch.put_row(RowWrite::new(head.key().clone(), &row));
        batch.put_scope(head.killed(EpochMs::new(1).unwrap()));
    }
    process.engine.engine().store().maintain().await.unwrap().commit(batch).await.unwrap();
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_restore_a_pull_and_a_claim_crossing_the_purge_of_a_scope_meet_it_whole_or_gone() {
    with_database("sweep_scopes", async |options, pool| {
        let server = Process::new(&options).await;
        let sweeper = Process::beside(&options).await;

        let mut endings = BTreeMap::new();
        for round in 1..=120 {
            bury(&server, round).await;
            let tree = format!("b_{round:08x}");
            let restores_the_tag = format!(
                r#"{{"scope": "tree/{tree}", "cmd": {{"name": "probe.restoreTree", "args": {{"expectedEpoch": "ep-1", "operations": [
                    {{"kind": "field", "t": "tag", "id": "oak", "slot": {{"kind": "field", "name": "label"}},
                      "expected": {{"kind": "stamp", "stamp": "1:0:r_aaaaaaaaaaaa"}}, "before": "Elm"}}]}}}}}}"#
            );
            let claims_the_card = format!(
                r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "card{round:04}", "born": null,
                    "life": ["alive", null], "f": {{"title": ["Small task", null]}}}}]}}"#
            );

            let (answers, swept) = race(
                round,
                async || {
                    let restored = server.admits(&restores_the_tag);
                    let pulled = server.pulls(&format!("tree/{tree}"));
                    let claimed = server.admits(&claims_the_card);
                    let restored = restored.await.unwrap();
                    let pulled = pulled.await.unwrap();
                    format!("restore {restored}, pull {pulled}, claim {}", claimed.await.unwrap())
                },
                async || {
                    let first = sweeper.sweeps().await.unwrap();
                    [first[2].clone(), sweeper.sweeps().await.unwrap()[2].clone()]
                },
            )
            .await;

            let left = lines(
                &pool,
                "select s.key || ' ' || s.state || ' ' || convert_from(r.id, 'UTF8')
                 from sync.rows r join sync.scopes s on s.id = r.scope_id order by 1",
            )
            .await;
            let left = left.join(", ").replace(&format!("{round:04}"), "");
            let heads = lines(&pool, "select distinct state::text from sync.scopes where dead_at = 1").await;
            let ending = format!("{answers}; {swept:?}; {heads:?}, left {left:?}");
            *endings.entry(ending).or_insert(0) += 1;
            run(&pool, "delete from sync.rows").await;
            run(&pool, "update sync.scopes set counters = '{}'").await;
        }

        let seen: Vec<&str> = endings.keys().map(String::as_str).collect();
        assert_eq!(
            seen,
            [
                r#"restore scope-dead, pull gone, claim id-taken; ["scopes: 1 scopes 1 rows, more", "scopes: 1 scopes 1 rows, more"]; ["purged"], left """#,
                r#"restore scope-dead, pull gone, claim ok; ["scopes: 1 scopes 1 rows, more", "scopes: 1 scopes 1 rows, more"]; ["purged"], left "acct:John Doe/probe alive \"card\"""#,
            ],
            "{endings:?}"
        );
    })
    .await;
}

// What brings a scope back between the sweep's look and its lock is a database restored or an operator's
// hand: no admission does. The sweep then finds it alive, or dead again for less than its horizon.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_scope_found_dead_is_purged_only_if_its_lock_still_finds_it_dead_past_its_horizon() {
    with_database("sweep_revived", async |options, pool| {
        let server = Process::new(&options).await;
        let sweeper = Process::beside(&options).await;
        bury(&server, 1).await;

        let mut told = Vec::new();
        for changed in [
            "state = 'alive', dead_at = null",
            "state = 'dead', dead_at = 37408000000",
            "state = 'dead', dead_at = 37407999999",
        ] {
            run(&pool, "update sync.scopes set state = 'dead', dead_at = 2 where kind = 'product'").await;
            run(&pool, "update sync.scopes set state = 'dead', dead_at = 1 where kind = 'tree'").await;
            let before_its_lock = sweeper.held(0, "scopes.lock").await;
            let swept = sweeper.sweeps();
            sweeper.watch.reach_pause().await;
            run(&pool, &format!("update sync.scopes set {changed} where kind = 'tree'")).await;
            drop(before_its_lock);

            let swept = swept.await.unwrap();
            let rows = "select convert_from(r.id, 'UTF8') from sync.rows r join sync.scopes s on s.id = r.scope_id where s.kind = 'tree'";
            told.push(format!("{}, left {:?}", swept[2], lines(&pool, rows).await));
        }

        assert_eq!(
            told,
            [
                r#"scopes: nothing, more, left ["\"oak\""]"#,
                r#"scopes: nothing, more, left ["\"oak\""]"#,
                "scopes: 1 scopes 1 rows, more, left []",
            ]
        );
    })
    .await;
}

// engine.md G2: an id of the scope is free again only once no admission that held the scope is open, however
// lightly it did.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_purge_waits_for_a_transaction_that_holds_its_scope_in_the_lightest_mode() {
    with_database("sweep_held_scope", async |options, pool| {
        let server = Process::new(&options).await;
        let sweeper = Process::beside(&options).await;
        bury(&server, 1).await;
        run(&pool, "update sync.scopes set dead_at = 2 where kind = 'product'").await;

        let john = AccountId::new("John Doe").unwrap();
        let tree = TreeId::new("b_00000001").unwrap();
        let johns = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let board = server.engine.engine().binding().registry().governor().unwrap();
        let while_alive = ScopeHead::tree(tree, john.clone(), johns, board).unwrap();
        let guarded = Reader::new(Some(&john)).readable(&while_alive).unwrap();

        let mut locks = ScopeLocks::new();
        locks.guard(&guarded);
        let mut holds = server.engine.engine().store().maintain().await.unwrap();
        holds.scopes().lock(&locks).await.unwrap();

        let swept = sweeper.sweeps();
        lock_waiters(&pool, 1).await;
        let rows = "select convert_from(r.id, 'UTF8') from sync.rows r join sync.scopes s on s.id = r.scope_id where s.kind = 'tree'";
        let while_held = lines(&pool, rows).await;
        holds.rollback().await.unwrap();
        let swept = swept.await.unwrap();

        assert_eq!(while_held, [r#""oak""#]);
        assert_eq!(swept[2], "scopes: 1 scopes 1 rows, more");
        assert_eq!(lines(&pool, rows).await, Vec::<String>::new());
    })
    .await;
}

// A product's hook that panics at every scope, then a lock that fails transient at every one: each batch frees
// the sweep's place before the next claims it, so the pass goes on from scope to scope, as far as ten.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_failure_at_every_scope_ends_the_pass_at_the_tenth_and_the_next_pass_has_them_all() {
    with_database("sweep_panics", async |options, pool| {
        let server = Process::new(&options).await;
        let sweeper = Process::beside(&options).await;
        for round in 1..=6 {
            bury(&server, round).await;
        }

        let mut passes = Vec::new();
        for injected in [
            Some(Injected::Panic("product.purge")),
            Some(Injected::Transient("scopes.lock")),
            None,
        ] {
            sweeper.watch.inject(injected);
            let engine = sweeper.engine.engine();
            let mut pass = Sweep::new(engine);
            let mut batches = Vec::new();
            loop {
                let swept = pass.run(engine.clock().server_now()).await;
                let told = told(&swept).into_iter();
                batches.extend(told.filter(|batch| batch.starts_with("scopes")));
                if !swept.has_more() {
                    break;
                }
            }
            passes.push(batches);
            passes.push(lines(&pool, "select count(*) || ' rows' from sync.rows").await);
        }

        let mut ten_failed = vec!["scopes: failed, more"; 9];
        ten_failed.push("scopes: failed");
        let mut twelve_purged = vec!["scopes: 1 scopes 1 rows, more"; 12];
        twelve_purged.push("scopes: nothing");
        assert_eq!(
            passes,
            [
                ten_failed.clone(),
                vec!["12 rows"],
                ten_failed,
                vec!["12 rows"],
                twelve_purged,
                vec!["0 rows"],
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn one_sweep_runs_at_a_time_and_another_takes_over_from_a_session_that_died() {
    with_database("sweep_place", async |options, pool| {
        let server = Process::new(&options).await;
        let first = Process::beside(&options).await;
        let second = Process::beside(&options).await;
        server.pushes(&PhonePush::new(1, 1..=2, scored_day)).await.unwrap();
        run(&pool, "update sync.replicas set last_seen = 1").await;

        let before_its_commit = first.held(0, "commit").await;
        let swept = first.sweeps();
        first.watch.reach_pause().await;
        second.watch.clear();
        let mut pass = Sweep::new(second.engine.engine());
        let beside_it = pass.run(second.engine.engine().clock().server_now()).await;
        let goes_on = pass.run(second.engine.engine().clock().server_now()).await;
        let calls_beside_it = second.watch.calls();

        let ended: Vec<bool> = sqlx::query_scalar(
            "select pg_terminate_backend(pid) from pg_locks
             where locktype = 'advisory' and mode = 'ExclusiveLock' and database = (select oid from pg_database where datname = current_database())",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let places = "select pid::text from pg_locks
                      where locktype = 'advisory' and mode = 'ExclusiveLock' and database = (select oid from pg_database where datname = current_database())";
        while !lines(&pool, places).await.is_empty() {}
        let left = replicas(&pool).await;
        let after_it = second.sweeps().await.unwrap();
        drop(before_its_commit);
        let swept = swept.await.unwrap();

        assert_eq!(
            told(&beside_it),
            ["replicas: elsewhere", "requests: elsewhere", "scopes: elsewhere"]
        );
        assert_eq!((beside_it.has_more(), told(&goes_on)), (false, Vec::<String>::new()));
        assert_eq!(calls_beside_it, ["maintain", "claim_sweep", "rollback"].repeat(3));
        assert_eq!(ended, [true]);
        assert_eq!(left, ["1 at 2 with 1 2"]);
        assert_eq!(
            after_it,
            ["replicas: 1 replicas 2 results", "requests: nothing", "scopes: nothing"]
        );
        assert_eq!(
            swept,
            [
                "replicas: failed, maybe 1 replicas 2 results",
                "requests: nothing",
                "scopes: nothing",
            ]
        );
    })
    .await;
}

// The process that runs a sweep stops before or after one of its store calls: whatever it had not
// committed is undone, and the next sweep comes to the same end.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_sweep_cut_off_before_or_after_any_store_call_leaves_the_next_one_the_rest() {
    with_database("sweep_cut_off", async |options, pool| {
        let server = Process::new(&options).await;
        let cut_off = Process::beside(&options).await;
        let next = Process::beside(&options).await;
        let days = ["2001-01-01", "2001-01-02"];
        let seeds = async |round: u64| {
            server.pushes(&PhonePush::new(round, 1..=2, scored_day)).await.unwrap();
            server.calls(&format!("request {round}"), days).await.unwrap();
            bury(&server, round).await;
            run(&pool, "update sync.replicas set last_seen = 1; update sync.requests set started_at = 1").await;
        };
        let held = "select (select count(*) from sync.replicas) || ' replicas, ' || (select count(*) from sync.results)
                || ' results, ' || (select count(*) from sync.requests) || ' requests, '
                || (select count(*) from sync.scopes where state = 'dead') || ' dead, '
                || (select count(*) from sync.rows r join sync.scopes s on s.id = r.scope_id where s.dead_at = 1) || ' dead rows'";

        seeds(1).await;
        cut_off.sweeps().await.unwrap();
        let calls = cut_off.watch.calls();
        next.sweeps().await.unwrap();

        let mut left = Vec::new();
        for nth in 1..=calls.len() {
            for cut in [Cut::Before(nth), Cut::After(nth)] {
                seeds(1 + left.len() as u64 + 1).await;
                cut_off.watch.clear();
                let engine = cut_off.engine.engine();
                let mut sweep = Sweep::new(engine);
                let swept = sweep.run(engine.clock().server_now());
                assert_eq!(cut_off.watch.cut_off(cut, swept).await, None);
                left.push(lines(&pool, held).await.concat());

                let mut turns = 0;
                while lines(&pool, held).await.concat() != "0 replicas, 0 results, 0 requests, 0 dead, 0 dead rows" {
                    next.sweeps().await.unwrap();
                    turns += 1;
                    assert!(turns < 50, "{cut:?} of {calls:?} left {left:?}");
                }
            }
        }

        left.dedup();
        assert_eq!(
            left,
            [
                "1 replicas, 2 results, 1 requests, 2 dead, 2 dead rows",
                "0 replicas, 0 results, 1 requests, 2 dead, 2 dead rows",
                "0 replicas, 0 results, 0 requests, 2 dead, 2 dead rows",
                "0 replicas, 0 results, 0 requests, 1 dead, 1 dead rows",
            ]
        );
    })
    .await;
}
