use std::collections::BTreeSet;
use std::ops::RangeFrom;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::join_all;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_core::clock::EpochMs;
use sync_core::digest::AccountMark;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::errors::{CallError, StoreFault, TransientCause};
use sync_server::ports::product::Origin;
use sync_server::runtimes::TokioRuntime;
use tokio::task::JoinHandle;

use crate::database::with_database;
use crate::watched::Watch;
use crate::{ProbeEngine, Unanswered};

// One process admitting any account's intents, beside others over the same database.
struct Server {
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

impl Server {
    // The first process, over an empty database it migrates and seeds.
    async fn new(options: &PgConnectOptions, state: &str) -> Self {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options.clone(),
            state,
            EpochMs::new(1_000_000).unwrap(),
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
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let engine = Arc::new(engine.await.unwrap());
        Self { engine, watch }
    }

    // `ok`, the code that refused the intent, or why it was not answered.
    fn admits(&self, account: &str, intent: &str) -> JoinHandle<String> {
        let engine = Arc::clone(&self.engine);
        let account = AccountId::new(account).unwrap();
        let intent = Json::parse(intent.as_bytes()).unwrap();
        tokio::spawn(async move {
            match engine.admit(&account, &Origin::Server { request: None }, &intent).await {
                Ok(admitted) => {
                    let result = admitted.to_json();
                    let answer = result.get("code").or(result.get("s")).and_then(Json::as_str);
                    answer.unwrap().to_string()
                }
                Err(unanswered) => format!("{unanswered:?}"),
            }
        })
    }

    // `admits`, made again while it waits past the lock timeout for an id another claim holds, as its caller would.
    async fn claims(&self, account: &str, intent: &str) -> String {
        let account = AccountId::new(account).unwrap();
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let origin = Origin::Server { request: None };

        let mut admitted = self.engine.admit(&account, &origin, &intent).await;
        for _ in 0..10 {
            let Err(Unanswered::Server(CallError::Transient(StoreFault::Transient(
                TransientCause::LockTimeout(_),
            )))) = admitted
            else {
                break;
            };
            admitted = self.engine.admit(&account, &origin, &intent).await;
        }

        match admitted {
            Ok(admitted) => {
                let result = admitted.to_json();
                let answer = result.get("code").or(result.get("s")).and_then(Json::as_str);
                answer.unwrap().to_string()
            }
            Err(unanswered) => format!("{unanswered:?}"),
        }
    }

    // The advisory locks an intent holds whole at its commit besides its account's, on a server with no other work.
    async fn locks_at_commit(&self, account: &str, intent: &str, pool: &PgPool) -> i64 {
        let valve = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        self.watch.pause("commit", valve);

        let admitted = self.admits(account, intent);
        self.watch.reach_pause().await;
        let account_key = AccountMark::new(&AccountId::new(account).unwrap()).lock_key();
        let held_locks = "select count(*) from pg_locks
                          where locktype = 'advisory' and mode = 'ExclusiveLock'
                            and database = (select oid from pg_database where datname = current_database())
                            and ((classid::bigint << 32) | objid::bigint) <> $1";
        let locks = sqlx::query_scalar(held_locks).bind(account_key).fetch_one(pool).await.unwrap();

        drop(held);
        assert_eq!(admitted.await.unwrap(), "ok");
        locks
    }
}

// The accounts `<name> <n>` of one server, each with its own intent on the ids of round n.
struct Side<'a> {
    server: &'a Server,
    name: &'static str,
    intent: fn(usize) -> String,
}

impl<'a> Side<'a> {
    fn new(server: &'a Server, name: &'static str, intent: fn(usize) -> String) -> Self {
        Self {
            server,
            name,
            intent,
        }
    }

    fn admits(&self, n: usize) -> JoinHandle<String> {
        self.server.admits(&format!("{} {n}", self.name), &(self.intent)(n))
    }

