use actions::create_movement::CreateMovementAction;
use actions::create_routine::CreateRoutineAction;
use actions::import_workout::ImportWorkoutAction;
use actions::list_movements::ListMovementsAction;
use actions::list_notes::ListNotesAction;
use actions::list_routines::ListRoutinesAction;
use actions::list_weigh_ins::ListWeighInsAction;
use actions::propose_routine::ProposeRoutineAction;
use actions::read_proposal::ReadProposalAction;
use actions::save_note::SaveNoteAction;
use actions::update_movement::UpdateMovementAction;
use domain::commands::create_movement::CreateMovement;
use domain::commands::create_routine::CreateRoutine;
use domain::commands::propose_routine::{ProposeRoutine, RoutineAsk};
use domain::commands::save_note::SaveNote;
use domain::commands::update_movement::UpdateMovement;
use domain::ids::{MovementId, NoteId, RoutineId, RoutineProposalId, SetId, WorkoutId};
use domain::movement::{Equipment, Pattern};
use domain::plan::{PlanEntry, SetTarget, Targets};
use domain::proposal::{Door, ProposalSource};
use domain::time::{Day, EpochMillis};
use domain::values::{HeldLoad, Reps, TargetReps};
use domain::workout::{LoggedSet, Span};

use crate::support::{Gym, with_postgres};

fn movement(id: &str) -> MovementId {
    MovementId::new(id).unwrap()
}

fn fives(id: &str, kg: f64) -> PlanEntry {
    let load = Some(HeldLoad::new(kg).unwrap());
    let set = SetTarget::new(Some(TargetReps::new(5).unwrap()), load);
    PlanEntry::new(movement(id), Targets::new(Some(vec![set; 3]), None))
}

#[tokio::test]
async fn an_agent_adds_a_day_and_proposes_what_it_may_not_change() {
    with_postgres("program", async |stores, options| {
        let gym = Gym::new(stores, options, 1_792_000_000_000).await;
        let push_day = RoutineId::new("push-day-1").unwrap();
        let sled = || {
            let pattern = Pattern::Press;
            CreateMovement::new(
                movement("john-sled"),
                "Sled",
                pattern,
                Equipment::Other,
                None,
            )
        };
        let day = || {
            let entries = vec![fives("bench-press", 100.0), fives("john-sled", 60.0)];
            CreateRoutine::new(push_day.clone(), "Push", 0, entries).unwrap()
        };

        assert_eq!(
            gym.refused(CreateRoutineAction::new(day())).await,
            "the account has no movement john-sled"
        );
        gym.write(CreateMovementAction::new(sled().unwrap())).await;
        gym.write(CreateMovementAction::new(sled().unwrap())).await;
        gym.write(CreateRoutineAction::new(day())).await;
        gym.write(CreateRoutineAction::new(day())).await;

        let set = LoggedSet::new(
            SetId::new("set-0001").unwrap(),
            WorkoutId::new("workout-1").unwrap(),
            movement("john-sled"),
            HeldLoad::new(60.0).unwrap(),
            Reps::new(5).unwrap(),
            EpochMillis::new(1_791_990_000_000),
        );
        let ended_at = EpochMillis::new(1_791_990_060_000);
        gym.write(ImportWorkoutAction::new(
            set.workout().clone(),
            Span::new(set.completed_at(), ended_at),
            Some(push_day.clone()),
            vec![set.clone()],
        ))
        .await;

        let proposal = RoutineProposalId::new("proposal-1").unwrap();
        let propose = |kg: f64| {
            let source = ProposalSource::new(
                Door::Mcp,
                Some("john-key".to_owned()),
                Some("John's agent".to_owned()),
                None,
            );
            let ask = RoutineAsk::revise(None, vec![fives("bench-press", kg)]).unwrap();
            let summary = Some("Heavier, and no sled");
            ProposeRoutine::new(proposal.clone(), push_day.clone(), ask, summary, source).unwrap()
        };
        gym.write(ProposeRoutineAction::new(propose(105.0))).await;
        gym.write(ProposeRoutineAction::new(propose(105.0))).await;
        assert_eq!(
            gym.refused(ProposeRoutineAction::new(propose(110.0))).await,
            "routine proposal proposal-1 is there already and is not the one sent"
        );

        let days = gym.read(&ListRoutinesAction::new(Some(push_day.clone()))).await;
        let [day] = &days[..] else {
            panic!("one day is asked for: {days:?}");
        };
        assert_eq!(day.routine().entries().len(), 2);
        assert_eq!(day.last_trained_at(), Some(set.completed_at()));
        assert_eq!(day.pending().map(|proposed| proposed.id()), Some(&proposal));

        let read = gym.read(&ReadProposalAction::new(proposal)).await;
        assert_eq!(read.logged_count(set.movement()), 1);
        assert_eq!(read.proposal().proposal().change_count(), Some(2));
        assert_eq!(read.proposal().proposal().summary(), "Heavier, and no sled");

        let unknown = ListRoutinesAction::new(Some(RoutineId::new("pull-day-1").unwrap()));
        assert_eq!(
            gym.unread(&unknown).await.to_string(),
            "the account holds no routine pull-day-1"
        );
    })
    .await;
}

