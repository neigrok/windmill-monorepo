use std::collections::BTreeSet;
use std::io::BufReader;
use std::sync::Arc;
use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sync_conformance::postgres::InPostgres;
use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, RecordId, ReplicaId, ScopeKey};
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::seq::IntentNumber;
use sync_postgres::import::import_store::ImportStore;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_postgres::tools::audit_digests::DigestAudit;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::ProbeInverses;
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::postgres::MIGRATOR;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::admission::result::Admitted;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    Binding, CommandCall, CommandDelta, CommandOutcome, Commands, Declared, Discovery, Effects,
    HistoryWrite, Locked, Origin, OwnScope, ResolvedPart, RevisionsKept, ServerDelta,
    TextReplacement,
};
use sync_server::ports::store::{Batch, Revision, Store, WriteTransaction};
use sync_server::revisions::RevisionBudget;
use sync_server::runtimes::InlineRuntime;

use crate::database::with_database;
use crate::imports::exported;
use crate::revisions::{kept_memos, memo};
use crate::watched::Watch;
use crate::{ProbeEngine, finished};

// A product whose command writes John's memos as its label says, in order: `-oak` forgets one, `+oak` replaces it.
struct MemoCommands {
    registry: Arc<Registry>,
    overlay: ScopeKey,
}

impl MemoCommands {
    fn new(registry: Arc<Registry>) -> Self {
        Self {
            registry,
            overlay: ScopeKey::parse("acct:John Doe/overlay/b_00000001").unwrap(),
        }
    }
}

impl ResolvedPart for MemoCommands {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.registry.fingerprint())
    }
}

impl<T: Send> Commands<T> for MemoCommands {
    type Replay = ();

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        _own: &mut O,
    ) -> Result<Option<()>, RuleError> {
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::new(BTreeSet::from([self.overlay.clone()])))
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _replay: (),
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        unreachable!("no call is a replay")
    }

    // A replaced memo reads as the call's id.
    async fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let mark = self.registry.type_decl("mark").unwrap();
        let memo = mark.field("memo").unwrap();
        let label = call.args().get("label").and_then(Json::as_str).unwrap();
        let text = call.args().get("id").and_then(Json::as_str).unwrap();

        let mut effects = Effects::new();
        for word in label.split(' ') {
            let (write, tag) = word.split_at(1);
            let replacement = match write {
                "-" => TextReplacement::new("", HistoryWrite::Forget),
                "+" => TextReplacement::new(text, HistoryWrite::Archive(Object::default())),
                other => unreachable!("no memo is written by {other}"),
            };

            let marked =
                CommandDelta::new(ServerDelta::new(Arc::clone(mark), RecordId::named(tag)));
            let marked = marked.with_replacement(memo, replacement).unwrap();
            effects.push(self.overlay.clone(), marked);
        }
        Ok(CommandOutcome::new(effects, Vec::new(), None))
    }
}

// The probe under those commands, keeping a scope's newest three replaced texts of its last second.
fn memo_binding()
-> Binding<ProbeRules, MemoCommands, ProbeInverses, ProbeElsewhere, ProbeProjection> {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let budget = RevisionBudget::new(10, 3, ByteCount::new(1000), Duration::from_millis(1000));
    Binding::new(
        Arc::clone(&registry),
        ProbeRules::new(&registry).unwrap(),
        MemoCommands::new(Arc::clone(&registry)),
        ProbeInverses::new(&registry).unwrap(),
        ProbeElsewhere::new(),
        ProbeProjection::new(&registry).unwrap(),
        RevisionsKept::Within(budget),
    )
    .unwrap()
}

fn johns_account() -> &'static str {
    r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#
}

// A device of John's at one of its numbers.
fn device(letter: char, n: u64) -> Origin {
    Origin::Replica {
        replica: ReplicaId::new(&format!("rp_{}", String::from(letter).repeat(32))).unwrap(),
        n: IntentNumber::new(n).unwrap(),
    }
}

