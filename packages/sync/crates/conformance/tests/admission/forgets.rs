use std::io::BufReader;
use std::sync::Arc;
use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sync_conformance::postgres::InPostgres;
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_core::seq::IntentNumber;
use sync_postgres::import::import_store::ImportStore;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_postgres::tools::audit_digests::DigestAudit;
use sync_probe::postgres::MIGRATOR;
use sync_server::admission::result::Admitted;
use sync_server::ports::product::Origin;
use sync_server::ports::store::{Batch, Revision, Store, WriteTransaction};
use sync_server::revisions::RevisionBudget;
use sync_server::runtimes::InlineRuntime;

use crate::database::with_database;
use crate::imports::exported;
use crate::revisions::{budgeted, kept_memos};
use crate::watched::Watch;
use crate::{ProbeEngine, finished};

fn a_year() -> RevisionBudget {
    let year = Duration::from_secs(365 * 24 * 60 * 60);
    RevisionBudget::new(10, 500, ByteCount::new(100_000), year)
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

// John's diary of two tags of his one tree, each call under its number and at the server's time.
fn johns_calls() -> Vec<(u64, u64, Json)> {
    let diary = |tag: &str, text: &str, base: &str| {
        let intent = format!(
            r#"{{"scope": "self/overlay/b_00000001", "d": [{{"t": "mark", "id": "{tag}",
                "x": {{"diary": {{"text": "{text}", "base": {base}}}}}}}]}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };
    let board = br#"{"scope": "self/probe", "d": [{"t": "board", "id": "b_00000001",
        "born": "1000:0:r_aaaaaaaaaaaa", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"]}]}"#;

    vec![
        (1, 1000, Json::parse(board).unwrap()),
        (2, 2001, diary("elm", "Elm.", r#"{"text": ""}"#)),
        (3, 2002, diary("elm", "Elm. Oak.", r#"{"rev": 1}"#)),
        (4, 2003, diary("oak", "Had tea.", r#"{"text": ""}"#)),
        (5, 2004, diary("oak", "Had tea. Read.", r#"{"rev": 3}"#)),
        (6, 2005, diary("oak", "Lunch.", r#"{"rev": 4}"#)),
        (7, 2006, diary("oak", "", r#"{"text": "Had tea. Read."}"#)),
        (8, 2007, diary("oak", "Lunch. Dinner.", r#"{"rev": 5}"#)),
        (9, 2008, diary("oak", "", r#"{"rev": 6}"#)),
        (7, 2009, diary("oak", "", r#"{"text": "Had tea. Read."}"#)),
        (10, 2010, diary("oak", "Dinner. Walked.", r#"{"rev": 5}"#)),
        (
            11,
            2011,
            diary("oak", "Dinner. Walked.", r#"{"text": "Dinner."}"#),
        ),
        (12, 2012, diary("elm", "", r#"{"rev": 2}"#)),
    ]
}

// How a call was answered.
fn answer(admitted: &Admitted) -> String {
    let result = admitted.to_json();
    let answer = result.get("code").or(result.get("s")).and_then(Json::as_str);
    answer.unwrap().to_string()
}

#[test]
fn a_blank_text_forgets_its_older_versions_and_no_table_holds_a_deleted_word_after_it() {
    let engine = ProbeEngine::new(
        johns_account(),
        EpochMs::new(1000).unwrap(),
        &Arc::new(Watch::default()),
        budgeted(a_year()),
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
            "3 ok: elm 1: Elm. at 2002",
            "4 ok: elm 1: Elm. at 2002",
            "5 ok: elm 1: Elm. at 2002, oak 3: Had tea. at 2004",
            "6 ok: elm 1: Elm. at 2002, oak 3: Had tea. at 2004, oak 4: Had tea. Read. at 2005",
            "7 ok: elm 1: Elm. at 2002",
            "8 ok: elm 1: Elm. at 2002, oak 5: Lunch. at 2007",
            "9 ok: elm 1: Elm. at 2002",
            "7 ok: elm 1: Elm. at 2002",
            "10 base-unknown: elm 1: Elm. at 2002",
            "11 ok: elm 1: Elm. at 2002, oak 7:  at 2011",
            "12 ok: oak 7:  at 2011",
        ]
    );

    let state = engine.dumped().unwrap();
    let deleted = ["tea", "Read", "Lunch", "Dinner", "Elm"];
    let held: Vec<&str> = deleted.into_iter().filter(|word| state.contains(word)).collect();
    assert_eq!(held, Vec::<&str>::new());
    assert!(state.contains("Walked."));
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
        let in_memory =
            ProbeEngine::new(johns_account(), now, &watch, budgeted(a_year()), runtime());
        let in_memory = in_memory.unwrap();
        let in_postgres = ProbeEngine::in_postgres(
            options,
            johns_account(),
            now,
            &watch,
            budgeted(a_year()),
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
                budgeted(a_year()),
                runtime(),
            );
            let importer = importer.await.unwrap();
            let admitted = importer.admit(&john, &device('b', 1), &last_forget).await.unwrap();
            assert_eq!(answer(&admitted), "ok");
            let (kept, found) = kept_and_found(&imported).await;
            assert_eq!(kept_memos(&kept), ["oak 7:  at 2011"]);
            assert_eq!(found, "");
        })
        .await;
    })
    .await;
}
