use std::collections::BTreeSet;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, PgPool};
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ProductName, ReplicaId, TreeId};
use sync_core::json::Json;
use sync_core::row::Row;
use sync_core::seq::{IntentNumber, Seq};
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_memory::session_replicas::MemorySessionReplicas;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::actions::push::{Push, PushLimits};
use sync_server::actions::sweep::Sweep;
use sync_server::envelope::Received;
use sync_server::errors::{CallError, StoreFault, TransientCause};
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::product::Origin;
use sync_server::ports::store::{Batch, RowWrite, ScopeHead, Store, WriteTransaction};
use sync_server::runtimes::TokioRuntime;
use tokio::runtime::Builder;
use tokio::task::JoinHandle;
use tokio::time::{self, sleep};

use crate::ProbeEngine;
use crate::calls::lock_waiters;
use crate::cycles::{described, four_owners_state, ok, settle, state};
use crate::database::with_database;
use crate::pushes::told_answer;
use crate::watched::{Cut, Watch};

type PgProbeEngine = ProbeEngine<
    PgStore,
    ProbeRules,
    ProbeCommands,
    ProbeInverses,
    ProbeElsewhere,
    ProbeProjection,
    TokioRuntime,
>;

// One process over a database every account of the test is seeded in, beside others over it.
struct Process {
    engine: Arc<PgProbeEngine>,
    watch: Arc<Watch>,
}

