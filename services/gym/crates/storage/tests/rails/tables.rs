use std::sync::Arc;

use binding::binding::GymTables;
use binding::log_tables::{SetTable, WorkoutTable};
use binding::receipts::{Receipt, ReceiptKind, ReceiptTable};
use binding::share_tables::LogShareTable;
use product_gym::ids::{MovementId, SetId, WorkoutId};
use product_gym::reads::history::PageCursor;
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, Reps};
use product_gym::workout::{LoggedSet, NotedSet};
#[cfg(postgres_tests)]
use storage::sets::PgSets;
#[cfg(postgres_tests)]
use storage::workouts::PgWorkouts;
use sync_conformance::families::admit::{AdmitProduct, AdmitVector};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::sent::SentIntent;
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_memory::state::ServerState;
use sync_server::ports::product::Origin;
use sync_server::ports::store::Store;

use crate::log::Log;
use crate::memory_tables::MemoryTables;
use crate::section::GymSection;
use crate::support::GymAdmission;

// John logs a set and Jane imports a workout, then John's account is erased: what the tables hold before and after.
async fn erased<C, W, S, R, G, F>(stores: &C, tables: F) -> (Vec<String>, Vec<String>)
where
    C: CorpusStore<GymSection>,
    F: Fn() -> GymTables<W, S, R, G>,
    W: WorkoutTable<<C::Store as Store>::ProductStorage>,
    S: SetTable<<C::Store as Store>::ProductStorage>,
    R: ReceiptTable<<C::Store as Store>::ProductStorage>,
    G: LogShareTable<<C::Store as Store>::ProductStorage>,
{
    let admission = GymAdmission::new(&Json::parse(Log::SEEDS.as_bytes()).unwrap(), tables);
    let john = Log::new("john", 1, true);
    let state = Log::state(&[john, Log::new("jane", 0, false)]);
    let now = EpochMs::new(john.next_start() + 600_000).unwrap();
    let engine: CorpusEngine<'_, _, _, _, _, _, _, GymSection> =
        CorpusEngine::new(stores, &state, admission.binding().unwrap(), now).await.unwrap();

    let set = r#"{"scope": "self/gym", "d": [{"t": "set", "id": "john-set-new", "born": null, "life": ["alive", null], "f": {
        "sessionId": ["john-workout-00001", null], "exerciseId": ["back-squat", null], "weightKg": [82.5, null],
        "reps": [5, null], "note": ["Heavy day", null], "completedAt": [1700086900000, null]}}]}"#;
    let import = r#"{"scope": "self/gym", "cmd": {"name": "gym.importSession", "args": {"id": "jane-workout-new",
        "startedAt": 1700000000000, "finishedAt": 1700003600000, "sets": [{"id": "jane-set-new", "exerciseId": "back-squat",
        "weightKg": 40, "reps": 8, "completedAt": 1700000060000}]}}}"#;
    for (account, intent) in [("john", set), ("jane", import)] {
        let account = AccountId::new(account).unwrap();
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let origin = Origin::Server { request: None };
        let admitted = SentIntent::new(&account, &origin, &intent).admit(engine.engine()).await;
        let (_, answer) = AdmitVector::answer(&admitted);
        assert_eq!(
            answer.get("s").and_then(Json::as_str),
            Some("ok"),
            "{answer:?}"
        );
    }
    let before = held(
        &engine
            .read_state(engine.engine().clock().current())
            .await
            .unwrap()
            .store()
            .snapshot()
            .unwrap()
            .product()
            .clone(),
    );

    engine.engine().erase_account(&AccountId::new("john").unwrap()).await.unwrap();
    let after = held(
        &engine
            .read_state(engine.engine().clock().current())
            .await
            .unwrap()
            .store()
            .snapshot()
            .unwrap()
            .product()
            .clone(),
    );
    (before, after)
}