    // A round for each store call of this side's intent: it is held before that call while the other side's
    // runs until it ends or waits for a lock. The answers, each with the calls it held at.
    async fn race(
        &self,
        other: &Side<'_>,
        rounds: &mut RangeFrom<usize>,
        pool: &PgPool,
    ) -> Vec<String> {
        self.server.watch.clear();
        self.admits(rounds.start).await.unwrap();
        rounds.next();

        let mut raced: Vec<(String, Vec<&str>)> = Vec::new();
        for call in self.server.watch.calls() {
            let calls_before = raced.iter().flat_map(|(_, calls)| calls);
            let passes = calls_before.filter(|before| **before == call).count();
            let valve = Arc::new(tokio::sync::Mutex::new(()));
            let shut = Arc::clone(&valve).lock_owned().await;
            let n = rounds.start;
            rounds.next();

            self.server.watch.pause_after(passes, call, valve);
            let held = self.admits(n);
            self.server.watch.reach_pause().await;

            let passing = other.admits(n);
            let waiters = "select count(*) from pg_stat_activity
                           where datname = current_database() and wait_event_type = 'Lock'";
            let mut waits = false;
            while !passing.is_finished() && !waits {
                let waiting: i64 = sqlx::query_scalar(waiters).fetch_one(pool).await.unwrap();
                waits = waiting > 0;
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            drop(shut);

            let held = held.await.unwrap();
            let passing = passing.await.unwrap();
            let wait = if waits { " after a wait" } else { "" };
            let answers = format!("{} {held}, {} {passing}{wait}", self.name, other.name);
            match raced.last_mut() {
                Some((last, calls)) if *last == answers => calls.push(call),
                Some(_) | None => raced.push((answers, vec![call])),
            }
        }

        let raced = raced.iter().map(|(answers, calls)| {
            let last = calls.last().unwrap();
            format!("{answers}: from {} to {last}", calls[0])
        });
        raced.collect()
    }
}

// Global ids that more than one scope holds, alive, dead or spent.
async fn held_twice(pool: &PgPool) -> Vec<String> {
    let twice = "select type || ' ' || convert_from(id, 'utf8') from sync.rows
                 where type in ('board', 'card', 'run', 'lap')
                 group by type, id having count(*) > 1 order by 1";
    sqlx::query_scalar(twice).fetch_all(pool).await.unwrap()
}

fn create_card(n: usize) -> String {
    format!(
        r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "card{n:04}", "born": null,
            "life": ["alive", null], "f": {{"title": ["Big task", null]}}}}]}}"#
    )
}

fn delete_card(n: usize) -> String {
    format!(
        r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "card{n:04}", "born": "1000:0:r_aaaaaaaaaaaa",
            "life": ["dead", null]}}]}}"#
    )
}

fn start_run(n: usize) -> String {
    format!(
        r#"{{"scope": "self/probe", "cmd": {{"name": "probe.start",
            "args": {{"id": "run{n:05}", "startedAt": 1000, "join": false}}}}}}"#
    )
}

fn sprout_board(n: usize) -> String {
    format!(
        r#"{{"scope": "self/probe", "cmd": {{"name": "probe.sprout",
            "args": {{"board": "b_000000aa", "tag": "oak", "child": "b_{n:08}"}}}}}}"#
    )
}

fn create_board(n: usize) -> String {
    format!(
        r#"{{"scope": "self/probe", "d": [{{"t": "board", "id": "b_{n:08}", "born": null, "life": ["alive", null]}}]}}"#
    )
}

fn restore_card(n: usize) -> String {
    format!(
        r#"{{"scope": "self/probe", "cmd": {{"name": "probe.restore", "args": {{"expectedEpoch": "ep-1", "operations": [
            {{"kind": "createRecord", "t": "card", "id": "card{n:04}", "values": {{"f": {{"title": "Big task"}}}}}}]}}}}}}"#
    )
}

fn create_lap(n: usize) -> String {
    format!(
        r#"{{"scope": "self/probe", "d": [{{"t": "lap", "id": "lap{n:05}", "born": null, "life": ["alive", null],
            "f": {{"runId": ["run{n:05}", null], "at": [2000, null]}}}}]}}"#
    )
}