impl Process {
    async fn new(options: &PgConnectOptions) -> Self {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options.clone(),
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"Jane Doe": {"name": "Jane Doe"}}}"#,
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

    // The account's product scope with a card in it, and its tree, public, with a tag in it.
    async fn seed(&self, owner: &str, round: u64) {
        let engine = self.engine.engine();
        let registry = engine.binding().registry();
        let owner = AccountId::new(owner).unwrap();
        let product = ScopeHead::product(owner.clone(), ProductName::new("probe").unwrap());
        let board = registry.type_decl("board").unwrap().id();
        let tree = TreeId::new(&format!("b_{round:08x}")).unwrap();
        let tree = ScopeHead::tree(tree, owner, product.key().clone(), board).unwrap();

        let card = format!(
            r#"{{"t": "card", "id": "card{round:04}", "life": ["alive", "1:0:r_aaaaaaaaaaaa"], "born": "1:0:r_aaaaaaaaaaaa",
                "f": {{"title": ["Big task", "1:0:r_aaaaaaaaaaaa"]}}, "seq": 1, "rc": 1, "ru": 1}}"#
        );
        let meta = r#"{"t": "meta", "id": "meta", "f": {"visibility": ["public", "1:0:srv"]}, "seq": 1, "rc": 1, "ru": 1}"#;
        let tag = r#"{"t": "tag", "id": "oak", "life": ["alive", "1:0:r_aaaaaaaaaaaa"], "born": "1:0:r_aaaaaaaaaaaa",
            "f": {"label": ["Oak", "1:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1, "ru": 1}"#;

        let mut batch = Batch::new();
        for (head, row) in [(&product, card.as_str()), (&tree, meta), (&tree, tag)] {
            let row = Row::decode(registry, &Json::parse(row.as_bytes()).unwrap()).unwrap();
            batch.put_row(RowWrite::new(head.key().clone(), &row));
        }
        batch.put_scope(product.with_seq(Seq::new(1).unwrap()));
        batch.put_scope(tree.with_open(true).with_seq(Seq::new(2).unwrap()));
        engine.store().maintain().await.unwrap().commit(batch).await.unwrap();
    }

    // The platform's erasure of the account, called again while a lock held past its timeout makes it transient.
    fn erases(&self, owner: &str) -> JoinHandle<String> {
        let engine = Arc::clone(&self.engine);
        let owner = AccountId::new(owner).unwrap();
        tokio::spawn(async move {
            let mut erased = engine.engine().erase_account(&owner).await;
            for _ in 0..10 {
                let Err(StoreFault::Transient(_)) = erased else {
                    break;
                };
                erased = engine.engine().erase_account(&owner).await;
            }

            match erased {
                Ok(_) => "erased".to_string(),
                Err(fault) => format!("failed: {fault}"),
            }
        })
    }

    // A push of the account's, signed in on a session of its own, sent again a second later, as a phone sends it,
    // while a lock held past its timeout answers it to come back. Its last answer as `<status> <code>` of its one
    // result, the seq of an `ok` left out as it says only whether the account's call came first, or else told whole.
    fn pushes(&self, account: &str, body: String) -> JoinHandle<String> {
        let engine = Arc::clone(&self.engine);
        let account = AccountId::new(account).unwrap();
        tokio::spawn(async move {
            let engine = engine.engine();
            let server_now = engine.clock().server_now();
            let expires_at = EpochMs::new(server_now.get() + 1_000).unwrap();
            let session = Session::new(SessionId::new("s_phone"), account, expires_at);
            let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(server_now)));
            let credentials = credentials.with_session("phone", session);
            let session_replicas = MemorySessionReplicas::new();

            let headers = [("Authorization", b"Bearer phone".as_slice())];
            let version = engine.binding().registry().version().to_string();
            let received = Received::new(Some(&version), &headers, body.as_bytes());
            let push = Push::new(engine, &credentials, &session_replicas, PushLimits::new());

            let waited_out = ["503 unavailable", "200 lastN 0: ; retry 1 in 1000"];
            let mut answer = push.run(&received, server_now).await.unwrap();
            for _ in 0..10 {
                if !waited_out.contains(&told_answer(&answer).as_str()) {
                    break;
                }
                sleep(Duration::from_secs(1)).await;
                answer = push.run(&received, server_now).await.unwrap();
            }

            let body = Json::parse(answer.body().as_str().as_bytes()).unwrap();
            let results = body.get("results").and_then(Json::as_array).unwrap_or_default();
            let [result] = results else {
                return told_answer(&answer);
            };
            let code = result.get("code").and_then(Json::as_str).unwrap_or("ok");
            format!("{} {code}", answer.status().get())
        })
    }

    // The account's first push from a phone new to the server: a card into its product scope.
    fn pushes_first(&self, owner: &str, round: u64) -> JoinHandle<String> {
        let body = format!(
            r#"{{"replica": "rp_{round:032x}", "account": "{owner}", "ackThrough": 0, "intents": [{{"n": 1, "scope": "self/probe",
                "d": [{{"t": "card", "id": "late{round:04}", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
                "f": {{"title": ["Late task", "5000:0:r_aaaaaaaaaaaa"]}}}}]}}]}}"#
        );
        self.pushes(owner, body)
    }

    // Jane marks the account's tag done in her overlay of its tree.
    fn marks(&self, round: u64) -> JoinHandle<String> {
        let body = format!(
            r#"{{"replica": "rp_{:032x}", "account": "Jane Doe", "ackThrough": 0, "intents": [{{"n": 1,
                "scope": "self/overlay/b_{round:08x}", "d": [{{"t": "mark", "id": "oak", "f": {{"done": [true, "5000:0:r_bbbbbbbbbbbb"]}}}}]}}]}}"#,
            0x1000 + round
        );
        self.pushes("Jane Doe", body)
    }

    // Another account takes the id of the account's card for a card of its own: the ids are global.
    fn claims(&self, round: u64) -> JoinHandle<String> {
        let claimer = format!("Claimer {round}");
        let body = format!(
            r#"{{"replica": "rp_{:032x}", "account": "{claimer}", "ackThrough": 0, "intents": [{{"n": 1, "scope": "self/probe",
                "d": [{{"t": "card", "id": "card{round:04}", "born": "5000:0:r_cccccccccccc", "life": ["alive", "5000:0:r_cccccccccccc"],
                "f": {{"title": ["Their task", "5000:0:r_cccccccccccc"]}}}}]}}]}}"#,
            0x2000 + round
        );
        self.pushes(&claimer, body)
    }

    // The account's call under a request that scores a day twice, one admit each, then its answer resumed: each
    // answer's status and code, as the seq it ends at says only whether the account's push came first, and a call
    // stopped by a lock held past its timeout as `transient lock timeout`, whoever held it.
    fn calls(&self, owner: &str, round: u64) -> JoinHandle<[String; 2]> {
        let engine = Arc::clone(&self.engine);
        let owner = AccountId::new(owner).unwrap();
        tokio::spawn(async move {
            let request = format!("request {round}");
            let day = r#"{"scope": "self/probe", "d": [{"t": "day", "id": "2001-01-01", "life": ["alive", null],
                "f": {"score": [5, null]}}]}"#;
            let day = Json::parse(day.as_bytes()).unwrap();
            let args = Json::parse(b"{}").unwrap();
            let admits = InOrder::new(FixedIntent::new(&day)).then(FixedIntent::new(&day));

            let mut answers = Vec::new();
            for _ in 0..2 {
                let called = engine.engine().call(&owner, Some(&request), "score", &args, &admits);
                let answer = match called.await {
                    Ok(answer) => {
                        let answered = answer.to_json();
                        let status = answered.get("s").and_then(Json::as_str).unwrap();
                        match answered.get("code").and_then(Json::as_str) {
                            Some(code) => format!("{status} {code}"),
                            None => status.to_string(),
                        }
                    }
                    Err(CallError::Transient(StoreFault::Transient(
                        TransientCause::LockTimeout(_),
                    ))) => "transient lock timeout".to_string(),
                    Err(error) => error.to_string(),
                };
                answers.push(answer);
            }
            answers.try_into().unwrap()
        })
    }

    // The account's pull of its tree from its start: its one page's kind, or the whole answer that holds none.
    fn pulls(&self, owner: &str, round: u64) -> JoinHandle<String> {
        let engine = Arc::clone(&self.engine);
        let owner = AccountId::new(owner).unwrap();
        let body = format!(r#"{{"scopes": [{{"scope": "tree/b_{round:08x}", "cursor": null}}]}}"#);
        tokio::spawn(async move {
            let engine = engine.engine();
            let server_now = engine.clock().server_now();
            let expires_at = EpochMs::new(server_now.get() + 1_000).unwrap();
            let session = Session::new(SessionId::new("s_phone"), owner, expires_at);
            let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(server_now)));
            let credentials = credentials.with_session("phone", session);

            let headers = [("Authorization", b"Bearer phone".as_slice())];
            let version = engine.binding().registry().version().to_string();
            let received = Received::new(Some(&version), &headers, body.as_bytes());
            let pull = Pull::new(engine.store(), &credentials, engine, PullLimits::new());
            let answer = pull.run(&received, server_now).await.unwrap();

            let body = Json::parse(answer.body().as_str().as_bytes()).unwrap();
            let pages = body.get("pages").and_then(Json::as_array).unwrap_or_default();
            let [page] = pages else {
                return format!("{} {}", answer.status().get(), answer.body().as_str());
            };
            page.get("kind").unwrap().as_str().unwrap().to_string()
        })
    }

    fn sweeps(&self) -> JoinHandle<String> {
        let engine = Arc::clone(&self.engine);
        tokio::spawn(async move {
            let engine = engine.engine();
            let swept = Sweep::new(engine).run(engine.clock().server_now()).await;
            if swept.has_more() {
                return "more".to_string();
            }
            "swept".to_string()
        })
    }
}