// What John's phone sends, each under its number and at the server's time; its eighth is sent again after its tenth.
fn johns_calls() -> Vec<(u64, u64, Json)> {
    let written = |label: &str, text: &str| {
        let intent = format!(
            r#"{{"scope": "self/probe", "cmd": {{"name": "probe.start",
                "args": {{"id": "{text}", "label": "{label}", "startedAt": 1000, "join": false}}}}}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };
    let undone = |text: &str, expected: u64| {
        let intent = format!(
            r#"{{"scope": "self/overlay/b_00000001", "cmd": {{"name": "probe.restoreOverlay",
                "args": {{"expectedEpoch": "ep-1", "operations": [{{"kind": "field", "t": "mark", "id": "oak",
                    "slot": {{"kind": "text", "name": "memo"}},
                    "expected": {{"kind": "text", "revision": {expected}}}, "before": "{text}"}}]}}}}}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };
    let board = r#"{"scope": "self/probe", "d": [{"t": "board", "id": "b_00000001",
        "born": "1000:0:r_aaaaaaaaaaaa", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"]}]}"#;
    let too_long = "a".repeat(41);

    vec![
        (1, 1000, Json::parse(board.as_bytes()).unwrap()),
        (2, 2001, memo("elm", "Elm 1", r#"{"text": ""}"#)),
        (3, 2002, memo("elm", "Elm 2", r#"{"rev": 1}"#)),
        (4, 2003, memo("elm", "Elm 3", r#"{"rev": 2}"#)),
        (5, 2004, memo("oak", "Oak 4", r#"{"text": ""}"#)),
        (6, 2005, memo("oak", "Oak 5", r#"{"rev": 4}"#)),
        (7, 2006, written("-oak +elm", &too_long)),
        (8, 2007, written("-oak +elm", "Elm-0006")),
        (9, 2008, memo("oak", "Oak 7", r#"{"rev": 4}"#)),
        (10, 2009, undone("Oak 5", 6)),
        (8, 2010, written("-oak +elm", "Elm-0006")),
        (11, 2011, memo("oak", "", r#"{"rev": 7}"#)),
        (12, 2012, written("-oak", "unused-1")),
        (13, 2013, written("-oak +oak", "Oak-0009")),
        (14, 2014, written("+oak -oak", "Oak-0010")),
        (15, 2015, memo("oak", "Oak 11", r#"{"rev": 10}"#)),
        (16, 9000, written("-elm -elm", "unused-2")),
        (17, 9001, memo("elm", "Elm 13", r#"{"rev": 12}"#)),
        (18, 9002, memo("oak", "Oak 14", r#"{"rev": 11}"#)),
        (19, 9003, written("-oak -elm", "unused-3")),
    ]
}

// How a call was answered.
fn answer(admitted: &Admitted) -> String {
    let result = admitted.to_json();
    let answer = result.get("code").or(result.get("s")).and_then(Json::as_str);
    answer.unwrap().to_string()
}

#[test]
fn a_forgotten_text_keeps_no_version_and_every_other_text_all_it_had() {
    let engine = ProbeEngine::new(
        johns_account(),
        EpochMs::new(1000).unwrap(),
        &Arc::new(Watch::default()),
        memo_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();

    let mut lines = Vec::new();
    for (n, now, intent) in johns_calls() {
        engine.wall().set(EpochMs::new(now).unwrap());
        let admitted = finished(engine.admit(&john, &device('a', n), &intent)).unwrap();
        let answer = answer(&admitted);

        let tables = engine.engine().store().store().snapshot().unwrap();
        let kept: Vec<Revision> = tables.revisions().all().cloned().collect();
        lines.push(format!("{n} {answer}: {}", kept_memos(&kept).join(", ")));
    }

    assert_eq!(
        lines,
        [
            "1 ok: ",
            "2 ok: ",
            "3 ok: elm 1: Elm 1 at 2002",
            "4 ok: elm 1: Elm 1 at 2002, elm 2: Elm 2 at 2003",
            "5 ok: elm 1: Elm 1 at 2002, elm 2: Elm 2 at 2003",
            "6 ok: elm 1: Elm 1 at 2002, elm 2: Elm 2 at 2003, oak 4: Oak 4 at 2005",
            "7 too-large: elm 1: Elm 1 at 2002, elm 2: Elm 2 at 2003, oak 4: Oak 4 at 2005",
            "8 ok: elm 1: Elm 1 at 2002, elm 2: Elm 2 at 2003, elm 3: Elm 3 at 2007",
            "9 base-unknown: elm 1: Elm 1 at 2002, elm 2: Elm 2 at 2003, elm 3: Elm 3 at 2007",
            "10 ok: elm 2: Elm 2 at 2003, elm 3: Elm 3 at 2007, oak 6:  at 2009",
            "8 ok: elm 2: Elm 2 at 2003, elm 3: Elm 3 at 2007, oak 6:  at 2009",
            "11 ok: elm 3: Elm 3 at 2007, oak 6:  at 2009, oak 7: Oak 5 at 2011",
            "12 ok: elm 3: Elm 3 at 2007, oak 6:  at 2009, oak 7: Oak 5 at 2011",
            "13 ok: elm 3: Elm 3 at 2007",
            "14 ok: elm 3: Elm 3 at 2007",
            "15 ok: elm 3: Elm 3 at 2007, oak 10:  at 2015",
            "16 ok: oak 10:  at 2015",
            "17 ok: elm 12:  at 9001",
            "18 ok: elm 12:  at 9001, oak 11: Oak 11 at 9002",
            "19 ok: ",
        ]
    );
}

// The replaced texts a store keeps, and what the audit finds wrong with it.
async fn kept_and_found(store: &PgStore) -> (Vec<Revision>, String) {
    let mut write = store.maintain().await.unwrap();
    let kept = write.revisions().find_all().await.unwrap();
    write.rollback().await.unwrap();

    let mut audit = DigestAudit::new(store.read().await.unwrap());
    while audit.next().await.unwrap() {}
    (kept, audit.findings().to_string())
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn both_stores_forget_the_same_texts_and_a_store_imported_from_one_forgets_the_rest() {
    with_database("forgets_from", async |options, _| {
        let now = EpochMs::new(1000).unwrap();
        let watch = Arc::new(Watch::default());
        let runtime = InlineRuntime::new;
        let in_memory = ProbeEngine::new(johns_account(), now, &watch, memo_binding(), runtime());
        let in_memory = in_memory.unwrap();
        let in_postgres = ProbeEngine::in_postgres(
            options,
            johns_account(),
            now,
            &watch,
            memo_binding(),
            runtime(),
        );
        let in_postgres = in_postgres.await.unwrap();
        let store = in_postgres.engine().store().store();
        let john = AccountId::new("John Doe").unwrap();

        let mut calls = johns_calls();
        let (_, last_now, last_forget) = calls.pop().unwrap();
        for (n, now, intent) in calls {
            in_memory.wall().set(EpochMs::new(now).unwrap());
            in_postgres.wall().set(EpochMs::new(now).unwrap());
            let phone = device('a', n);
            let admitted = in_memory.admit(&john, &phone, &intent).await.unwrap();
            let admitted_there = in_postgres.admit(&john, &phone, &intent).await.unwrap();
            assert_eq!(admitted_there, admitted);

            let tables = in_memory.engine().store().store().snapshot().unwrap();
            let kept: Vec<Revision> = tables.revisions().all().cloned().collect();
            assert_eq!(kept_and_found(store).await, (kept, String::new()));
        }
        assert_eq!(
            in_postgres.dumped().await.unwrap(),
            in_memory.dumped().unwrap()
        );

        let registry = Arc::clone(in_postgres.engine().binding().registry());
        let tables = InPostgres::read(store).await.unwrap();
        let input = exported(&registry, &tables);

        with_database("forgets_to", async |options, _| {
            let imported = PgStore::new(options.clone(), PgPoolOptions::new(), registry);
            migrate(imported.pool()).await.unwrap();
            MIGRATOR.run(imported.pool()).await.unwrap();

            let last_now = EpochMs::new(last_now).unwrap();
            let write = imported.maintain().await.unwrap();
            let import = ImportStore::new(last_now);
            let run = import.run(write, &mut BufReader::new(input.as_slice())).await;
            let (write, _) = run.map_err(|error| error.to_string()).unwrap();
            write.commit(Batch::new()).await.unwrap();
            assert_eq!(kept_and_found(&imported).await, kept_and_found(store).await);

            let importer = ProbeEngine::beside(
                options,
                PgPoolOptions::new(),
                last_now,
                &watch,
                memo_binding(),
                runtime(),
            );
            let importer = importer.await.unwrap();
            let admitted = importer.admit(&john, &device('b', 1), &last_forget).await.unwrap();
            assert_eq!(answer(&admitted), "ok");
            assert_eq!(kept_and_found(&imported).await, (Vec::new(), String::new()));
        })
        .await;
    })
    .await;
}