// Every row of the three tables by its account and id.
fn held(section: &GymSection) -> Vec<String> {
    let workouts = section
        .workouts
        .keys()
        .map(|(account, id)| format!("{} workout {}", account.as_str(), id.as_str()));
    let sets = section
        .sets
        .keys()
        .map(|(account, id)| format!("{} set {}", account.as_str(), id.as_str()));
    let receipts = section
        .receipts
        .keys()
        .map(|(account, kind, id)| format!("{} {} receipt {id}", account.as_str(), kind.name()));
    workouts.chain(sets).chain(receipts).collect()
}

#[tokio::test]
async fn an_account_erased_leaves_nothing_in_gyms_tables_and_nobody_elses_rows_go() {
    let (before, after) = erased(&InMemory, || {
        GymTables::new(MemoryTables, MemoryTables, MemoryTables, MemoryTables)
    })
    .await;

    assert_eq!(before.len(), 14);
    assert_eq!(
        after,
        [
            "jane workout jane-workout-new",
            "jane set jane-set-new",
            "jane import receipt jane-workout-new",
            "jane set receipt jane-set-new",
        ]
    );
}

#[cfg(postgres_tests)]
#[tokio::test]
async fn postgres_erases_an_account_as_the_memory_store_does() {
    let on_postgres = crate::postgres::with_postgres("erased", async |stores| {
        erased(stores, crate::postgres::tables).await
    })
    .await;

    let in_memory = erased(&InMemory, || {
        GymTables::new(MemoryTables, MemoryTables, MemoryTables, MemoryTables)
    })
    .await;
    assert_eq!(on_postgres, in_memory);
}

#[tokio::test]
async fn a_set_logged_leaves_a_receipt_that_answers_it_again_and_no_other() {
    let seeds = Json::parse(Log::SEEDS.as_bytes()).unwrap();
    let admission = GymAdmission::new(&seeds, || {
        GymTables::new(MemoryTables, MemoryTables, MemoryTables, MemoryTables)
    });
    let log = Log::new("john", 0, true);
    let now = EpochMs::new(log.next_start() + 600_000).unwrap();
    let binding = admission.binding().unwrap();
    let engine: CorpusEngine<'_, _, _, _, _, _, _, GymSection> =
        CorpusEngine::new(&InMemory, &Log::state(&[log]), binding, now).await.unwrap();
    let john = AccountId::new("john").unwrap();
    let origin = Origin::Server { request: None };

    let logged = r#"{"scope": "self/gym", "d": [{"t": "set", "id": "john-set-new", "born": null, "life": ["alive", null], "f": {
        "sessionId": ["john-workout-00000", null], "exerciseId": ["back-squat", null], "weightKg": [82.5, null],
        "reps": [5, null], "note": ["Heavy day", null], "completedAt": [1700000300000, null]}}]}"#;
    let edited = format!(
        r#"{{"scope": "self/gym", "d": [{{"t": "set", "id": "john-set-new", "born": "{}:0:srv", "f": {{"reps": [6, null]}}}}]}}"#,
        now.get()
    );
    let mut answers = Vec::new();
    for intent in [logged, edited.as_str()] {
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let admitted = SentIntent::new(&john, &origin, &intent).admit(engine.engine()).await;
        let (_, answer) = AdmitVector::answer(&admitted);
        answers.push(answer.get("s").and_then(Json::as_str).unwrap_or_default().to_owned());
    }
    assert_eq!(answers, ["ok", "ok"]);

    // It is edited since, and its receipt keeps what was first asked for.
    let after = engine.read_state(engine.engine().clock().current()).await.unwrap();
    let section = after.store().snapshot().unwrap().product().clone();
    let edited = &section.sets[&(john.clone(), SetId::new("john-set-new").unwrap())];
    let receipt = &section.receipts[&(john, ReceiptKind::Set, "john-set-new".into())];

    let repeat = |reps: i64| {
        let set = LoggedSet::new(
            SetId::new("john-set-new").unwrap(),
            WorkoutId::new("john-workout-00000").unwrap(),
            MovementId::new("back-squat").unwrap(),
            HeldLoad::new(82.5).unwrap(),
            Reps::new(reps).unwrap(),
            EpochMillis::new(1_700_000_300_000),
        );
        receipt.answers(&Receipt::set(&NotedSet::new(set, "Heavy day".to_owned())))
    };
    assert_eq!(edited.reps().count(), 6);
    assert_eq!([repeat(5), repeat(6)], [true, false]);
}