// The race's two processes over one database: one erases the account, and the other erases it too and does
// everything else.
struct Race {
    eraser: Process,
    others: Process,
    pool: PgPool,
}

impl Race {
    async fn new(options: &PgConnectOptions, pool: PgPool) -> Self {
        let eraser = Process::new(options).await;
        let others = Process::beside(options).await;
        Self {
            eraser,
            others,
            pool,
        }
    }

    // Both erasures at once, each answered.
    async fn erasures(&self, owner: &str) -> [String; 2] {
        let erased = self.eraser.erases(owner);
        let again = self.others.erases(owner);
        [erased.await.unwrap(), again.await.unwrap()]
    }

    // Every other act of the round, one after another: push, call, resumption, pull, mark, claim and sweep.
    async fn acts(&self, owner: &str, round: u64) -> [String; 7] {
        let pushed = self.others.pushes_first(owner, round).await.unwrap();
        let [called, resumed] = self.others.calls(owner, round).await.unwrap();
        let pulled = self.others.pulls(owner, round).await.unwrap();
        let marked = self.others.marks(round).await.unwrap();
        let claimed = self.others.claims(round).await.unwrap();
        let swept = self.others.sweeps().await.unwrap();
        [pushed, called, resumed, pulled, marked, claimed, swept]
    }

    // The erasures and every other act all at once, the erasures first in even rounds and the rest first in odd ones,
    // after a pause that doubles from 1 ms to 256 ms and again: the erasures' answers, then the acts'.
    async fn raced(&self, owner: &str, round: u64) -> [String; 9] {
        let pause = Duration::from_millis(1 << (round % 9));
        let erasing = async {
            if !round.is_multiple_of(2) {
                sleep(pause).await;
            }
            (self.eraser.erases(owner), self.others.erases(owner))
        };
        let racing = async {
            if round.is_multiple_of(2) {
                sleep(pause).await;
            }
            (
                self.others.pushes_first(owner, round),
                self.others.calls(owner, round),
                self.others.pulls(owner, round),
                self.others.marks(round),
                self.others.claims(round),
                self.others.sweeps(),
            )
        };
        let ((erased, again), (pushed, called, pulled, marked, claimed, swept)) =
            tokio::join!(erasing, racing);

        let [called, resumed] = called.await.unwrap();
        [
            erased.await.unwrap(),
            again.await.unwrap(),
            pushed.await.unwrap(),
            called,
            resumed,
            pulled.await.unwrap(),
            marked.await.unwrap(),
            claimed.await.unwrap(),
            swept.await.unwrap(),
        ]
    }

    // Nothing names the account but its mark, and no overlay of its tree is left.
    async fn assert_left_nothing(&self, owner: &str, round: u64) {
        let overlays = format!("select count(*) from sync.scopes where tree = 'b_{round:08x}'");
        let overlays: i64 =
            sqlx::query_scalar(AssertSqlSafe(overlays)).fetch_one(&self.pool).await.unwrap();
        assert_eq!(
            naming(&self.pool, owner).await,
            ["sync.erased_accounts"],
            "round {round}"
        );
        assert_eq!(overlays, 0, "round {round}");
    }
}

