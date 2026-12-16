use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, PgPool};
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ProductName, TreeId};
use sync_core::json::Json;
use sync_core::row::Row;
use sync_core::seq::Seq;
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
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::store::{Batch, RowWrite, ScopeHead, Store, WriteTransaction};
use sync_server::runtimes::TokioRuntime;
use tokio::task::JoinHandle;
use tokio::time::sleep;

use crate::ProbeEngine;
use crate::database::with_database;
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

    fn erases(&self, owner: &str) -> JoinHandle<String> {
        let engine = Arc::clone(&self.engine);
        let owner = AccountId::new(owner).unwrap();
        tokio::spawn(async move {
            match engine.engine().erase_account(&owner).await {
                Ok(_) => "erased".to_string(),
                Err(fault) => format!("failed: {fault}"),
            }
        })
    }

    // A push of the account's, signed in on a session of its own, as `<status> <first result or error>`.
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
            let answer = push.run(&received, server_now).await.unwrap();

            let status = answer.status().get();
            let body = Json::parse(answer.body().as_str().as_bytes()).unwrap();
            let Some(results) = body.get("results") else {
                return format!("{status} {}", body.get("error").unwrap().as_str().unwrap());
            };
            let first = &results.as_array().unwrap()[0];
            let answer = first.get("result").unwrap_or(first);
            let code = answer.get("code").and_then(Json::as_str).unwrap_or("ok");
            format!("{status} {code}")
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
    // answer's status and code, as the seq it ends at says only whether the account's push came first.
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
                    Err(error) => error.to_string(),
                };
                answers.push(answer);
            }
            [answers[0].clone(), answers[1].clone()]
        })
    }

    // The account's pull of its tree from its start: the page's kind.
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

            let answer = Json::parse(answer.body().as_str().as_bytes()).unwrap();
            let page = &answer.get("pages").unwrap().as_array().unwrap()[0];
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

// Two erasures in two processes against each thing the account, or another by it, does in one of them, all at
// once: the erasures first in even rounds and the rest first in odd ones, after a pause that doubles from 1 ms
// to 256 ms and again, so the race meets each act however fast the store answers. Whatever ran, nothing names the account after but its mark, no overlay of its tree is left, and each
// ends in one of two states, as it came before the erasure's act or after it: a push is admitted or refused
// `401`, a call and its resumption answer or are refused `internal`, Jane's mark is admitted or finds no tree,
// and the card's id is taken or free. A pull reads the tree alive, dead between the two acts, or gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_erasure_against_everything_the_account_or_another_does_by_it_leaves_nothing_of_it() {
    with_database("erasure_races", async |options, pool| {
        let eraser = Process::new(&options).await;
        let others = Process::beside(&options).await;

        let mut ends: [BTreeSet<String>; 8] = Default::default();
        let mut pulls = BTreeSet::new();
        for round in 1..=48_u64 {
            let owner = format!("Owner {round}");
            eraser.seed(&owner, round).await;
            let pause = Duration::from_millis(1 << (round % 9));

            let erasing = async {
                if round % 2 == 1 {
                    sleep(pause).await;
                }
                (eraser.erases(&owner), others.erases(&owner))
            };
            let racing = async {
                if round % 2 == 0 {
                    sleep(pause).await;
                }
                (
                    others.pushes_first(&owner, round),
                    others.calls(&owner, round),
                    others.pulls(&owner, round),
                    others.marks(round),
                    others.claims(round),
                    others.sweeps(),
                )
            };
            let ((erased, again), (pushed, called, pulled, marked, claimed, swept)) =
                tokio::join!(erasing, racing);
            let [called, resumed] = called.await.unwrap();
            let answers = [
                erased.await.unwrap(),
                again.await.unwrap(),
                pushed.await.unwrap(),
                called,
                resumed,
                marked.await.unwrap(),
                claimed.await.unwrap(),
                swept.await.unwrap(),
            ];
            for (end, answer) in ends.iter_mut().zip(answers) {
                end.insert(answer);
            }
            pulls.insert(pulled.await.unwrap());

            let overlays = format!("select count(*) from sync.scopes where tree = 'b_{round:08x}'");
            let overlays: i64 =
                sqlx::query_scalar(AssertSqlSafe(overlays)).fetch_one(&pool).await.unwrap();
            assert_eq!(
                naming(&pool, &owner).await,
                ["sync.erased_accounts"],
                "round {round}"
            );
            assert_eq!(overlays, 0, "round {round}");
        }

        let ends: Vec<Vec<String>> = ends.map(|end| end.into_iter().collect()).into();
        assert_eq!(
            ends,
            [
                vec!["erased"],
                vec!["erased"],
                vec!["200 ok", "401 unauthenticated"],
                vec!["ok", "refused internal"],
                vec!["ok", "refused internal"],
                vec!["200 not-found", "200 ok"],
                vec!["200 id-taken", "200 ok"],
                vec!["swept"],
            ]
        );
        let read = BTreeSet::from([
            "gone".to_string(),
            "not-found".to_string(),
            "rows".to_string(),
        ]);
        assert!(pulls.is_subset(&read), "{pulls:?}");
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
