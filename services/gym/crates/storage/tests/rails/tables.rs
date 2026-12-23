use binding::binding::GymTables;
use binding::log_tables::{SetTable, WorkoutTable};
use binding::receipts::{ReceiptKind, ReceiptTable};
use domain::ids::{SetId, WorkoutId};
use sync_conformance::families::admit::{AdmitProduct, AdmitVector};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::sent::SentIntent;
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_server::ports::product::Origin;
use sync_server::ports::store::Store;

use crate::log::Log;
use crate::memory_tables::MemoryTables;
use crate::section::GymSection;
use crate::support::GymAdmission;

// John logs a set and Jane imports a workout, then John's account is erased: what the tables hold before and after.
async fn erased<C, W, S, R, F>(stores: &C, tables: F) -> (Vec<String>, Vec<String>)
where
    C: CorpusStore<GymSection>,
    F: Fn() -> GymTables<W, S, R>,
    W: WorkoutTable<<C::Store as Store>::ProductStorage>,
    S: SetTable<<C::Store as Store>::ProductStorage>,
    R: ReceiptTable<<C::Store as Store>::ProductStorage>,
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
        GymTables::new(MemoryTables, MemoryTables, MemoryTables)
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
        GymTables::new(MemoryTables, MemoryTables, MemoryTables)
    })
    .await;
    assert_eq!(on_postgres, in_memory);
}

#[tokio::test]
async fn a_set_logged_leaves_a_receipt_that_answers_it_again_and_no_other() {
    let seeds = Json::parse(Log::SEEDS.as_bytes()).unwrap();
    let admission = GymAdmission::new(&seeds, || {
        GymTables::new(MemoryTables, MemoryTables, MemoryTables)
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

    let workout = WorkoutId::new("john-workout-00000").unwrap();
    let repeat = |reps: u64| {
        let request = format!(
            r#"{{"id": "john-set-new", "exerciseId": "back-squat", "weightKg": 82.5, "reps": {reps}, "note": "Heavy day", "completedAt": 1700000300000}}"#
        );
        receipt.answers_set(&Json::parse(request.as_bytes()).unwrap(), &workout)
    };
    assert_eq!(edited.reps().count(), 6);
    assert_eq!([repeat(5), repeat(6)], [true, false]);
}