// The tables of `sync` and of the probe that hold the text, its bytes or its SHA-256, in any column.
pub(crate) async fn naming(pool: &PgPool, text: &str) -> Vec<String> {
    let tables = "select c.oid::regclass::text from pg_class c
         where c.relkind = 'r' and c.relnamespace in ('sync'::regnamespace, 'probe'::regnamespace)
         order by 1";
    let tables: Vec<String> = sqlx::query_scalar(tables).fetch_all(pool).await.unwrap();

    let mut naming = Vec::new();
    for table in tables {
        let holds = format!(
            "select exists (select from {table} t where t::text like '%' || $1 || '%'
                 or t::text like '%' || encode(convert_to($1, 'UTF8'), 'hex') || '%'
                 or t::text like '%' || encode(sha256(convert_to($1, 'UTF8')), 'hex') || '%')"
        );
        let held: bool =
            sqlx::query_scalar(AssertSqlSafe(holds)).bind(text).fetch_one(pool).await.unwrap();
        if held {
            naming.push(table);
        }
    }
    naming
}

// Two erasures in two processes against each thing the account, or another by it, does in one of them. First the
// two ends of every act, each whatever the load: the acts alone and answered, then the erasures; the erasures, then
// the acts. A push is admitted or refused `401`, a call and its resumption answer or are refused `internal`, a pull
// reads the tree alive or not found, Jane's mark is admitted or finds no tree, and the card's id is taken or free.
// Then 48 rounds of them all at once, each answer one the law allows. Whatever ran, nothing names the account after
// but its mark, and no overlay of its tree is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_erasure_against_everything_the_account_or_another_does_by_it_leaves_nothing_of_it() {
    with_database("erasure_races", async |options, pool| {
        let race = Race::new(&options, pool).await;

        race.eraser.seed("Owner 1", 1).await;
        let acts = race.acts("Owner 1", 1).await;
        let erasures = race.erasures("Owner 1").await;
        race.assert_left_nothing("Owner 1", 1).await;
        assert_eq!(
            [erasures.as_slice(), acts.as_slice()].concat(),
            [
                "erased",
                "erased",
                "200 ok",
                "ok",
                "ok",
                "rows",
                "200 ok",
                "200 id-taken",
                "swept"
            ]
        );

        race.eraser.seed("Owner 2", 2).await;
        let erasures = race.erasures("Owner 2").await;
        let acts = race.acts("Owner 2", 2).await;
        race.assert_left_nothing("Owner 2", 2).await;
        assert_eq!(
            [erasures.as_slice(), acts.as_slice()].concat(),
            [
                "erased",
                "erased",
                "401 unauthenticated",
                "refused internal",
                "refused internal",
                "not-found",
                "200 not-found",
                "200 ok",
                "swept"
            ]
        );

        // Each act's answers at once with the erasures: its two ends, and what else the law allows. A push held past
        // the lock timeout is told to come back and is sent again, and a transient erasure is made again, as the
        // platform does, so neither is among them.
        let lawful: [(&str, Vec<&str>); 9] = [
            ("erasure", vec!["erased"]),
            ("erasure again", vec!["erased"]),
            ("push", vec!["200 ok", "401 unauthenticated"]),
            // A call: its owner gate or its account's key held past the lock timeout is transient, and made again.
            (
                "call",
                vec!["ok", "refused internal", "transient lock timeout"],
            ),
            // Its resumption: transient alike; and after a call stopped past its first admit, its request is running
            // under a lease the test's fixed clock never ends.
            (
                "resumption",
                vec![
                    "ok",
                    "refused internal",
                    "refused request-running",
                    "transient lock timeout",
                ],
            ),
            // A pull: the tree alive, dead to its owner between the erasure's second act and its third, or purged.
            ("pull", vec!["rows", "gone", "not-found"]),
            ("mark", vec!["200 ok", "200 not-found"]),
            ("claim", vec!["200 id-taken", "200 ok"]),
            ("sweep", vec!["swept"]),
        ];
        let mut unlawful = Vec::new();
        for round in 3..=50_u64 {
            let owner = format!("Owner {round}");
            race.eraser.seed(&owner, round).await;
            let answers = race.raced(&owner, round).await;
            race.assert_left_nothing(&owner, round).await;

            for ((act, allowed), answer) in lawful.iter().zip(answers) {
                if !allowed.contains(&answer.as_str()) {
                    unlawful.push(format!("round {round}, {act}: {answer}"));
                }
            }
        }
        assert_eq!(unlawful, Vec::<String>::new());
    })
    .await;
}