#[tokio::test]
async fn a_note_and_an_edit_are_kept_once_however_often_they_are_sent() {
    with_postgres("notes", async |stores, options| {
        let gym = Gym::new(stores, options, 1_792_000_000_000).await;
        let save = |id: &str, title: &str| {
            let save = SaveNote::new(NoteId::new(id).unwrap(), title, "Squat more").unwrap();
            SaveNoteAction::new(save)
        };

        let first = gym.write(save("note-0001", "Big goal")).await;
        gym.write(save("note-0002", "Small goal")).await;
        assert_eq!(gym.write(save("note-0003", "Big goal")).await, first);

        gym.admit(
            r#"{"scope": "self/gym", "d": [{"t": "note", "id": "note-0001",
                "born": "1792000000000:0:srv", "life": ["dead", null]}]}"#,
        )
        .await;
        assert_eq!(gym.write(save("note-0001", "Big goal")).await, first);
        assert_eq!(
            gym.refused(save("note-0001", "Other goal")).await,
            "note note-0001 is there already and is not the one sent"
        );
        let notes = gym.read(&ListNotesAction).await;
        let titles: Vec<&str> = notes.iter().map(|note| note.title().as_str()).collect();
        assert_eq!(titles, ["Small goal"]);

        let edit = |name: &str| {
            let id = movement("bench-press");
            let update = UpdateMovement::new(id, Some(name), None, None).unwrap();
            UpdateMovementAction::new(update, Some("request-1".to_owned()))
        };
        gym.write(edit("Flat bench")).await;
        gym.write(edit("Flat bench")).await;
        assert_eq!(gym.refused(edit("Incline bench")).await,
            "the request id was used for another edit than this one of movement bench-press");

        let movements = gym.read(&ListMovementsAction).await;
        let bench = movements.iter().find(|held| held.id() == &movement("bench-press"));
        let bench = bench.unwrap();
        let aliases: Vec<&str> = bench.aliases().names().iter().map(|name| name.as_str()).collect();
        assert_eq!(bench.name().as_str(), "Flat bench");
        assert_eq!(aliases, ["Bench Press"]);

        for (day, kg) in [("2026-10-02", 81.5), ("2026-10-01", 82.0), ("2026-10-03", 81.0)] {
            gym.admit(&format!(
                r#"{{"scope": "self/gym", "d": [{{"t": "weighin", "id": "{day}", "life": ["alive", null],
                    "f": {{"kg": [{kg}, null], "recordedAt": [1792000000000, null]}}}}]}}"#
            ))
            .await;
        }
        let until = ListWeighInsAction::new(None, Some(Day::new("2026-10-02").unwrap()));
        let weigh_ins = gym.read(&until).await;
        let weights: Vec<f64> = weigh_ins.iter().map(|held| held.weight().kg()).collect();
        assert_eq!(weights, [82.0, 81.5]);
    })
    .await;
}