fn delete_held_card(n: usize) -> String {
    format!(
        r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "card{n:04}", "born": "900:0:srv", "life": ["dead", null]}}]}}"#
    )
}

fn delete_held_run(n: usize) -> String {
    format!(
        r#"{{"scope": "self/probe", "d": [{{"t": "run", "id": "run{n:05}", "born": "900:0:srv", "life": ["dead", null]}}]}}"#
    )
}

fn delete_held_board(n: usize) -> String {
    format!(
        r#"{{"scope": "self/probe", "d": [{{"t": "board", "id": "b_{n:08}", "born": "900:0:srv", "life": ["dead", null]}}]}}"#
    )
}

// Accounts `John <n>` who hold a card, a run with its lap and a board, beside `Jane <n>` who hold nothing.
fn holders(count: usize) -> String {
    let accounts = (0..count).flat_map(|n| [format!("John {n}"), format!("Jane {n}")]);
    let accounts = accounts.map(|name| format!(r#""{name}": {{"name": "{name}"}}"#));
    let accounts: Vec<String> = accounts.collect();

    let digest = "0".repeat(64);
    let scopes = (0..count).map(|n| {
        format!(
            r#""acct:John {n}/probe": {{"kind": "product", "owner": "John {n}", "state": "alive", "seq": 1,
                "counters": {{"card": 1}}, "digest": "{digest}"}},
            "tree:b_{n:08}": {{"kind": "tree", "owner": "John {n}", "state": "alive", "seq": 0,
                "counters": {{}}, "digest": "{digest}", "governedBy": "acct:John {n}/probe#board#b_{n:08}"}}"#
        )
    });
    let scopes: Vec<String> = scopes.collect();

    let held =
        r#""life": ["alive", "900:0:srv"], "born": "900:0:srv", "seq": 1, "rc": 900, "ru": 900"#;
    let rows = (0..count).map(|n| {
        format!(
            r#""acct:John {n}/probe": [
                {{"t": "board", "id": "b_{n:08}", {held}}},
                {{"t": "card", "id": "card{n:04}", "f": {{"title": ["Big task", "900:0:srv"]}}, {held}}},
                {{"t": "run", "id": "run{n:05}", "f": {{"startedAt": [900, "900:0:srv"]}}, {held}}},
                {{"t": "lap", "id": "lap{n:05}", "f": {{"runId": ["run{n:05}", "900:0:srv"], "at": [900, "900:0:srv"]}},
                    "v": {{"no": 1}}, {held}}}]"#
        )
    });
    let rows: Vec<String> = rows.collect();

    format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 1000, "counter": 0}}, "accounts": {{{}}}, "scopes": {{{}}}, "rows": {{{}}}}}"#,
        accounts.join(", "),
        scopes.join(", "),
        rows.join(", ")
    )
}