// An erasure stopped before or after each of its store calls: the process ended there, whatever it had not
// committed is undone, and the next call, from another process, finishes it.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_erasure_cut_off_before_or_after_any_store_call_leaves_the_next_call_the_rest() {
    with_database("erasure_cut_off", async |options, pool| {
        let cut_off = Process::new(&options).await;
        let next = Process::beside(&options).await;

        cut_off.seed("Owner 0", 0).await;
        cut_off.watch.clear();
        cut_off.erases("Owner 0").await.unwrap();
        let calls = cut_off.watch.calls();

        let mut rounds = 0;
        for nth in 1..=calls.len() {
            for cut in [Cut::Before(nth), Cut::After(nth)] {
                rounds += 1;
                let owner = format!("Owner {rounds}");
                cut_off.seed(&owner, rounds).await;
                cut_off.watch.clear();

                let account = AccountId::new(&owner).unwrap();
                let erasing = cut_off.engine.engine().erase_account(&account);
                assert!(
                    cut_off.watch.cut_off(cut, erasing).await.is_none(),
                    "{cut:?}"
                );

                let mut calls = 0;
                while next.erases(&owner).await.unwrap() != "erased" {
                    calls += 1;
                    assert!(calls < 20, "{cut:?}");
                }
                assert_eq!(
                    naming(&pool, &owner).await,
                    ["sync.erased_accounts"],
                    "{cut:?}"
                );
            }
        }
        assert_eq!(
            calls,
            [
                "maintain",
                "accounts.lock",
                "replicas.lock_owned",
                "requests.lock_owned",
                "count_removals",
                "product.forget",
                "commit",
                "maintain",
                "scopes.find_owned",
                "rollback",
                "maintain",
                "scopes.lock_with_overlays",
                "commit",
                "maintain",
                "scopes.find_owned",
                "rollback",
                "maintain",
                "scopes.lock_with_overlays",
                "count_removals",
                "product.purge",
                "commit",
                "maintain",
                "scopes.lock_with_overlays",
                "count_removals",
                "product.purge",
                "commit",
            ]
        );
        assert_eq!(rounds, 52);
    })
    .await;
}

// 500 trees of 10,000 rows each, erased while Jane pushes a card a time: how long each act takes, and the
// longest any of her pushes waited.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measures an erasure of five million rows: run by hand with SYNC_TEST_DATABASE_URL"]
async fn an_erasure_of_500_trees_of_10000_rows_is_measured_beside_another_accounts_pushes() {
    with_database("erasure_measured", async |options, pool| {
        let eraser = Process::new(&options).await;
        let others = Process::beside(&options).await;
        let seeds = [
            "insert into sync.scopes (key, kind, owner, tree, governor_scope, governor_type, state, seq, counters, digest, open, clock_ms)
             select 'tree:b_' || lpad(to_hex(i), 8, '0'), 'tree', 'Big Doe', 'b_' || lpad(to_hex(i), 8, '0'),
                    'acct:Big Doe/probe', 'board', 'alive', 10000, '{}', sha256(''), false, 0
             from generate_series(1, 500) i",
            "insert into sync.scopes (key, kind, owner, tree, state, seq, counters, digest, open, clock_ms)
             select 'acct:Jane Doe/overlay/b_' || lpad(to_hex(i), 8, '0'), 'overlay', 'Jane Doe', 'b_' || lpad(to_hex(i), 8, '0'),
                    'alive', 1, '{}', sha256(''), false, 0
             from generate_series(1, 500, 50) i",
            "insert into sync.rows (scope_id, type, id, seq, state, wire, hash, rc, ru, boot, visible)
             select s.id, 'tag', convert_to('\"t' || n || '\"', 'UTF8'), n, 'present', '{}', sha256('{}'), 1, 1, true, true
             from sync.scopes s, lateral generate_series(1, 10000) n
             where s.owner = 'Big Doe'",
            "insert into sync.row_serials select scope_id, type, id, 'no', sha256(''), seq from sync.rows",
            "analyze",
        ];
        let seeding = Instant::now();
        for seed in seeds {
            sqlx::raw_sql(AssertSqlSafe(seed)).execute(&pool).await.unwrap();
        }
        let seeded = seeding.elapsed();

        let started = Instant::now();
        let erasing = eraser.erases("Big Doe");
        let mut waits = Vec::new();
        let mut n = 0;
        while !erasing.is_finished() {
            n += 1;
            let body = format!(
                r#"{{"replica": "rp_{:032x}", "account": "Jane Doe", "ackThrough": {}, "intents": [{{"n": {n}, "scope": "self/probe",
                    "d": [{{"t": "card", "id": "jane{n:04}", "born": "5000:0:r_bbbbbbbbbbbb", "life": ["alive", "5000:0:r_bbbbbbbbbbbb"],
                    "f": {{"title": ["Jane's task", "5000:0:r_bbbbbbbbbbbb"]}}}}]}}]}}"#,
                0x3000,
                n - 1
            );
            let pushed = Instant::now();
            let answer = others.pushes("Jane Doe", body).await.unwrap();
            waits.push((pushed.elapsed(), answer));
            sleep(Duration::from_millis(20)).await;
        }
        let erased = erasing.await.unwrap();
        let took = started.elapsed();
        let longest = waits.iter().map(|(waited, _)| *waited).max().unwrap_or_default();
        let answers: BTreeSet<&str> = waits.iter().map(|(_, answer)| answer.as_str()).collect();

        println!(
            "seeded in {seeded:?}; {erased} in {took:?}; {} pushes beside, the longest {longest:?}, answered {answers:?}",
            waits.len()
        );
        assert_eq!(naming(&pool, "Big Doe").await, ["sync.erased_accounts"]);
    })
    .await;
}

