use std::io::BufReader;
use std::sync::Arc;

use binding::audit::LogAudit;
use binding::log_tables::{SetRow, SetTable, WorkoutRow, WorkoutTable};
use binding::receipts::{Receipt, ReceiptKind, ReceiptTable};
use domain::ids::WorkoutId;
use domain::time::EpochMillis;
use domain::workout::Span;
use sqlx::Executor;
use storage::receipts::PgReceipts;
use storage::sets::PgSets;
use storage::workouts::PgWorkouts;
use sync_conformance::families::admit::{AdmitProduct, AdmitVector};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::sent::SentIntent;
use sync_conformance::postgres::InPostgres;
use sync_conformance::stores::CorpusStore;
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::digest::{Digest, RowHash};
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_memory::state::ServerState;
use sync_postgres::import::import_store::ImportStore;
use sync_postgres::store::PgStore;
use sync_server::ports::product::Origin;
use sync_server::ports::store::{Batch, Store, WriteTransaction};

use crate::log::Log;
use crate::postgres::{tables, with_postgres};
use crate::section::GymSection;
use crate::support::GymAdmission;

// What the audit says of John's records and his log, a line a finding.
async fn audited(store: &PgStore) -> Vec<String> {
    let declarations = Arc::clone(GymSection::binding().declarations());
    let audit = LogAudit::new(declarations, PgWorkouts::new(), PgSets::new());
    let john = AccountId::new("john").unwrap();
    let findings = audit.run(&john, &mut store.read().await.unwrap()).await.unwrap();

    let unread = findings.unread().iter().map(|error| error.to_string());
    let workouts = findings.workouts().iter().map(|found| {
        let ids = [found.rebuilt(), found.held()];
        format!(
            "workout {:?}",
            ids.map(|row| row.map(|row| row.id().as_str().to_owned()))
        )
    });
    let sets = findings.sets().iter().map(|found| {
        let reps = [found.rebuilt(), found.held()];
        format!(
            "set {:?}",
            reps.map(|row| row.map(|row| (row.id().as_str().to_owned(), row.reps().count())))
        )
    });
    let lines: Vec<String> = unread.chain(workouts).chain(sets).collect();
    assert_eq!(findings.is_empty(), lines.is_empty());
    lines
}

