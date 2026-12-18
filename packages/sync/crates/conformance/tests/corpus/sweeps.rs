use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::postgres::InPostgres;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::relay::Break;
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, RecordId, RecordKey, ReplicaId, RequestId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::seq::IntentNumber;
use sync_memory::state::ServerState;
use sync_memory::tables::Tables;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::rules::ProbeRules;
use sync_probe::tables::ProbeTables;
use sync_server::actions::sweep::{Pass, Sweep};
use sync_server::ports::store::{
    Batch, Replica, ReplicaRepository, Request, RequestKey, RequestPart, ResultKey, RowRepository,
    Store, StoredResult, WriteTransaction,
};
use sync_server::retention::ScopeRetention;

use crate::database::with_database;
use crate::swept::told;

// A store at 40,000,000,000 ms, when a replica last seen before 8,377,600,000 is past its horizon, a
// request started before 32,224,000,000 and a scope dead before 37,408,000,000. All of Jane's scopes and
// one of John's trees are dead, each scope holding every kind of entry it can.
fn aged() -> Json {
    let state = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
        "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}},
        "scopes": {
            "acct:Jane Doe/overlay/b_00000001": {"kind": "overlay", "owner": "Jane Doe", "state": "dead", "deadAt": 37407999999, "seq": 2,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000aa", "governedBy": "tree:b_00000001"},
            "acct:Jane Doe/probe": {"kind": "product", "owner": "Jane Doe", "state": "dead", "deadAt": 37407999998, "seq": 5,
                "counters": {"card": 1}, "digest": "00000000000000000000000000000000000000000000000000000000000000bb"},
            "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 5,
                "counters": {"card": 1}, "digest": "00000000000000000000000000000000000000000000000000000000000000cc"},
            "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "dead", "deadAt": 37407999997, "seq": 3,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000dd", "governedBy": "acct:John Doe/probe#board#b_00000001"},
            "tree:b_00000002": {"kind": "tree", "owner": "John Doe", "state": "dead", "deadAt": 37408000000, "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000ee", "governedBy": "acct:John Doe/probe#board#b_00000002"},
            "tree:b_00000003": {"kind": "tree", "owner": "John Doe", "state": "dead", "deadAt": 37408000001, "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000ff", "governedBy": "acct:John Doe/probe#board#b_00000003"}},
        "rows": {
            "acct:Jane Doe/overlay/b_00000001": [
                {"t": "mark", "id": "oak", "x": {"memo": {"text": "Big task, done", "rev": 2, "merged": false}}, "seq": 2, "rc": 1000, "ru": 2000}],
            "acct:Jane Doe/probe": [
                {"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "lap", "id": "lap00001", "life": ["alive", "1200:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["run00001", "1200:0:r_aaaaaaaaaaaa"]}, "v": {"no": 1}, "seq": 3, "rc": 1200, "ru": 1200},
                {"t": "run", "id": "run00001", "life": ["alive", "1100:0:r_aaaaaaaaaaaa"], "born": "1100:0:r_aaaaaaaaaaaa",
                    "f": {"startedAt": [1100, "1100:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1100, "ru": 1100}],
            "acct:John Doe/probe": [
                {"t": "card", "id": "card0003", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "f": {"title": ["Small task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "lap", "id": "lap00002", "life": ["alive", "1200:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["run00002", "1200:0:r_aaaaaaaaaaaa"]}, "v": {"no": 1}, "seq": 3, "rc": 1200, "ru": 1200},
                {"t": "run", "id": "run00002", "life": ["alive", "1100:0:r_aaaaaaaaaaaa"], "born": "1100:0:r_aaaaaaaaaaaa",
                    "f": {"startedAt": [1100, "1100:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1100, "ru": 1100}],
            "tree:b_00000001": [
                {"t": "meta", "id": "meta", "f": {"title": ["Plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "tag", "id": "elm", "life": ["dead", "1300:0:r_aaaaaaaaaaaa"], "born": "1100:0:r_aaaaaaaaaaaa",
                    "f": {"label": ["Elm", "1100:0:r_aaaaaaaaaaaa"]}, "seq": 3, "rc": 1100, "ru": 1300},
                {"t": "tag", "id": "oak", "life": ["alive", "1200:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {"label": ["Oak", "1200:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1200, "ru": 1200}],
            "tree:b_00000002": [
                {"t": "meta", "id": "meta", "f": {"title": ["Second plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}],
            "tree:b_00000003": [
                {"t": "meta", "id": "meta", "f": {"title": ["Third plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}]},
        "spent": {
            "acct:Jane Doe/probe": [{"t": "card", "id": "card0002", "born": "1000:0:r_aaaaaaaaaaaa", "lifeStamp": "1400:0:r_aaaaaaaaaaaa", "seq": 5}],
            "acct:John Doe/probe": [{"t": "card", "id": "card0004", "born": "1000:0:r_aaaaaaaaaaaa", "lifeStamp": "1400:0:r_aaaaaaaaaaaa", "seq": 5}]},
        "revisions": {"acct:Jane Doe/overlay/b_00000001": [{"t": "mark", "id": "oak", "field": "memo", "rev": 1, "text": "Big task"}]},
        "product": {
            "branches": {
                "acct:Jane Doe/probe": {"b_00000009": {"parent": "b_00000008", "title": "Plan"}},
                "acct:John Doe/probe": {"b_00000002": {"parent": "b_00000001", "title": "Plan"}}},
            "copies": {"acct:Jane Doe/probe": {"b_00000009": "b_00000008"}, "acct:John Doe/probe": {"b_00000003": "b_00000001"}},
            "receipts": {"acct:Jane Doe/probe": {"run00001": "run00001"}, "acct:John Doe/probe": {"run00002": "run00002"}}}}"#;
    Json::parse(state.as_bytes()).unwrap()
}

// What every sweep of that store leaves at that time.
fn swept_once() -> Json {
    let state = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
        "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}},
        "scopes": {
            "acct:Jane Doe/overlay/b_00000001": {"kind": "overlay", "owner": "Jane Doe", "state": "purged", "deadAt": 37407999999, "seq": 2,
                "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000", "governedBy": "tree:b_00000001"},
            "acct:Jane Doe/probe": {"kind": "product", "owner": "Jane Doe", "state": "purged", "deadAt": 37407999998, "seq": 5,
                "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"},
            "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 5,
                "counters": {"card": 1}, "digest": "00000000000000000000000000000000000000000000000000000000000000cc"},
            "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "purged", "deadAt": 37407999997, "seq": 3,
                "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000", "governedBy": "acct:John Doe/probe#board#b_00000001"},
            "tree:b_00000002": {"kind": "tree", "owner": "John Doe", "state": "dead", "deadAt": 37408000000, "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000ee", "governedBy": "acct:John Doe/probe#board#b_00000002"},
            "tree:b_00000003": {"kind": "tree", "owner": "John Doe", "state": "dead", "deadAt": 37408000001, "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000ff", "governedBy": "acct:John Doe/probe#board#b_00000003"}},
        "rows": {
            "acct:John Doe/probe": [
                {"t": "card", "id": "card0003", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "f": {"title": ["Small task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "lap", "id": "lap00002", "life": ["alive", "1200:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["run00002", "1200:0:r_aaaaaaaaaaaa"]}, "v": {"no": 1}, "seq": 3, "rc": 1200, "ru": 1200},
                {"t": "run", "id": "run00002", "life": ["alive", "1100:0:r_aaaaaaaaaaaa"], "born": "1100:0:r_aaaaaaaaaaaa",
                    "f": {"startedAt": [1100, "1100:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1100, "ru": 1100}],
            "tree:b_00000002": [
                {"t": "meta", "id": "meta", "f": {"title": ["Second plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}],
            "tree:b_00000003": [
                {"t": "meta", "id": "meta", "f": {"title": ["Third plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}]},
        "spent": {"acct:John Doe/probe": [{"t": "card", "id": "card0004", "born": "1000:0:r_aaaaaaaaaaaa", "lifeStamp": "1400:0:r_aaaaaaaaaaaa", "seq": 5}]},
        "product": {
            "branches": {"acct:John Doe/probe": {"b_00000002": {"parent": "b_00000001", "title": "Plan"}}},
            "copies": {"acct:John Doe/probe": {"b_00000003": "b_00000001"}},
            "receipts": {"acct:John Doe/probe": {"run00002": "run00002"}}}}"#;
    Json::parse(state.as_bytes()).unwrap()
}

fn at(ms: u64) -> EpochMs {
    EpochMs::new(ms).unwrap()
}

// John's replicas by their number and when each was last seen, two results to each, and his requests by
// their name and when each started, done with a part.
fn put_calls(batch: &mut Batch, replicas: &[(u64, u64)], requests: &[(&str, u64)]) {
    let john = AccountId::new("John Doe").unwrap();
    let answer = Json::parse(br#"{"s": "ok", "seq": 1}"#).unwrap();
    let digest = PayloadDigest::new(&Canonical::new(&answer));

    for (number, last_seen) in replicas {
        let id = ReplicaId::new(&format!("rp_{number:032x}")).unwrap();
        let second = IntentNumber::new(2).unwrap();
        batch.put_replica(Replica::new(id, john.clone(), at(*last_seen)).with_last_n(second));
        for n in [IntentNumber::FIRST, second] {
            let key = ResultKey::new(id, n);
            batch.put_result(StoredResult::new(key, digest, Some(answer.clone()), 0));
        }
    }

    for (name, started_at) in requests {
        let key = RequestKey::new(john.clone(), RequestId::new(name).unwrap());
        let request = Request::new(key, digest, at(*started_at));
        let request = request.with_part(RequestPart::new(1, answer.clone()));
        batch.put_request(request.done(answer.clone()));
    }
}

// One store that a test ages and sweeps, as the engine over it does. A state names no time its replicas
// were seen at, so a PostgreSQL store read back holds them as never seen: none is read before its sweep.
struct Aged<'c, C: CorpusStore<MemoryProbeTables>> {
    engine: CorpusEngine<'c, C, ProbeRules, ProbeCommands, ProbeInverses>,
}

impl<'c, C> Aged<'c, C>
where
    C: CorpusStore<MemoryProbeTables>,
    <C::Store as Store>::ProductStorage: ProbeTables,
{
    async fn new(
        stores: &'c C,
        state: &Json,
        replicas: &[(u64, u64)],
        requests: &[(&str, u64)],
    ) -> Self {
        let engine = CorpusEngine::probe(stores, state, at(40_000_000_000)).await.unwrap();
        let aged = Self { engine };
        aged.put(replicas, requests).await;
        aged
    }

    async fn put(&self, replicas: &[(u64, u64)], requests: &[(&str, u64)]) {
        let mut batch = Batch::new();
        put_calls(&mut batch, replicas, requests);
        self.engine.engine().store().maintain().await.unwrap().commit(batch).await.unwrap();
    }

    // The first turn of a pass.
    async fn sweep(&self, server_now: u64) -> Vec<String> {
        let swept = Sweep::new(self.engine.engine()).run(at(server_now)).await;

        told(&swept)
    }

    // A whole pass: turns until one says there is no more.
    async fn sweep_all(&self, server_now: u64) -> Vec<Vec<String>> {
        let mut sweep = Sweep::new(self.engine.engine());
        let mut turns = Vec::new();
        loop {
            let swept = sweep.run(at(server_now)).await;
            turns.push(told(&swept));
            if !swept.has_more() {
                return turns;
            }
        }
    }

    // John's replica of this number bound again, as one of its pushes binds it.
    async fn bind(&self, number: u64, now: u64) {
        let id = ReplicaId::new(&format!("rp_{number:032x}")).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let mut write = self.engine.engine().store().maintain().await.unwrap();
        write.replicas().bind(&id, &john, at(now)).await.unwrap();
        write.commit(Batch::new()).await.unwrap();
    }

    // What each kind of sweep may take from: replicas with their results, requests, scopes with the rest.
    async fn kinds(&self) -> [String; 3] {
        let calls = self.calls().await;
        let (replicas, requests): (Vec<String>, Vec<String>) =
            calls.into_iter().partition(|call| call.starts_with("replica"));
        [replicas.join(", "), requests.join(", "), self.state().await]
    }

    // The scope that holds each of these cards, alive or spent, of those that are held.
    async fn holders(&self, cards: &[&str]) -> Vec<String> {
        let engine = self.engine.engine();
        let card = engine.binding().registry().type_decl("card").unwrap().id();
        let keys: Vec<RecordKey> = cards
            .iter()
            .map(|id| RecordKey::new(card, RecordId::new(&Json::String((*id).into())).unwrap()))
            .collect();

        let mut write = engine.store().maintain().await.unwrap();
        let held = write.rows().find_holders(&keys).await.unwrap();
        held.iter()
            .map(|row| {
                format!(
                    "{} in {}",
                    row.key().id().canonical().as_str(),
                    row.scope().as_str()
                )
            })
            .collect()
    }

    async fn tables(&self) -> Tables<MemoryProbeTables> {
        let state = self.engine.state(ServerClock::new(0, 0).unwrap()).await.unwrap();
        state.store().snapshot().unwrap()
    }

    // Its replicas by number, each with its results, then its requests by name.
    async fn calls(&self) -> Vec<String> {
        let tables = self.tables().await;

        let replicas = tables.replicas().all().map(|replica| {
            let results = tables.results().all();
            let results = results.filter(|result| result.key().replica() == replica.id()).count();
            let number = replica.id().as_str().trim_start_matches("rp_").trim_start_matches('0');
            format!("replica {number} with {results} results")
        });
        let requests = tables.requests().all();
        let requests = requests.map(|request| format!("request {}", request.key().id().as_str()));
        replicas.chain(requests).collect()
    }

    // Everything else it holds, as the corpus writes it.
    async fn state(&self) -> String {
        let state = self.engine.state(ServerClock::new(0, 0).unwrap()).await.unwrap();
        let state = state.to_json().unwrap();
        let mut sections: BTreeMap<Box<str>, Json> = BTreeMap::new();
        for (name, section) in state.as_object().unwrap().members() {
            if !["replicas", "results", "requests"].contains(&&**name) {
                sections.insert(name.clone(), section.clone());
            }
        }

        Canonical::new(&Json::Object(Object::new(sections))).as_str().to_string()
    }
}

// Each kind with one entry a millisecond past its horizon, one at it and one a millisecond short of it.
async fn swept_at_the_horizons<C>(stores: &C)
where
    C: CorpusStore<MemoryProbeTables>,
    <C::Store as Store>::ProductStorage: ProbeTables,
{
    let replicas = [(1, 8_377_599_999), (2, 8_377_600_000), (3, 8_377_600_001)];
    let requests = [
        ("past", 32_223_999_999),
        ("at", 32_224_000_000),
        ("short", 32_224_000_001),
    ];

    let swept = Aged::new(stores, &aged(), &replicas, &requests).await;
    let turns = swept.sweep_all(40_000_000_000).await;
    let holders = swept.holders(&["card0001", "card0002", "card0003", "card0004"]).await;
    let calls = swept.calls().await;
    let left = swept.state().await;
    let projected = swept.tables().await.product().clone();

    let swept_twice = Aged::new(stores, &aged(), &replicas, &requests).await;
    swept_twice.sweep_all(40_000_000_000).await;
    let a_millisecond_later = swept_twice.sweep_all(40_000_000_001).await;

    assert_eq!(
        turns.concat(),
        [
            "replicas: 1 replicas 2 results",
            "requests: 1 requests",
            "scopes: 1 scopes 3 rows, more",
            "scopes: 1 scopes 4 rows, more",
            "scopes: 1 scopes 1 rows 1 revisions, more",
            "scopes: nothing",
        ]
    );
    assert_eq!(
        holders,
        [
            r#""card0003" in acct:John Doe/probe"#,
            r#""card0004" in acct:John Doe/probe"#,
        ]
    );
    assert_eq!(
        calls,
        [
            "replica 2 with 2 results",
            "replica 3 with 2 results",
            "request at",
            "request short",
        ]
    );

    let expected = ServerState::<MemoryProbeTables>::seeded(
        &swept_once(),
        Arc::new(load_probe_registry().unwrap()),
    );
    let expected = expected.unwrap().store().snapshot().unwrap();
    assert_eq!(left, Canonical::new(&swept_once()).as_str());
    assert_eq!(&projected, expected.product());

    assert_eq!(
        a_millisecond_later.concat(),
        [
            "replicas: 1 replicas 2 results",
            "requests: 1 requests",
            "scopes: 1 scopes 1 rows, more",
            "scopes: nothing",
        ]
    );
}

#[tokio::test]
async fn a_sweep_removes_each_entry_past_its_horizon_whole_and_none_at_it_or_short_of_it() {
    swept_at_the_horizons(&InMemory).await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_sweep_of_postgres_removes_what_a_sweep_of_the_memory_store_does() {
    with_database("swept_horizons", async |options, pool| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        swept_at_the_horizons(&stores).await;

        let serials = "select s.key || ' ' || v.type from sync.row_serials v join sync.scopes s on s.id = v.scope_id";
        let serials: Vec<String> = sqlx::query_scalar(serials).fetch_all(&pool).await.unwrap();
        assert_eq!(serials, ["acct:John Doe/probe lap"]);
        stores.close().await;
    })
    .await;
}

// Two replicas dated at 1,000: one is bound again a millisecond short of a day later, which leaves its date as
// it is, and one at the day, which moves it.
async fn swept_after_their_last_binds<C>(stores: &C)
where
    C: CorpusStore<MemoryProbeTables>,
    <C::Store as Store>::ProductStorage: ProbeTables,
{
    let empty = Json::parse(
        br#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
    );
    let swept = Aged::new(stores, &empty.unwrap(), &[(1, 1_000), (2, 1_000)], &[]).await;
    swept.bind(1, 86_400_999).await;
    swept.bind(2, 86_401_000).await;

    let a_year_after_the_bind = swept.sweep(31_622_400_999).await;
    let a_year_and_a_day_after_the_date = swept.sweep(31_622_401_000).await;
    let a_millisecond_later = swept.sweep(31_622_401_001).await;

    assert_eq!(
        [
            a_year_after_the_bind,
            a_year_and_a_day_after_the_date,
            a_millisecond_later
        ]
        .concat(),
        [
            "replicas: nothing",
            "requests: nothing",
            "scopes: nothing",
            "replicas: nothing",
            "requests: nothing",
            "scopes: nothing",
            "replicas: 1 replicas 2 results",
            "requests: nothing",
            "scopes: nothing",
        ]
    );
    assert_eq!(swept.calls().await, ["replica 2 with 2 results"]);
}

#[tokio::test]
async fn a_replica_is_kept_a_year_after_its_last_bind_and_a_day_at_most_beyond_it() {
    swept_after_their_last_binds(&InMemory).await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn postgres_keeps_a_replica_as_long_after_its_last_bind_as_the_memory_store_does() {
    with_database("swept_binds", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        swept_after_their_last_binds(&stores).await;
        stores.close().await;
    })
    .await;
}

// The longer unseen a replica, the higher its number, and the older a request, the later its name. An entry
// as old as one its pass has gone by waits for the next pass.
async fn swept_past_one_batch<C>(stores: &C)
where
    C: CorpusStore<MemoryProbeTables>,
    <C::Store as Store>::ProductStorage: ProbeTables,
{
    let replicas: Vec<(u64, u64)> = (1..=502).map(|n| (n, 8_377_599_999 - n)).collect();
    let requests: Vec<(String, u64)> =
        (1..=502).map(|n| (format!("{n:03}"), 32_223_999_999 - n)).collect();
    let requests: Vec<(&str, u64)> =
        requests.iter().map(|(name, started_at)| (name.as_str(), *started_at)).collect();
    let empty = Json::parse(
        br#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
    );
    let empty = empty.unwrap();

    let swept = Aged::new(stores, &empty, &replicas, &requests).await;
    let first = swept.sweep(40_000_000_000).await;
    let left = swept.calls().await;

    let swept_twice = Aged::new(stores, &empty, &replicas, &requests).await;
    let mut pass = Sweep::new(swept_twice.engine.engine());
    pass.run(at(40_000_000_000)).await;
    swept_twice.put(&[(503, 1)], &[("503", 1), ("504", 2)]).await;
    let second = told(&pass.run(at(40_000_000_000)).await);
    let next_pass = swept_twice.sweep(40_000_000_000).await;

    assert_eq!(
        first,
        [
            "replicas: 500 replicas 1000 results, more",
            "requests: 500 requests, more",
            "scopes: nothing",
        ]
    );
    assert_eq!(
        left,
        [
            "replica 1 with 2 results",
            "replica 2 with 2 results",
            "request 001",
            "request 002",
        ]
    );
    assert_eq!(
        second,
        ["replicas: 2 replicas 4 results", "requests: 2 requests"]
    );
    assert_eq!(
        next_pass,
        [
            "replicas: 1 replicas 2 results",
            "requests: 2 requests",
            "scopes: nothing",
        ]
    );
}

#[tokio::test]
async fn a_turn_removes_five_hundred_replicas_and_requests_at_most_the_oldest_first() {
    swept_past_one_batch(&InMemory).await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_turn_over_postgres_takes_the_batch_a_turn_over_the_memory_store_does() {
    with_database("swept_batches", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        swept_past_one_batch(&stores).await;
        stores.close().await;
    })
    .await;
}

// What each kind has left in a store after a first turn of it: all that it had, or all that a whole turn
// leaves. Anything between the two is told apart.
async fn left_by_a_turn(
    aged: &Aged<'_, InPostgres>,
    before: &[String; 3],
    after: &[String; 3],
) -> Vec<&'static str> {
    let left = aged.kinds().await;
    let kinds = left.iter().zip(before).zip(after).map(|((left, before), after)| {
        if left == before {
            return "kept";
        }
        if left == after {
            return "gone";
        }
        panic!("half of {before} is left: {left}")
    });
    kinds.collect()
}

// Each statement of a turn broken in turn, the first one sent being 1: which kind it failed, whether the
// sweep knew it undone, and whether that kind's entries were kept. The other kinds took theirs, unless the
// server had yet to free the place of the session it lost. The next pass always comes to what an unbroken one
// leaves.
async fn endings(stores: &InPostgres, broken: Break) -> Vec<String> {
    let replicas = [(1, 8_377_599_999), (2, 8_377_599_999)];
    let requests = [("past", 32_223_999_999), ("at", 32_224_000_000)];
    let started = async || Aged::new(stores, &aged(), &replicas, &requests).await;

    let unbroken = started().await;
    let before = unbroken.kinds().await;
    CorpusStore::<MemoryProbeTables>::take_statements(stores).await.unwrap();
    unbroken.sweep(40_000_000_000).await;
    let statements = CorpusStore::<MemoryProbeTables>::take_statements(stores).await.unwrap();
    let after = unbroken.kinds().await;
    unbroken.sweep_all(40_000_000_000).await;
    let swept = unbroken.kinds().await;

    let mut endings: Vec<(RangeInclusive<usize>, String)> = Vec::new();
    for k in 1..=statements {
        let aged = started().await;
        stores.relay().break_at(k, broken);
        let turn = aged.sweep(40_000_000_000).await;
        let left = left_by_a_turn(&aged, &before, &after).await;
        let placeless = |pass: Vec<Vec<String>>| {
            pass.concat().iter().any(|batch| batch.ends_with(": elsewhere"))
        };
        while placeless(aged.sweep_all(40_000_000_000).await) {}
        assert_eq!(aged.kinds().await, swept, "{broken:?} {k}");

        let mut failed = Vec::new();
        for (batch, left) in turn.iter().zip(left) {
            if let Some((kind, told)) = batch.split_once(": failed") {
                let fate = if told.contains("maybe") {
                    "perhaps removed"
                } else {
                    "undone"
                };
                failed.push(format!("{kind} {fate} and {left}"));
            } else if batch.ends_with(": elsewhere") {
                assert_eq!(left, "kept", "{broken:?} {k}: {batch}");
            } else {
                assert_eq!(left, "gone", "{broken:?} {k}: {batch}");
            }
        }
        let ending = failed.join(", ");
        match endings.last_mut() {
            Some((range, same)) if *same == ending => *range = *range.start()..=k,
            Some(_) | None => endings.push((k..=k, ending)),
        }
    }
    endings.iter().map(|(range, ending)| format!("{range:?}: {ending}")).collect()
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_sweep_broken_at_any_statement_takes_its_kind_whole_or_not_at_all_and_the_next_goes_on() {
    with_database("swept_statements", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        let undone = [
            "1..=7: replicas undone and kept",
            "8..=8: replicas perhaps removed and kept",
            "9..=13: requests undone and kept",
            "14..=14: requests perhaps removed and kept",
            "15..=30: scopes undone and kept",
            "31..=31: scopes perhaps removed and kept",
        ];
        assert_eq!(endings(&stores, Break::Failed("40P01")).await, undone);
        assert_eq!(endings(&stores, Break::Failed("XX000")).await, undone);
        assert_eq!(endings(&stores, Break::Lost).await, undone);
        assert_eq!(
            endings(&stores, Break::Unanswered).await,
            [
                "1..=7: replicas undone and kept",
                "8..=8: replicas perhaps removed and gone",
                "9..=13: requests undone and kept",
                "14..=14: requests perhaps removed and gone",
                "15..=30: scopes undone and kept",
                "31..=31: scopes perhaps removed and gone",
            ]
        );
        stores.close().await;
    })
    .await;
}

// The scope that died between two others, unreadable to the sweep's lock, then refusing its rows' delete, then
// ending the session that deletes them: the pass goes on past it, and each next pass meets it again. Between
// the turns the sweep's place is waited for, as the server frees an ended session's a moment after its answer.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_damaged_scope_is_kept_and_the_scopes_that_died_after_it_are_purged() {
    with_database("swept_damaged", async |options, pool| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        let mut passes = Vec::new();
        for (damage, repair) in [
            (
                r#"update sync.scopes set counters = '{"card": "one"}' where key = 'acct:Jane Doe/probe'"#,
                "update sync.scopes set counters = '{}' where key = 'acct:Jane Doe/probe'",
            ),
            (
                "create function refuse() returns trigger language plpgsql as $$ begin raise exception 'damaged'; end $$;
                 create trigger refuses before delete on sync.rows for each row
                 when (old.id = convert_to('\"card0001\"', 'UTF8')) execute function refuse()",
                "drop trigger refuses on sync.rows",
            ),
            (
                "create function end_session() returns trigger language plpgsql as $$ begin perform pg_terminate_backend(pg_backend_pid()); return old; end $$;
                 create trigger ends_session before delete on sync.rows for each row
                 when (old.id = convert_to('\"card0001\"', 'UTF8')) execute function end_session()",
                "drop trigger ends_session on sync.rows",
            ),
        ] {
            let aged = Aged::new(&stores, &aged(), &[], &[]).await;
            let pass = async || {
                let mut sweep = Sweep::new(aged.engine.engine());
                let mut pass = Vec::new();
                loop {
                    let turn = sweep.run(at(40_000_000_000)).await;
                    pass.extend(told(&turn).into_iter().filter(|batch| batch.starts_with("scopes")));
                    if !turn.has_more() {
                        return pass;
                    }
                    sqlx::raw_sql(
                        "select pg_advisory_lock(hashtext('sweep'), hashtext('sync')),
                                pg_advisory_unlock(hashtext('sweep'), hashtext('sync'))",
                    )
                    .execute(&pool)
                    .await
                    .unwrap();
                }
            };

            sqlx::raw_sql(damage).execute(&pool).await.unwrap();
            passes.push(pass().await);
            passes.push(pass().await);
            sqlx::raw_sql(repair).execute(&pool).await.unwrap();
            passes.push(pass().await);
        }
        let past_it = [
            "scopes: 1 scopes 3 rows, more",
            "scopes: failed, more",
            "scopes: 1 scopes 1 rows 1 revisions, more",
            "scopes: nothing",
        ];
        let past_it_again = ["scopes: failed, more", "scopes: nothing"];
        let repaired = ["scopes: 1 scopes 4 rows, more", "scopes: nothing"];
        for damaged_passes in passes.chunks(3) {
            assert_eq!(damaged_passes, [&past_it[..], &past_it_again, &repaired]);
        }
        stores.close().await;
    })
    .await;
}

// What was sent by the moment a batch that failed at its lock answers: BEGIN, the claim, the find, the lock and
// its ROLLBACK. One thread runs here, so a rollback that nobody awaits would be sent later.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_batch_that_failed_answers_once_its_rollback_has() {
    with_database("swept_rollback", async |options, pool| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();
        let aged = Aged::new(&stores, &aged(), &[], &[]).await;
        let damage = r#"update sync.scopes set counters = '{"card": "one"}' where state = 'dead'"#;
        sqlx::raw_sql(damage).execute(&pool).await.unwrap();

        let engine = aged.engine.engine();
        let mut pass = Pass::new(ScopeRetention::new(engine.binding().projection()));
        let mut sent = Vec::new();
        for _ in 0..3 {
            stores.relay().take();
            let (_, swept) = pass.run(engine.store(), at(40_000_000_000)).await.unwrap();
            let statements = stores.relay().take().statements();
            sent.push((statements, swept.has_more()));
        }

        assert_eq!(sent, [(5, true); 3]);
        stores.close().await;
    })
    .await;
}