// Jane's change of her overlay is committed, its publication held, when John's erasure comes to kill his tree.
#[test]
fn an_erasure_waits_for_the_gate_of_an_overlays_owner_so_her_last_change_leaves_before_the_overlays_death()
 {
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
            "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}},
            "scopes": {
                "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
                    "digest": "00000000000000000000000000000000000000000000000000000000000000aa"},
                "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
                    "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"}},
            "rows": {
                "acct:John Doe/probe": [{"t": "board", "id": "b_00000001", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
                    "born": "2000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}],
                "tree:b_00000001": [{"t": "meta", "id": "meta", "f": {"visibility": ["public", "2500:0:srv"]},
                    "seq": 1, "rc": 1000, "ru": 1000}]}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let runtime = || Builder::new_current_thread().enable_time().build().unwrap();

    let publication = engine.hold_next_publication();
    let marked = {
        let engine = Arc::clone(&engine);
        let jane = AccountId::new("Jane Doe").unwrap();
        let replica = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000b").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let mark = Json::parse(
            br#"{"scope": "self/overlay/b_00000001", "d": [
                {"t": "mark", "id": "oak", "f": {"done": [true, "1000:0:r_bbbbbbbbbbbb"]}}]}"#,
        )
        .unwrap();
        thread::spawn(move || runtime().block_on(engine.admit(&jane, &replica, &mark)))
    };
    publication.wait_arrival(Duration::from_secs(5));
    watch.clear();

    let open_valve = Arc::new(tokio::sync::Mutex::new(()));
    watch.pause_after(1, "rolled back", open_valve);
    let erased = {
        let engine = Arc::clone(&engine);
        let john = AccountId::new("John Doe").unwrap();
        thread::spawn(move || runtime().block_on(engine.engine().erase_account(&john)))
    };
    runtime().block_on(watch.reach_pause());

    let calls_while_held = watch.calls();
    watch.clear();

    publication.release();
    let marked = marked.join().unwrap();
    let erased = erased.join().unwrap();
    let calls_after = watch.calls();

    assert_eq!(marked, ok(Seq::new(1).unwrap()));
    assert_eq!(
        erased.map(|removals| [removals.scopes(), removals.rows()]),
        Ok([3, 3])
    );
    assert_eq!(
        described(&engine.frames()),
        [
            "erasure of John Doe",
            "change acct:Jane Doe/overlay/b_00000001 at 1",
            "death acct:Jane Doe/overlay/b_00000001",
            "death tree:b_00000001",
            "death acct:Jane Doe/overlay/b_00000001",
            "death tree:b_00000001",
        ]
    );
    assert_eq!(
        calls_while_held,
        [
            "maintain",
            "accounts.lock",
            "replicas.lock_owned",
            "requests.lock_owned",
            "count_removals",
            "product.forget",
            "commit",
            "maintain",
            "scopes.find_owned",
            "rollback",
            "maintain",
            "scopes.lock_with_overlays",
            "rollback",
        ]
    );
    assert_eq!(
        calls_after,
        [
            "maintain",
            "scopes.lock_with_overlays",
            "commit",
            "maintain",
            "scopes.find_owned",
            "rollback",
            "maintain",
            "scopes.lock_with_overlays",
            "count_removals",
            "product.purge",
            "commit",
            "maintain",
            "scopes.lock_with_overlays",
            "count_removals",
            "product.purge",
            "commit",
        ]
    );
}

