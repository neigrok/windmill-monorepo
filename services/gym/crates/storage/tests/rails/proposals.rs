use binding::binding::GymTables;
use sync_conformance::families::admit::{AdmitProduct, AdmitVector};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::sent::SentIntent;
use sync_conformance::stores::InMemory;
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_server::ports::product::Origin;

use crate::log::Log;
use crate::memory_tables::MemoryTables;
use crate::section::GymSection;
use crate::support::GymAdmission;

// A workout begun five hours ago and logged into an hour ago, its plan's proposals, and one over a routine as it stands.
fn proposed() -> Json {
    let begun = Log::start(0);
    let logged = (begun + 4 * 3_600_000).to_string();
    let entries = r#"[{"exerciseId": "sled-push", "sets": [{"reps": 5, "weightKg": 20}]}]"#;
    let plan = format!(r#"{{"routine": "Legs", "entries": {entries}}}"#);
    let assisted = r#"[{"kind": "retargeted", "exerciseId": "sled-push", "before": {"sets": [{"reps": 5, "weightKg": 20}]},
        "after": {"sets": [{"reps": 5, "weightKg": -10}]}}]"#;

    let movement = [
        ("name", r#""Sled Push""#),
        ("pattern", r#""carry""#),
        ("equipment", r#""barbell""#),
        ("stepKg", "5"),
    ];
    let routine = [
        ("name", r#""Legs""#),
        ("entries", entries),
        ("revision", "1"),
    ];
    let workout = [
        ("startedAt", "1700000000000"),
        ("plan", plan.as_str()),
        ("planRevision", "1"),
    ];
    let set = [
        ("sessionId", r#""john-workout-1""#),
        ("exerciseId", r#""back-squat""#),
        ("weightKg", "80"),
        ("reps", "5"),
        ("note", r#""""#),
        ("completedAt", logged.as_str()),
    ];
    let over_routine = [
        ("routineId", r#""john-routine-1""#),
        ("intent", r#""revise""#),
        ("proposedName", r#""Legs""#),
        ("summary", r#""Lighter""#),
        ("changes", assisted),
        ("door", r#""ask""#),
        ("baseRevision", "1"),
        ("baseName", r#""Legs""#),
        ("changeCount", "1"),
        ("state", r#""superseded""#),
    ];
    let over_workout = |state| {
        [
            ("sessionId", r#""john-workout-1""#),
            ("summary", r#""Lighter""#),
            ("changes", assisted),
            ("door", r#""ask""#),
            ("baseRevision", "1"),
            ("changeCount", "1"),
            ("state", state),
        ]
    };

    let superseded = over_workout(r#""superseded""#);
    let pending = over_workout(r#""pending""#);
    let rows = [
        Log::row("exercise", "sled-push", begun, &movement, ""),
        Log::row("routine", "john-routine-1", begun, &routine, ""),
        Log::row("session", "john-workout-1", begun, &workout, ""),
        Log::row(
            "set",
            "john-set-1",
            begun,
            &set,
            r#", "v": {"setNumber": 1}"#,
        ),
        Log::row("proposal", "john-proposal-1", begun, &over_routine, ""),
        Log::row("workoutProposal", "john-plan-1", begun, &superseded, ""),
        Log::row("workoutProposal", "john-plan-2", begun, &pending, ""),
    ];
    Log::state_beside(&[Log::new("john", 0, false)], &rows)
}

#[tokio::test]
async fn a_proposals_answer_rests_on_the_routine_the_sets_and_the_movements_beside_it() {
    let seeds = Json::parse(Log::SEEDS.as_bytes()).unwrap();
    let admission = GymAdmission::new(&seeds, || {
        GymTables::new(MemoryTables, MemoryTables, MemoryTables, MemoryTables)
    });
    let now = EpochMs::new(Log::start(0) + 5 * 3_600_000).unwrap();
    let engine: CorpusEngine<'_, _, _, _, _, _, _, GymSection> =
        CorpusEngine::new(&InMemory, &proposed(), admission.binding().unwrap(), now).await.unwrap();

    let john = AccountId::new("john").unwrap();
    let origin = Origin::Server { request: None };
    let mut answers = Vec::new();
    for (command, id) in [
        ("gym.dismissProposal", "john-proposal-1"),
        ("gym.dismissWorkoutProposal", "john-plan-1"),
        ("gym.applyWorkoutProposal", "john-plan-2"),
    ] {
        let intent = format!(
            r#"{{"scope": "self/gym", "cmd": {{"name": "{command}", "args": {{"proposalId": "{id}"}}}}}}"#
        );
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let admitted = SentIntent::new(&john, &origin, &intent).admit(engine.engine()).await;
        let (_, answer) = AdmitVector::answer(&admitted);
        answers.push(Canonical::new(&answer).as_str().to_owned());
    }

    assert_eq!(
        answers,
        [
            r#"{"code":"proposal-superseded","detail":{"reason":"superseded"},"s":"refused"}"#,
            r#"{"code":"proposal-superseded","detail":{"reason":"workout-changed"},"s":"refused"}"#,
            r#"{"code":"invalid","s":"refused"}"#,
        ]
    );
}