// John's log read page by page, then the sets of one workout and the finished workouts of a movement, a line each.
async fn read_log<C, W, S>(stores: &C, workouts: W, sets: S) -> Vec<String>
where
    C: CorpusStore<GymSection>,
    W: WorkoutTable<<C::Store as Store>::Read>,
    S: SetTable<<C::Store as Store>::Read>,
{
    let registry = Arc::clone(GymSection::binding().registry());
    let state = Log::state(&[Log::new("john", 3, true), Log::new("jane", 2, false)]);
    let state = ServerState::<GymSection>::seeded(&state, registry).unwrap();
    let store = stores.seed(state).await.unwrap();
    let mut read = store.read().await.unwrap();

    let john = AccountId::new("john").unwrap();
    let second = WorkoutId::new("john-workout-00001").unwrap();
    let start = EpochMillis::new(Log::start(1));
    let cursors = [
        None,
        Some(PageCursor::new(start, Some(second.clone())).unwrap()),
        Some(PageCursor::new(start, None).unwrap()),
        Some(PageCursor::new(EpochMillis::new(Log::start(1) + 1), None).unwrap()),
    ];

    let mut lines = Vec::new();
    for cursor in &cursors {
        let page = workouts.find_page(&mut read, &john, cursor.as_ref(), 2).await.unwrap();
        let page: Vec<&str> = page.iter().map(|id| id.as_str()).collect();
        lines.push(page.join(" "));
    }

    let squat = MovementId::new("back-squat").unwrap();
    let press = MovementId::new("overhead-press").unwrap();
    let of_second = sets.find_by_workouts(&mut read, &john, &[second]).await.unwrap();
    let of_second: Vec<&str> = of_second.iter().map(|set| set.id().as_str()).collect();
    lines.push(of_second.join(" "));

    let trained = sets.find_workouts_by_movements(&mut read, &john, &[squat, press]).await.unwrap();
    for (movement, holding) in &trained {
        let holding: Vec<WorkoutId> = holding.iter().cloned().collect();
        let finished = workouts.find_finished(&mut read, &john, &holding).await.unwrap();
        let finished: Vec<&str> = finished.iter().map(|id| id.as_str()).collect();
        let held = holding.len();
        lines.push(format!(
            "{} in {held}: {}",
            movement.as_str(),
            finished.join(" ")
        ));
    }
    lines
}

#[tokio::test]
async fn a_page_of_the_log_is_the_newest_workouts_before_its_cursor() {
    let read = read_log(&InMemory, MemoryTables, MemoryTables).await;

    assert_eq!(
        read,
        [
            "john-workout-00003 john-workout-00002",
            "john-workout-00000",
            "john-workout-00000",
            "john-workout-00001 john-workout-00000",
            "john-set-00001-1 john-set-00001-2 john-set-00001-3",
            "back-squat in 4: john-workout-00002 john-workout-00001 john-workout-00000",
        ]
    );
}

#[cfg(postgres_tests)]
#[tokio::test]
async fn postgres_reads_the_log_as_the_memory_store_does() {
    let on_postgres = crate::postgres::with_postgres("log_pages", async |stores| {
        read_log(stores, PgWorkouts::new(), PgSets::new()).await
    })
    .await;

    let in_memory = read_log(&InMemory, MemoryTables, MemoryTables).await;
    assert_eq!(on_postgres, in_memory);
}