// Kate holds her gate as John's erasure locks his tree and her overlay, and then waits for the tree row it holds.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn over_postgres_an_erasure_meeting_a_held_owner_frees_the_tree_row_before_it_waits() {
    with_database("erasure_tree_row", async |options, pool| {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options,
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
            "accounts": {"John Doe": {"name": "John Doe"}, "Kate Roe": {"name": "Kate Roe"}},
            "scopes": {
                "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
                    "digest": "00000000000000000000000000000000000000000000000000000000000000aa"},
                "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
                    "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"},
                "acct:Kate Roe/overlay/b_00000001": {"kind": "overlay", "owner": "Kate Roe", "state": "alive", "seq": 1,
                    "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "tree:b_00000001"}},
            "rows": {
                "acct:John Doe/probe": [{"t": "board", "id": "b_00000001", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
                    "born": "2000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}],
                "tree:b_00000001": [{"t": "meta", "id": "meta", "f": {"visibility": ["public", "2500:0:srv"]},
                    "seq": 1, "rc": 1000, "ru": 1000}]}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let engine = Arc::new(engine.await.unwrap());

        let before_kates_write = Arc::new(tokio::sync::Mutex::new(()));
        let held_before_kates_write = Arc::clone(&before_kates_write).lock_owned().await;
        watch.pause("write", before_kates_write);
        let kates = {
            let engine = Arc::clone(&engine);
            let kate = AccountId::new("Kate Roe").unwrap();
            let replica = Origin::Replica {
                replica: ReplicaId::new("rp_0000000000000000000000000000000c").unwrap(),
                n: IntentNumber::new(1).unwrap(),
            };
            let mark = Json::parse(
                br#"{"scope": "self/overlay/b_00000001", "d": [
                    {"t": "mark", "id": "oak", "f": {"done": [true, "3000:0:r_cccccccccccc"]}}]}"#,
            )
            .unwrap();
            tokio::spawn(async move { engine.admit(&kate, &replica, &mark).await })
        };
        watch.reach_pause().await;

        let before_rollback = Arc::new(tokio::sync::Mutex::new(()));
        let held_before_rollback = Arc::clone(&before_rollback).lock_owned().await;
        watch.pause_after(1, "rollback", before_rollback);
        let erased = {
            let engine = Arc::clone(&engine);
            let john = AccountId::new("John Doe").unwrap();
            tokio::spawn(async move { engine.engine().erase_account(&john).await })
        };
        watch.reach_pause().await;

        drop(held_before_kates_write);
        lock_waiters(&pool, 1).await;

        drop(held_before_rollback);
        let kates = kates.await.unwrap();
        let erased = erased.await.unwrap();

        assert_eq!(kates, ok(Seq::new(2).unwrap()));
        assert_eq!(
            erased.map(|removals| [removals.scopes(), removals.rows()]),
            Ok([3, 3])
        );
        assert_eq!(
            described(&engine.frames()),
            [
                "erasure of John Doe",
                "change acct:Kate Roe/overlay/b_00000001 at 2",
                "death acct:Kate Roe/overlay/b_00000001",
                "death tree:b_00000001",
                "death acct:Kate Roe/overlay/b_00000001",
                "death tree:b_00000001",
            ]
        );
        assert_eq!(
            watch.calls(),
            [
                "write",
                "maintain",
                "accounts.lock",
                "replicas.lock_owned",
                "requests.lock_owned",
                "count_removals",
                "product.forget",
                "commit",
                "maintain",
                "scopes.find_owned",
                "rollback",
                "maintain",
                "scopes.lock_with_overlays",
                "rollback",
                "replicas.bind",
                "scopes.find",
                "scopes.lock",
                "scopes.lock",
                "rows.lock",
                "product.write",
                "commit",
                "maintain",
                "scopes.lock_with_overlays",
                "commit",
                "maintain",
                "scopes.find_owned",
                "rollback",
                "maintain",
                "scopes.lock_with_overlays",
                "count_removals",
                "product.purge",
                "commit",
                "maintain",
                "scopes.lock_with_overlays",
                "count_removals",
                "product.purge",
                "commit",
            ]
        );
    })
    .await;
}

// John's second act meets a new overlay owner's mark, committed and still publishing, at each of its attempts.
#[test]
fn an_erasure_meeting_a_new_overlay_owner_at_each_attempt_is_transient_and_the_next_call_finishes()
{
    let runtime = Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            four_owners_state(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let started = runtime.block_on(async { time::Instant::now() });
    let mark_committed_unpublished = |account: &str, replica: &str| {
        let valve = Arc::new(tokio::sync::Mutex::new(()));
        let held = runtime.block_on(Arc::clone(&valve).lock_owned());
        watch.pause("committed", valve);

        let engine = Arc::clone(&engine);
        let account = AccountId::new(account).unwrap();
        let replica = Origin::Replica {
            replica: ReplicaId::new(replica).unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let mark = Json::parse(
            br#"{"scope": "self/overlay/b_00000001", "d": [
                {"t": "mark", "id": "oak", "f": {"done": [true, "3000:0:r_bbbbbbbbbbbb"]}}]}"#,
        )
        .unwrap();
        let admission = runtime.spawn(async move { engine.admit(&account, &replica, &mark).await });
        settle(&runtime);
        (admission, held)
    };
    let erase_johns = || {
        let engine = Arc::clone(&engine);
        let john = AccountId::new("John Doe").unwrap();
        runtime.spawn(async move { engine.engine().erase_account(&john).await })
    };

    let (janes, janes_publication) =
        mark_committed_unpublished("Jane Doe", "rp_0000000000000000000000000000000b");
    let erased = erase_johns();
    settle(&runtime);

    let (kates, kates_publication) =
        mark_committed_unpublished("Kate Roe", "rp_0000000000000000000000000000000c");
    drop(janes_publication);
    settle(&runtime);

    let (lees, lees_publication) =
        mark_committed_unpublished("Lee Roe", "rp_0000000000000000000000000000000d");
    drop(kates_publication);
    settle(&runtime);

    let (mias, mias_publication) =
        mark_committed_unpublished("Mia Roe", "rp_0000000000000000000000000000000e");
    drop(lees_publication);
    settle(&runtime);
    drop(mias_publication);

    let marked = [janes, kates, lees, mias].map(|admission| runtime.block_on(admission).unwrap());
    let erased = runtime.block_on(erased).unwrap();
    let erased_again = runtime.block_on(erase_johns()).unwrap();
    let elapsed = runtime.block_on(async { started.elapsed() });

    let contended = ["Jane Doe", "Kate Roe", "Lee Roe", "Mia Roe"];
    let contended = contended.map(|owner| AccountId::new(owner).unwrap()).to_vec();
    let past_the_bound = StoreFault::Transient(TransientCause::Contended { contended });
    assert_eq!(
        marked,
        [
            ok(Seq::new(2).unwrap()),
            ok(Seq::new(1).unwrap()),
            ok(Seq::new(1).unwrap()),
            ok(Seq::new(1).unwrap())
        ]
    );
    assert_eq!(erased, Err(past_the_bound));
    assert_eq!(
        erased_again.map(|removals| [removals.scopes(), removals.rows()]),
        Ok([6, 6])
    );
    assert_eq!(elapsed, Duration::ZERO);
    assert_eq!(
        described(&engine.frames()),
        [
            "erasure of John Doe",
            "change acct:Jane Doe/overlay/b_00000001 at 2",
            "change acct:Kate Roe/overlay/b_00000001 at 1",
            "change acct:Lee Roe/overlay/b_00000001 at 1",
            "change acct:Mia Roe/overlay/b_00000001 at 1",
            "erasure of John Doe",
            "death acct:Jane Doe/overlay/b_00000001",
            "death acct:Kate Roe/overlay/b_00000001",
            "death acct:Lee Roe/overlay/b_00000001",
            "death acct:Mia Roe/overlay/b_00000001",
            "death tree:b_00000001",
            "death acct:Jane Doe/overlay/b_00000001",
            "death acct:Kate Roe/overlay/b_00000001",
            "death acct:Lee Roe/overlay/b_00000001",
            "death acct:Mia Roe/overlay/b_00000001",
            "death tree:b_00000001",
        ]
    );
}