// The import form of a state's first account: a line an entry, each under its sha256.
fn import_text(state: &Json) -> String {
    let line = |entry: &str| {
        let entry = Canonical::new(&Json::parse(entry.as_bytes()).unwrap());
        format!("{} {}\n", RowHash::new(&entry), entry.as_str())
    };

    let rows = state.get("rows").and_then(|rows| rows.get("acct:john/gym")).unwrap();
    let rows = rows.as_array().unwrap();
    let mut digest = Digest::ZERO;
    let mut lines = String::new();
    for row in rows {
        let row = Canonical::new(row);
        digest = digest.add_hash(RowHash::new(&row));
        lines.push_str(&line(&format!(r#"{{"row": {}}}"#, row.as_str())));
    }

    let account = line(r#"{"account": {"id": "john", "name": "john"}}"#);
    let scope = line(&format!(
        r#"{{"scope": {{"key": "acct:john/gym", "state": "alive", "seq": 1, "counters": {{}}, "digest": "{digest}",
            "open": false, "clock": {}, "rows": {}, "spent": 0, "revisions": 0}}}}"#,
        Log::start(0),
        rows.len()
    ));
    let end = line(r#"{"end": {"accounts": 1, "scopes": 1}}"#);
    format!("{account}{scope}{lines}{end}")
}

// A store that took a state's first account through the import, its log yet to be filled.
async fn imported(stores: &InPostgres, state: &Json, now: EpochMs) -> PgStore {
    let registry = Arc::clone(GymSection::binding().registry());
    let state = ServerState::<GymSection>::seeded(state, Arc::clone(&registry)).unwrap();
    let text = import_text(&state.to_json().unwrap());

    let empty = Json::parse(br#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}}"#).unwrap();
    let empty = ServerState::<GymSection>::seeded(&empty, registry).unwrap();
    let store = stores.seed(empty).await.unwrap();

    let write = store.maintain().await.unwrap();
    let import = ImportStore::new(now);
    let (write, _) = import.run(write, &mut BufReader::new(text.as_bytes())).await.unwrap();
    write.commit(Batch::new()).await.unwrap();
    store
}

#[tokio::test]
async fn the_audit_names_each_row_the_log_holds_otherwise() {
    let (clean, found) = with_postgres("audit", async |stores| {
        let state = Log::state(&[Log::new("john", 3, false)]);
        let registry = Arc::clone(GymSection::binding().registry());
        let store = stores.seed(ServerState::<GymSection>::seeded(&state, registry).unwrap());
        let store = store.await.unwrap();
        let clean = audited(&store).await;

        store
            .pool()
            .execute("delete from gym.sessions where id = 'john-workout-00001'")
            .await
            .unwrap();
        store
            .pool()
            .execute("update gym.sets set reps = 6 where id = 'john-set-00002-1'")
            .await
            .unwrap();
        store
            .pool()
            .execute("update gym.sets set id = 'john-set-lost' where id = 'john-set-00002-3'")
            .await
            .unwrap();
        (clean, audited(&store).await)
    })
    .await;

    assert_eq!(clean, Vec::<String>::new());
    assert_eq!(
        found,
        [
            r#"workout [Some("john-workout-00001"), None]"#,
            r#"set [Some(("john-set-00002-1", 5)), Some(("john-set-00002-1", 6))]"#,
            r#"set [Some(("john-set-00002-3", 5)), None]"#,
            r#"set [None, Some(("john-set-lost", 5))]"#,
        ]
    );
}

// A log older than today's bounds, and a proposal minted in a conversation deleted since.
#[tokio::test]
async fn an_import_takes_old_records_its_log_is_filled_from_them_and_they_are_written_on() {
    let (lost, filled, answers) = with_postgres("import", async |stores| {
        let at = Log::start(0);
        let routine = Log::row(
            "routine",
            "john-routine-1",
            at,
            &[("name", r#""Legs""#), ("entries", r#"[{"exerciseId": "back-squat"}]"#), ("revision", "1")],
            "",
        );
        let changes = r#"[{"kind": "retargeted", "exerciseId": "back-squat", "before": {}, "after": {"sets": [{"reps": 5}]}}]"#;
        let proposal = Log::row(
            "proposal",
            "john-proposal-1",
            at,
            &[
                ("routineId", r#""john-routine-1""#), ("intent", r#""revise""#), ("proposedName", r#""Legs""#),
                ("summary", r#""Lighter""#), ("changes", changes), ("door", r#""ask""#), ("baseRevision", "1"),
                ("baseName", r#""Legs""#), ("changeCount", "1"), ("threadId", r#""john-thread-gone""#),
                ("state", r#""pending""#),
            ],
            "",
        );
        let heavy = Log::row(
            "set",
            "john-set-heavy",
            at,
            &[
                ("sessionId", r#""john-workout-00000""#), ("exerciseId", r#""back-squat""#), ("weightKg", "5000.25"),
                ("reps", "1"), ("note", r#""""#), ("completedAt", "1700000300000"),
            ],
            r#", "v": {"setNumber": 4}"#,
        );
        let state = Log::state_beside(&[Log::new("john", 1, false)], &[routine, proposal, heavy]);
        let now = EpochMs::new(Log::start(2)).unwrap();
        let store = imported(stores, &state, now).await;
        let lost = audited(&store).await;

        // What the copy does next: both tables from the rows the engine now holds.
        let declarations = Arc::clone(GymSection::binding().declarations());
        let audit = LogAudit::new(declarations, PgWorkouts::new(), PgSets::new());
        let john = AccountId::new("john").unwrap();
        let mut read = store.read().await.unwrap();
        let workouts: Vec<WorkoutRow> = audit.rebuild(&john, &mut read).await.unwrap();
        let sets: Vec<SetRow> = audit.rebuild(&john, &mut read).await.unwrap();
        drop(read);
        let mut write = store.maintain().await.unwrap();
        PgWorkouts::new().put(write.product_storage(), &john, &workouts).await.unwrap();
        PgSets::new().put(write.product_storage(), &john, &sets).await.unwrap();
        write.commit(Batch::new()).await.unwrap();
        let filled = audited(&store).await;

        let clock = ServerClock::new(now.get(), 0).unwrap();
        let after: ServerState<GymSection> = stores.read_state(&store, clock).await.unwrap();
        let after = after.to_json().unwrap();
        let admission = GymAdmission::new(&Json::parse(Log::SEEDS.as_bytes()).unwrap(), tables);
        let binding = admission.binding().unwrap();
        let engine: CorpusEngine<'_, _, _, _, _, _, _, GymSection> =
            CorpusEngine::new(stores, &after, binding, now).await.unwrap();
        let origin = Origin::Server { request: None };
        let mut answers = Vec::new();
        for intent in [
            r#"{"scope": "self/gym", "d": [{"t": "set", "id": "john-set-heavy", "born": "1700000000000:0:srv", "f": {"note": ["A sled", null]}}]}"#,
            r#"{"scope": "self/gym", "cmd": {"name": "gym.applyProposal", "args": {"proposalId": "john-proposal-1"}}}"#,
        ] {
            let intent = Json::parse(intent.as_bytes()).unwrap();
            let admitted = SentIntent::new(&john, &origin, &intent).admit(engine.engine()).await;
            let (_, answer) = AdmitVector::answer(&admitted);
            answers.push(answer.get("s").and_then(Json::as_str).unwrap_or_default().to_owned());
        }
        (lost.len(), filled, answers)
    })
    .await;

    assert_eq!(lost, 5);
    assert_eq!(filled, Vec::<String>::new());
    assert_eq!(answers, ["ok", "ok"]);
}

// The import reads a row by the registry, which does not say that a record needs a register.
#[tokio::test]
async fn the_audit_names_each_record_an_import_took_that_gym_does_not_read() {
    let found = with_postgres("unread", async |stores| {
        let at = Log::start(0);
        let title = r#""How heavy today?""#;
        let whole = Log::row("thread", "john-thread-1", at, &[("title", title)], "");
        let movement = Log::row(
            "exercise",
            "john-sled-push",
            at,
            &[
                ("name", r#""Sled Push""#),
                ("equipment", r#""machine""#),
                ("stepKg", "5"),
            ],
            "",
        );
        let routine = Log::row(
            "routine",
            "john-routine-1",
            at,
            &[
                ("entries", r#"[{"exerciseId": "back-squat"}]"#),
                ("revision", "1"),
            ],
            "",
        );
        let settled = Log::row(
            "proposal",
            "john-proposal-1",
            at,
            &[
                ("routineId", r#""john-routine-1""#),
                ("intent", r#""remove""#),
                ("changes", "[]"),
                ("state", r#""dismissed""#),
                ("settledAt", "1700000000000"),
            ],
            "",
        );

        let rows = [whole, movement, routine, settled];
        let state = Log::state_beside(&[Log::new("john", 0, false)], &rows);
        let store = imported(stores, &state, EpochMs::new(Log::start(2)).unwrap()).await;
        audited(&store).await
    })
    .await;

    assert_eq!(
        found,
        [
            r#"acct:john/gym routine "john-routine-1": name is unset, which gym needs"#,
            r#"acct:john/gym exercise "john-sled-push": pattern is unset, which gym needs"#,
            r#"acct:john/gym proposal "john-proposal-1": door is unset, which gym needs"#,
        ]
    );
}

#[tokio::test]
async fn the_first_workout_a_span_crosses_is_found_by_the_span_among_ones_own() {
    let (open, found, plan) = with_postgres("crossed", async |stores| {
        let begun = Log::start(1_001);
        let finished = begun + 60_000;
        let twin = Log::row(
            "session",
            "john-twin",
            begun,
            &[
                ("startedAt", &begun.to_string()),
                ("finishedAt", &finished.to_string()),
            ],
            "",
        );
        let logs = [
            Log::new("john", 2_000, false),
            Log::new("jane", 1_010, true),
        ];
        let state = Log::state_beside(&logs, &[twin]);
        let registry = Arc::clone(GymSection::binding().registry());
        let store = stores.seed(ServerState::<GymSection>::seeded(&state, registry).unwrap());
        let store = store.await.unwrap();
        store.pool().execute("analyze gym.sessions").await.unwrap();

        let john = AccountId::new("john").unwrap();
        let own = WorkoutId::new("john-workout-01000").unwrap();
        let [from, to] = [Log::start(1_000), Log::start(1_003)].map(EpochMillis::new);
        let mut read = store.read().await.unwrap();
        let workouts = PgWorkouts::new();
        let open = workouts.find_open(&mut read, &john).await.unwrap();
        let found = workouts.find_first_crossed(&mut read, &john, Span::new(from, to), &own).await;

        let explained = format!("explain (costs off) {}", PgWorkouts::FIRST_CROSSED);
        let plan: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(explained))
            .bind("john")
            .bind(from.millis().cast_signed())
            .bind(to.millis().cast_signed())
            .bind(own.as_str())
            .fetch_all(read.connection())
            .await
            .unwrap();
        (open, found.unwrap(), plan)
    })
    .await;

    assert_eq!(open, []);
    assert_eq!(found, Some(WorkoutId::new("john-twin").unwrap()));
    let scans: Vec<&str> =
        plan.iter().map(|line| line.trim()).filter(|line| line.contains("Index Scan")).collect();
    assert_eq!(scans, ["->  Bitmap Index Scan on sessions_span"]);
}

#[tokio::test]
async fn a_receipt_is_kept_for_its_kind_and_stands_as_it_was_first_given() {
    let john = AccountId::new("john").unwrap();
    let workout = WorkoutId::new("john-workout-1").unwrap();
    let joined = WorkoutId::new("john-workout-2").unwrap();
    let request = Json::parse(br#"{"id": "john-workout-1"}"#).unwrap();
    let start = Receipt::start(&workout, &joined);
    let import = Receipt::import(&workout, &request);
    let later = Receipt::start(&workout, &workout);

    let found = with_postgres("receipts", async |stores| {
        let registry = Arc::clone(GymSection::binding().registry());
        let empty = ServerState::<GymSection>::seeded(&Log::state(&[]), registry).unwrap();
        let store = stores.seed(empty).await.unwrap();

        let mut write = store.maintain().await.unwrap();
        let receipts = PgReceipts::new();
        let first = [start.clone(), import.clone()];
        receipts.add(write.product_storage(), &john, &first).await.unwrap();
        receipts.add(write.product_storage(), &john, &[later]).await.unwrap();
        write.commit(Batch::new()).await.unwrap();

        let mut read = store.read().await.unwrap();
        let mut found = Vec::new();
        for kind in [ReceiptKind::Start, ReceiptKind::Import, ReceiptKind::Set] {
            found.push(receipts.find(&mut read, &john, kind, "john-workout-1").await.unwrap());
        }
        found
    })
    .await;

    assert_eq!(found, [Some(start), Some(import), None]);
}
