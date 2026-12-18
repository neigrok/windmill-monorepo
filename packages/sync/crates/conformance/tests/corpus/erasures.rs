use std::ops::RangeInclusive;
use std::sync::Arc;

use sqlx::{AssertSqlSafe, PgPool};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::postgres::InPostgres;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::relay::Break;
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::declarations::registry::Registry;
use sync_core::digest::AccountMark;
use sync_core::id::{AccountId, ScopeKey, ScopePlace, ScopeRef, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_memory::state::ServerState;
use sync_memory::store::MemoryStore;
use sync_memory::tables::Tables;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::rules::ProbeRules;
use sync_probe::tables::ProbeTables;
use sync_server::actions::erase_account::EraseAccount;
use sync_server::errors::{OpenError, PutAccountError};
use sync_server::ports::publisher::Frame;
use sync_server::ports::store::{Store, WriteTransaction};

use crate::database::with_database;

// John owns a product scope, a tree alive and one dead, and an overlay of Jane's tree; Jane and Kate each own
// a product scope, a tree, and an overlay of John's alive tree. Each scope holds what it can hold, and John and
// Jane each a replica with its results and a request.
fn before() -> Json {
    let state = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
        "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}, "Kate Doe": {"name": "Kate Doe"}},
        "scopes": {
            "acct:Jane Doe/overlay/b_00000001": {"kind": "overlay", "owner": "Jane Doe", "state": "alive", "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000a1", "governedBy": "tree:b_00000001"},
            "acct:Jane Doe/probe": {"kind": "product", "owner": "Jane Doe", "state": "alive", "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000a2"},
            "acct:John Doe/overlay/b_00000003": {"kind": "overlay", "owner": "John Doe", "state": "alive", "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000b1", "governedBy": "tree:b_00000003"},
            "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 3,
                "counters": {"card": 1}, "digest": "00000000000000000000000000000000000000000000000000000000000000b2"},
            "acct:Kate Doe/overlay/b_00000001": {"kind": "overlay", "owner": "Kate Doe", "state": "alive", "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000c1", "governedBy": "tree:b_00000001"},
            "acct:Kate Doe/probe": {"kind": "product", "owner": "Kate Doe", "state": "alive", "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000c2"},
            "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 2,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000b3", "governedBy": "acct:John Doe/probe#board#b_00000001"},
            "tree:b_00000002": {"kind": "tree", "owner": "John Doe", "state": "dead", "deadAt": 30000000000, "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000b4", "governedBy": "acct:John Doe/probe#board#b_00000002"},
            "tree:b_00000003": {"kind": "tree", "owner": "Jane Doe", "state": "alive", "seq": 2,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000a3", "governedBy": "acct:Jane Doe/probe#board#b_00000003"},
            "tree:b_00000004": {"kind": "tree", "owner": "Kate Doe", "state": "alive", "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000c3", "governedBy": "acct:Kate Doe/probe#board#b_00000004"}},
        "rows": {
            "acct:Jane Doe/overlay/b_00000001": [
                {"t": "mark", "id": "oak", "x": {"memo": {"text": "Jane's memo", "rev": 1, "merged": false}}, "seq": 1, "rc": 1000, "ru": 1000}],
            "acct:Jane Doe/probe": [
                {"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}],
            "acct:John Doe/overlay/b_00000003": [
                {"t": "mark", "id": "elm", "x": {"memo": {"text": "John's memo", "rev": 1, "merged": false}}, "seq": 1, "rc": 1000, "ru": 1000}],
            "acct:John Doe/probe": [
                {"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
                    "f": {"parent": [{"tree": "b_00000003", "step": "elm"}, "1000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "card", "id": "card0002", "life": ["alive", "1000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
                    "f": {"title": ["Small task", "1000:0:r_bbbbbbbbbbbb"]}, "seq": 2, "rc": 1000, "ru": 1000},
                {"t": "run", "id": "run00001", "life": ["alive", "1100:0:r_bbbbbbbbbbbb"], "born": "1100:0:r_bbbbbbbbbbbb",
                    "f": {"startedAt": [1100, "1100:0:r_bbbbbbbbbbbb"]}, "seq": 3, "rc": 1100, "ru": 1100}],
            "acct:Kate Doe/overlay/b_00000001": [
                {"t": "mark", "id": "oak", "x": {"memo": {"text": "Kate's memo", "rev": 1, "merged": false}}, "seq": 1, "rc": 1000, "ru": 1000}],
            "tree:b_00000001": [
                {"t": "meta", "id": "meta", "f": {"title": ["John's plan", "1000:0:r_bbbbbbbbbbbb"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "tag", "id": "oak", "life": ["alive", "1000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
                    "f": {"label": ["Oak", "1000:0:r_bbbbbbbbbbbb"]}, "seq": 2, "rc": 1000, "ru": 1000}],
            "tree:b_00000002": [
                {"t": "meta", "id": "meta", "f": {"title": ["Old plan", "1000:0:r_bbbbbbbbbbbb"]}, "seq": 1, "rc": 1000, "ru": 1000}],
            "tree:b_00000003": [
                {"t": "meta", "id": "meta", "f": {"title": ["Jane's plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "tag", "id": "elm", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "f": {"label": ["Elm", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1000, "ru": 1000}],
            "tree:b_00000004": [
                {"t": "meta", "id": "meta", "f": {"title": ["Kate's plan", "1000:0:r_cccccccccccc"]}, "seq": 1, "rc": 1000, "ru": 1000}]},
        "spent": {
            "acct:Jane Doe/probe": [{"t": "card", "id": "card0003", "born": "900:0:r_aaaaaaaaaaaa", "lifeStamp": "950:0:r_aaaaaaaaaaaa", "seq": 1}],
            "acct:John Doe/probe": [{"t": "card", "id": "card0004", "born": "900:0:r_bbbbbbbbbbbb", "lifeStamp": "950:0:r_bbbbbbbbbbbb", "seq": 3}]},
        "revisions": {
            "acct:Jane Doe/overlay/b_00000001": [{"t": "mark", "id": "oak", "field": "memo", "rev": 1, "text": "Jane's memo"}],
            "acct:John Doe/overlay/b_00000003": [{"t": "mark", "id": "elm", "field": "memo", "rev": 1, "text": "John's memo"}]},
        "replicas": {
            "rp_000000000000000000000000000000a1": {"account": "Jane Doe", "lastN": 1},
            "rp_000000000000000000000000000000b1": {"account": "John Doe", "lastN": 1}},
        "results": {
            "rp_000000000000000000000000000000a1": [{"n": 1, "digest": "00000000000000000000000000000000000000000000000000000000000000a4", "result": {"s": "ok", "seq": 1}, "faults": 0}],
            "rp_000000000000000000000000000000b1": [{"n": 1, "digest": "00000000000000000000000000000000000000000000000000000000000000b5", "result": {"s": "ok", "seq": 1}, "faults": 0}]},
        "requests": {
            "Jane Doe": [{"requestId": "Jane's request", "digest": "00000000000000000000000000000000000000000000000000000000000000a5",
                "state": "done", "startedAt": 1000, "parts": [{"k": 1, "result": {"s": "ok", "seq": 1}}], "result": {"s": "ok", "seq": 1}}],
            "John Doe": [{"requestId": "John's request", "digest": "00000000000000000000000000000000000000000000000000000000000000b6",
                "state": "done", "startedAt": 1000, "parts": [{"k": 1, "result": {"s": "ok", "seq": 1}}], "result": {"s": "ok", "seq": 1}}]},
        "product": {
            "branches": {"acct:Jane Doe/probe": {"b_00000005": {"parent": "b_00000003", "title": "Plan"}},
                "acct:John Doe/probe": {"b_00000002": {"parent": "b_00000001", "title": "Plan"}}},
            "copies": {"acct:Jane Doe/probe": {"b_00000006": "b_00000003"}, "acct:John Doe/probe": {"b_00000007": "b_00000001"}},
            "receipts": {"acct:Jane Doe/probe": {"run00002": "run00002"}, "acct:John Doe/probe": {"run00001": "run00001"}}}}"#;
    Json::parse(state.as_bytes()).unwrap()
}

// What is left once John is erased: Jane's and Kate's scopes as they were, but for their overlays of his tree.
fn after() -> Json {
    let state = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
        "accounts": {"Jane Doe": {"name": "Jane Doe"}, "Kate Doe": {"name": "Kate Doe"}},
        "scopes": {
            "acct:Jane Doe/probe": {"kind": "product", "owner": "Jane Doe", "state": "alive", "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000a2"},
            "acct:Kate Doe/probe": {"kind": "product", "owner": "Kate Doe", "state": "alive", "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000c2"},
            "tree:b_00000003": {"kind": "tree", "owner": "Jane Doe", "state": "alive", "seq": 2,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000a3", "governedBy": "acct:Jane Doe/probe#board#b_00000003"},
            "tree:b_00000004": {"kind": "tree", "owner": "Kate Doe", "state": "alive", "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000c3", "governedBy": "acct:Kate Doe/probe#board#b_00000004"}},
        "rows": {
            "acct:Jane Doe/probe": [
                {"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}],
            "tree:b_00000003": [
                {"t": "meta", "id": "meta", "f": {"title": ["Jane's plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "tag", "id": "elm", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "f": {"label": ["Elm", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1000, "ru": 1000}],
            "tree:b_00000004": [
                {"t": "meta", "id": "meta", "f": {"title": ["Kate's plan", "1000:0:r_cccccccccccc"]}, "seq": 1, "rc": 1000, "ru": 1000}]},
        "spent": {
            "acct:Jane Doe/probe": [{"t": "card", "id": "card0003", "born": "900:0:r_aaaaaaaaaaaa", "lifeStamp": "950:0:r_aaaaaaaaaaaa", "seq": 1}]},
        "replicas": {
            "rp_000000000000000000000000000000a1": {"account": "Jane Doe", "lastN": 1}},
        "results": {
            "rp_000000000000000000000000000000a1": [{"n": 1, "digest": "00000000000000000000000000000000000000000000000000000000000000a4", "result": {"s": "ok", "seq": 1}, "faults": 0}]},
        "requests": {
            "Jane Doe": [{"requestId": "Jane's request", "digest": "00000000000000000000000000000000000000000000000000000000000000a5",
                "state": "done", "startedAt": 1000, "parts": [{"k": 1, "result": {"s": "ok", "seq": 1}}], "result": {"s": "ok", "seq": 1}}]},
        "product": {
            "branches": {"acct:Jane Doe/probe": {"b_00000005": {"parent": "b_00000003", "title": "Plan"}}},
            "copies": {"acct:Jane Doe/probe": {"b_00000006": "b_00000003"}},
            "receipts": {"acct:Jane Doe/probe": {"run00002": "run00002"}}}}"#;
    Json::parse(state.as_bytes()).unwrap()
}

fn at(ms: u64) -> EpochMs {
    EpochMs::new(ms).unwrap()
}

// Tables as a server state writes them, its clock left out.
fn written(registry: &Arc<Registry>, tables: Tables<MemoryProbeTables>) -> String {
    let clock = ServerClock::new(0, 0).unwrap();
    let state = ServerState::new(MemoryStore::new(Arc::clone(registry), tables), clock);
    Canonical::new(&state.to_json().unwrap()).as_str().to_string()
}

// Each frame the erasure published, in order.
fn described(frames: &[Frame]) -> Vec<String> {
    let described = frames.iter().map(|frame| match frame {
        Frame::Birth { head } => format!("birth {}", head.key()),
        Frame::Change { head, .. } => format!("change {}", head.key()),
        Frame::Death { head } => format!("death {}", head.key()),
        Frame::Erased { account } => format!("erasure of {}", account.as_str()),
    });
    described.collect()
}

// One store John is erased from, as the platform has the engine over it do.
struct Erased<'c, C: CorpusStore<MemoryProbeTables>> {
    engine: CorpusEngine<'c, C, ProbeRules, ProbeCommands, ProbeInverses>,
}

impl<'c, C> Erased<'c, C>
where
    C: CorpusStore<MemoryProbeTables>,
    <C::Store as Store>::Write: ProbeTables,
{
    async fn new(stores: &'c C) -> Self {
        let engine = CorpusEngine::probe(stores, &before(), at(40_000_000_000)).await.unwrap();
        Self { engine }
    }

    // What the erasure answers: the removals it counted, or that it failed.
    async fn erase(&self) -> String {
        let john = AccountId::new("John Doe").unwrap();
        match self.engine.engine().erase_account(&john).await {
            Ok(removals) => removals.to_string(),
            Err(_) => "failed".to_string(),
        }
    }

    // The board that lists John's tree under Jane's step, and the tag of Jane's labelled Elm, as found.
    async fn found(&self) -> [String; 2] {
        let john = AccountId::new("John Doe").unwrap();
        let johns_product =
            ScopeKey::new(&ScopeRef::new("self/probe").unwrap(), Some(&john)).unwrap();
        let janes_tree = ScopeKey::named(&ScopePlace::Tree(TreeId::new("b_00000003").unwrap()));
        let step = Json::parse(br#"{"step": "elm", "tree": "b_00000003"}"#).unwrap();
        let elm = Json::String("Elm".into());

        let mut write = self.engine.engine().store().maintain().await.unwrap();
        let board = write.find_by_value(&johns_product, "board", &Canonical::new(&step)).await;
        let tag = write.find_by_value(&janes_tree, "tag", &Canonical::new(&elm)).await;
        write.rollback().await.unwrap();

        [board, tag].map(|found| match found.unwrap() {
            Some(id) => id.canonical().as_str().to_string(),
            None => "none".to_string(),
        })
    }

    // After the erasure's first act alone: what a write of John's, his rename and a write of Jane's open to.
    async fn closed(&self) -> [String; 3] {
        let engine = self.engine.engine();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        EraseAccount::new(engine).close(&john).await.unwrap();

        let epoch = engine.epoch().await.unwrap();
        let johns = match engine.store().write(&john, epoch).await {
            Ok(_) => "opens".to_string(),
            Err(OpenError::Erased) => "refused as erased".to_string(),
            Err(OpenError::Store(fault)) => fault.to_string(),
        };
        let renamed = match engine.put_account(&john, "Johnny Doe").await {
            Ok(()) => "renamed".to_string(),
            Err(PutAccountError::Erased) => "refused as erased".to_string(),
            Err(error) => error.to_string(),
        };
        let janes = match engine.store().write(&jane, epoch).await {
            Ok(write) => {
                write.rollback().await.unwrap();
                "opens".to_string()
            }
            Err(error) => error.to_string(),
        };
        [johns, renamed, janes]
    }
}

// John erased twice: the second finds nothing left. The frames say his sockets close first, then that his
// alive tree dies with each overlay of it, and again, with his dead tree, as their rows go.
async fn erased_twice<C>(stores: &C) -> Erased<'_, C>
where
    C: CorpusStore<MemoryProbeTables>,
    <C::Store as Store>::Write: ProbeTables,
{
    let erased = Erased::new(stores).await;

    let first = erased.erase().await;
    let second = erased.erase().await;

    assert_eq!(
        first,
        "1 replicas 1 results 1 requests 6 scopes 10 rows 2 revisions"
    );
    assert_eq!(second, "nothing");
    assert_eq!(
        described(&erased.engine.frames()),
        [
            "erasure of John Doe",
            "death acct:Jane Doe/overlay/b_00000001",
            "death acct:Kate Doe/overlay/b_00000001",
            "death tree:b_00000001",
            "death acct:Jane Doe/overlay/b_00000001",
            "death acct:Kate Doe/overlay/b_00000001",
            "death tree:b_00000001",
            "death tree:b_00000002",
            "erasure of John Doe",
        ]
    );
    erased
}

#[tokio::test]
async fn an_erasure_leaves_nothing_of_the_account_and_everyone_else_as_they_were() {
    let erased = erased_twice(&InMemory).await;

    let state = erased.engine.state(ServerClock::new(0, 0).unwrap()).await.unwrap();
    let tables = state.store().snapshot().unwrap();
    let registry = Arc::clone(erased.engine.engine().binding().registry());
    assert_eq!(
        written(&registry, tables),
        Canonical::new(&after()).as_str()
    );
}

// In PostgreSQL every column of every table of the two schemas is read as text, bytes as hex: none names
// John, but the mark kept on purpose, which is the SHA-256 of his id and names no one.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_erasure_of_postgres_leaves_nothing_of_the_account_and_everyone_else_as_they_were() {
    with_database("erased_whole", async |options, pool| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, Arc::clone(&registry)).await.unwrap();

        let erased = erased_twice(&stores).await;

        let tables = InPostgres::read(erased.engine.engine().store().store()).await.unwrap();
        assert_eq!(
            written(&registry, tables),
            Canonical::new(&after()).as_str()
        );
        assert_eq!(naming(&pool, "John Doe").await, ["sync.erased_accounts"]);
        assert_eq!(naming(&pool, "Jane Doe").await.len(), 7);
        let marks: Vec<String> =
            sqlx::query_scalar("select encode(mark, 'hex') from sync.erased_accounts")
                .fetch_all(&pool)
                .await
                .unwrap();
        let mark = AccountMark::new(&AccountId::new("John Doe").unwrap());
        assert_eq!(marks, [mark.to_string()]);
        stores.close().await;
    })
    .await;
}

// The tables of `sync` and of the probe that hold the text, or its bytes, or its SHA-256, in any column.
async fn naming(pool: &PgPool, text: &str) -> Vec<String> {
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

async fn closed<C>(stores: &C)
where
    C: CorpusStore<MemoryProbeTables>,
    <C::Store as Store>::Write: ProbeTables,
{
    let erased = Erased::new(stores).await;

    let listed = erased.found().await;
    let closed = erased.closed().await;
    let left = erased.found().await;

    assert_eq!(listed, [r#""b_00000001""#, r#""elm""#]);
    assert_eq!(closed, ["refused as erased", "refused as erased", "opens"]);
    assert_eq!(left, ["none", r#""elm""#]);
    assert_eq!(described(&erased.engine.frames()), ["erasure of John Doe"]);
}

#[tokio::test]
async fn once_its_close_commits_no_listing_shows_a_tree_of_the_account_and_no_write_of_it_opens() {
    closed(&InMemory).await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn once_its_close_commits_in_postgres_no_listing_shows_a_tree_of_the_account_and_no_write_of_it_opens()
 {
    with_database("erased_closed", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        closed(&stores).await;
        stores.close().await;
    })
    .await;
}

// Each statement of an erasure broken in turn, the first one sent being 1: whether the erasure answered, and
// that the next one, called until one answers as the platform calls, leaves what an unbroken one does.
async fn endings(stores: &InPostgres, broken: Break) -> Vec<String> {
    let registry = Arc::new(load_probe_registry().unwrap());
    let unbroken = Erased::new(stores).await;
    CorpusStore::<MemoryProbeTables>::take_statements(stores).await.unwrap();
    unbroken.erase().await;
    let statements = CorpusStore::<MemoryProbeTables>::take_statements(stores).await.unwrap();

    let mut endings: Vec<(RangeInclusive<usize>, String)> = Vec::new();
    for k in 1..=statements {
        let erased = Erased::new(stores).await;
        stores.relay().break_at(k, broken);
        let ending = erased.erase().await;

        let mut calls = 1;
        while erased.erase().await == "failed" {
            calls += 1;
            assert!(calls < 20, "{broken:?} {k}");
        }
        let tables = InPostgres::read(erased.engine.engine().store().store()).await.unwrap();
        assert_eq!(
            written(&registry, tables),
            Canonical::new(&after()).as_str(),
            "{broken:?} {k}"
        );

        let ending = if ending == "failed" {
            "failed"
        } else {
            "erased"
        };
        match endings.last_mut() {
            Some((range, same)) if same == ending => *range = *range.start()..=k,
            Some(_) | None => endings.push((k..=k, ending.to_string())),
        }
    }
    endings.iter().map(|(range, ending)| format!("{range:?}: {ending}")).collect()
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_erasure_broken_at_any_statement_fails_and_the_next_call_finishes_it() {
    with_database("erased_statements", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        let every = ["1..=88: failed"];
        assert_eq!(endings(&stores, Break::Failed("40P01")).await, every);
        assert_eq!(endings(&stores, Break::Failed("XX000")).await, every);
        assert_eq!(endings(&stores, Break::Lost).await, every);
        assert_eq!(endings(&stores, Break::Unanswered).await, every);
        stores.close().await;
    })
    .await;
}