// John's second act waits out Kate's gate, held by her publishing mark, without Jane's, learned and on a lower stripe.
#[test]
fn an_erasure_waits_for_a_contended_gate_holding_nothing_so_an_owner_it_learned_goes_on_meanwhile()
{
    let runtime = Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            state(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let started = runtime.block_on(async { time::Instant::now() });
    let janes_card = |id: &str| {
        let engine = Arc::clone(&engine);
        let jane = AccountId::new("Jane Doe").unwrap();
        let card = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "{id}", "born": null,
                "life": ["alive", null], "f": {{"title": ["Big task", null]}}}}]}}"#
        );
        let card = Json::parse(card.as_bytes()).unwrap();
        runtime.spawn(
            async move { engine.admit(&jane, &Origin::Server { request: None }, &card).await },
        )
    };

    // The stripes are numbered as owners are first asked for: Jane's first card puts hers below Kate's and John's.
    let first_card = runtime.block_on(janes_card("card0001")).unwrap();

    let valve = Arc::new(tokio::sync::Mutex::new(()));
    let kates_publication = runtime.block_on(Arc::clone(&valve).lock_owned());
    watch.pause("committed", valve);

    let kates = {
        let engine = Arc::clone(&engine);
        let kate = AccountId::new("Kate Roe").unwrap();
        let replica = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000c").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let mark = Json::parse(
            br#"{"scope": "self/overlay/b_00000001", "d": [
                {"t": "mark", "id": "oak", "f": {"done": [true, "3000:0:r_cccccccccccc"]}}]}"#,
        )
        .unwrap();
        runtime.spawn(async move { engine.admit(&kate, &replica, &mark).await })
    };
    settle(&runtime);

    let erased = {
        let engine = Arc::clone(&engine);
        let john = AccountId::new("John Doe").unwrap();
        runtime.spawn(async move { engine.engine().erase_account(&john).await })
    };
    settle(&runtime);

    let second_card = janes_card("card0002");
    settle(&runtime);
    let finished_while_kate_publishes = second_card.is_finished();
    drop(kates_publication);

    let second_card = runtime.block_on(second_card).unwrap();
    let kates = runtime.block_on(kates).unwrap();
    let erased = runtime.block_on(erased).unwrap();
    let elapsed = runtime.block_on(async { started.elapsed() });

    assert!(finished_while_kate_publishes);
    assert_eq!(
        [first_card, second_card, kates],
        [
            ok(Seq::new(2).unwrap()),
            ok(Seq::new(3).unwrap()),
            ok(Seq::new(2).unwrap())
        ]
    );
    assert_eq!(
        erased.map(|removals| [removals.scopes(), removals.rows()]),
        Ok([5, 3])
    );
    assert_eq!(elapsed, Duration::ZERO);
    assert_eq!(
        described(&engine.frames()),
        [
            "change acct:Jane Doe/probe at 2",
            "erasure of John Doe",
            "change acct:Jane Doe/probe at 3",
            "change acct:Kate Roe/overlay/b_00000001 at 2",
            "death acct:Jane Doe/overlay/b_00000001",
            "death acct:Kate Roe/overlay/b_00000001",
            "death tree:b_00000001",
            "death acct:Jane Doe/overlay/b_00000001",
            "death acct:Kate Roe/overlay/b_00000001",
            "death tree:b_00000001",
        ]
    );
}