// Accounts by these names, no scope of theirs standing yet.
fn newcomers(names: &[String]) -> String {
    let accounts = names.iter().map(|name| format!(r#""{name}": {{"name": "{name}"}}"#));
    let accounts: Vec<String> = accounts.collect();
    format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 0, "counter": 0}}, "accounts": {{{}}}}}"#,
        accounts.join(", ")
    )
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn two_scopes_claiming_one_fresh_id_give_it_to_one_of_them_wherever_the_other_is_held() {
    with_database("claims", async |options, pool| {
        let names = (0..120).flat_map(|n| [format!("Jane {n}"), format!("John {n}")]);
        let names: Vec<String> = names.collect();
        let first = Server::new(&options, &newcomers(&names)).await;
        let second = Server::beside(&options).await;
        let jane = |intent| Side::new(&first, "Jane", intent);
        let john = |intent| Side::new(&second, "John", intent);

        let claims = [
            (jane(create_card), john(create_card)),
            (jane(delete_card), john(create_card)),
            (jane(create_card), john(delete_card)),
            (jane(restore_card), john(create_card)),
            (jane(start_run), john(start_run)),
            (jane(sprout_board), john(sprout_board)),
            (jane(create_board), john(create_board)),
            (jane(sprout_board), john(create_board)),
        ];
        let mut rounds = 0..;
        let mut raced = Vec::new();
        for (held, other) in &claims {
            raced.extend(held.race(other, &mut rounds, &pool).await);
        }

        assert_eq!(held_twice(&pool).await, Vec::<String>::new());
        assert_eq!(
            raced,
            [
                "Jane id-taken, John ok: from write to rows.lock_ids",
                "Jane ok, John id-taken after a wait: from rows.find_holders to commit",
                "Jane ok, John ok: from write to rows.lock_ids",
                "Jane ok, John id-taken after a wait: from rows.find_holders to commit",
                "Jane id-taken, John ok: from write to rows.lock_ids",
                "Jane ok, John ok after a wait: from rows.find_holders to commit",
                "Jane ok, John ok: from write to rows.lock_ids",
                "Jane ok, John id-taken after a wait: from rows.find_holders to commit",
                "Jane id-taken, John ok: from write to rows.lock_ids",
                "Jane ok, John id-taken after a wait: from rows.find_holders to commit",
                "Jane id-taken, John ok: from write to rows.lock_ids",
                "Jane ok, John id-taken after a wait: from rows.find_holders to commit",
                "Jane id-taken, John ok: from write to rows.lock_ids",
                "Jane ok, John id-taken after a wait: from rows.find_holders to commit",
                "Jane id-taken, John ok: from write to rows.lock_ids",
                "Jane ok, John id-taken after a wait: from rows.find_holders to commit",
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_claim_never_wins_an_id_its_holder_deletes_meanwhile_and_neither_waits_for_the_other() {
    with_database("claims_deleted", async |options, pool| {
        let first = Server::new(&options, &holders(120)).await;
        let second = Server::beside(&options).await;
        let jane = |intent| Side::new(&first, "Jane", intent);
        let john = |intent| Side::new(&second, "John", intent);

        let deletes = [
            (jane(create_card), john(delete_held_card)),
            (jane(delete_card), john(delete_held_card)),
            (jane(create_lap), john(delete_held_run)),
            (jane(create_board), john(delete_held_board)),
            (jane(sprout_board), john(delete_held_board)),
        ];
        let mut rounds = 0..;
        let mut raced = Vec::new();
        for (claim, delete) in &deletes {
            raced.extend(claim.race(delete, &mut rounds, &pool).await);
            raced.extend(delete.race(claim, &mut rounds, &pool).await);
        }

        assert_eq!(held_twice(&pool).await, Vec::<String>::new());
        assert_eq!(
            raced,
            [
                "Jane id-taken, John ok: from write to rollback",
                "John ok, Jane id-taken: from write to commit",
                "Jane ok, John ok: from write to commit",
                "John ok, Jane ok: from write to commit",
                "Jane id-taken, John ok: from write to rollback",
                "John ok, Jane id-taken: from write to commit",
                "Jane id-taken, John ok: from write to rollback",
                "John ok, Jane id-taken: from write to commit",
                "Jane id-taken, John ok: from write to rollback",
                "John ok, Jane id-taken: from write to commit",
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_intent_locks_the_ids_it_claims_and_none_its_scope_holds() {
    with_database("claims_counted", async |options, pool| {
        let server = Server::new(&options, &newcomers(&["John Doe".to_string()])).await;
        let twenty = |delta: fn(usize) -> String| {
            let deltas: Vec<String> = (0..20).map(delta).collect();
            format!(r#"{{"scope": "self/probe", "d": [{}]}}"#, deltas.join(", "))
        };
        let created_laps = twenty(|n| {
            format!(
                r#"{{"t": "lap", "id": "lap{n:05}", "born": null, "life": ["alive", null],
                    "f": {{"runId": ["run00001", null], "at": [2000, null]}}}}"#
            )
        });
        let moved_laps = twenty(|n| {
            format!(r#"{{"t": "lap", "id": "lap{n:05}", "born": "1000000:2:srv", "f": {{"at": [3000, null]}}}}"#)
        });
        let absent_cards = twenty(|n| {
            format!(r#"{{"t": "card", "id": "card{n:04}", "born": "2000:0:srv", "life": ["dead", null]}}"#)
        });
        let dead_run = r#"{"scope": "self/probe", "d": [{"t": "run", "id": "run00001", "born": "1000000:1:srv", "life": ["dead", null]}]}"#;
        let branch = r#"{"scope": "self/probe", "cmd": {"name": "probe.branch", "args": {"parent": "b_00000001", "child": "b_00000002", "title": "Big plan"}}}"#;
        let dead_board = r#"{"scope": "self/probe", "d": [{"t": "board", "id": "b_00000001", "born": "1000000:0:srv", "life": ["dead", null]}]}"#;

        let intents = [
            ("a board created", create_board(1)),
            ("a run started", start_run(1)),
            ("20 laps created in it", created_laps),
            ("20 laps written to", moved_laps),
            ("the run deleted with its 20 laps", dead_run.to_string()),
            ("20 absent cards deleted", absent_cards.clone()),
            ("the 20 spent cards deleted again", absent_cards),
            ("a board branched off it", branch.to_string()),
            ("the first board deleted", dead_board.to_string()),
        ];
        let mut counted = Vec::new();
        for (name, intent) in intents {
            counted.push((name, server.locks_at_commit("John Doe", &intent, &pool).await));
        }

        assert_eq!(
            counted,
            [
                ("a board created", 1),
                ("a run started", 1),
                ("20 laps created in it", 20),
                ("20 laps written to", 0),
                ("the run deleted with its 20 laps", 0),
                ("20 absent cards deleted", 20),
                ("the 20 spent cards deleted again", 0),
                ("a board branched off it", 1),
                ("the first board deleted", 0),
            ]
        );
    })
    .await;
}

// Eight accounts on two servers claim four of six shared ids forty times: each id goes to one, and none deadlocks.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn many_scopes_claiming_the_same_few_ids_at_once_leave_each_to_one_and_never_deadlock() {
    with_database("claims_crowd", async |options, pool| {
        let names: Vec<String> = (0..8).map(|n| format!("Worker {n}")).collect();
        let servers = [
            Server::new(&options, &newcomers(&names)).await,
            Server::beside(&options).await,
        ];

        for (worker, name) in names.iter().enumerate() {
            assert_eq!(servers[0].admits(name, &start_run(worker)).await.unwrap(), "ok");
        }

        let mut answers = BTreeSet::new();
        for round in 0..40 {
            let claims = names.iter().enumerate().map(|(worker, name)| {
                let skipped = (round + worker) % 6;
                let mut ids: Vec<usize> = (0..6).filter(|id| id % 3 != skipped % 3).collect();
                if (round + worker) % 2 == 0 {
                    ids.reverse();
                }

                let creates = (round / 2 + worker) % 3 > 0;
                let laps = ids.iter().map(|id| {
                    let id = round * 10 + id;
                    if creates {
                        return format!(
                            r#"{{"t": "lap", "id": "lap{id:05}", "born": null, "life": ["alive", null],
                                "f": {{"runId": ["run{worker:05}", null], "at": [2000, null]}}}}"#
                        );
                    }
                    format!(
                        r#"{{"t": "lap", "id": "lap{id:05}", "born": "900:0:srv", "life": ["dead", null]}}"#
                    )
                });
                let laps: Vec<String> = laps.collect();
                let intent = format!(r#"{{"scope": "self/probe", "d": [{}]}}"#, laps.join(", "));
                let server = &servers[worker % 2];
                async move { server.claims(name, &intent).await }
            });
            let claims: Vec<_> = claims.collect();
            answers.extend(join_all(claims).await);
        }

        let expected = ["id-taken", "ok"].map(str::to_string);
        assert_eq!(answers, BTreeSet::from(expected));
        assert_eq!(held_twice(&pool).await, Vec::<String>::new());
    })
    .await;
}
