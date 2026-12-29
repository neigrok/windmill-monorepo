use std::collections::BTreeSet;

use actions::create_movement::CreateMovementAction;
use actions::create_routine::CreateRoutineAction;
use actions::import_workout::ImportWorkoutAction;
use actions::list_movements::ListMovementsAction;
use actions::list_notes::ListNotesAction;
use actions::list_routines::ListRoutinesAction;
use actions::list_weigh_ins::ListWeighInsAction;
use actions::propose_routine::ProposeRoutineAction;
use actions::save_note::SaveNoteAction;
use actions::update_movement::UpdateMovementAction;
use product_gym::commands::create_movement::CreateMovement;
use product_gym::commands::create_routine::CreateRoutine;
use product_gym::commands::propose_routine::{ProposeRoutine, RoutineAsk};
use product_gym::commands::save_note::SaveNote;
use product_gym::commands::update_movement::UpdateMovement;
use product_gym::ids::{MovementId, NoteId, RoutineId, RoutineProposalId, SetId, WorkoutId};
use product_gym::movement::{Equipment, Movement, Pattern};
use product_gym::plan::{PlanEntry, SetTarget, Targets};
use product_gym::proposal::{Door, ProposalSource};
use product_gym::time::{Day, EpochMillis};
use product_gym::values::{HeldLoad, Reps, TargetReps};
use product_gym::workout::{LoggedSet, NotedSet, Span};

use crate::support::{Gym, with_postgres};

fn movement(id: &str) -> MovementId {
    MovementId::new(id).unwrap()
}

fn fives(id: &str, kg: f64) -> PlanEntry {
    let load = Some(HeldLoad::new(kg).unwrap());
    let set = SetTarget::new(Some(TargetReps::new(5).unwrap()), load);
    PlanEntry::new(movement(id), Targets::new(Some(vec![set; 3]), None))
}

fn sled(name: &str) -> CreateMovementAction {
    let id = movement("john-sled");
    let sled = CreateMovement::new(id, name, Pattern::Press, Equipment::Other, None);
    CreateMovementAction::new(sled.unwrap())
}

async fn listed(gym: &Gym<'_>, id: &str) -> Movement {
    let movements = gym.read(&ListMovementsAction).await;
    let found = movements.into_iter().find(|held| held.id().as_str() == id);
    found.unwrap()
}

#[tokio::test]
async fn an_agent_adds_a_day_and_proposes_what_it_may_not_change() {
    with_postgres("program", async |stores, options| {
        let gym = Gym::new(stores, options, 1_792_000_000_000).await;
        let push_day = RoutineId::new("push-day-1").unwrap();
        let day = |position: i64| {
            let entries = vec![fives("bench-press", 100.0), fives("john-sled", 60.0)];
            let day = CreateRoutine::new(push_day.clone(), "Push", position, entries);
            CreateRoutineAction::new(day.unwrap())
        };

        assert_eq!(
            gym.refused(day(0)).await,
            "the account has no movement john-sled"
        );
        let made = gym.write(sled("Sled")).await;
        assert_eq!(gym.write(sled("Sled")).await, made);
        assert_eq!(
            gym.refused(sled("Big sled")).await,
            "movement john-sled is there already and is not the one sent"
        );

        let created = gym.write(day(0)).await;
        assert_eq!(gym.write(day(0)).await, created);
        assert_eq!(
            gym.refused(day(1)).await,
            "routine push-day-1 is there already and is not the one sent"
        );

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
            vec![NotedSet::new(set.clone(), String::new())],
        ))
        .await;

        let propose = |routine: &str, name: Option<&str>, kg: f64, summary: &str| {
            let source = ProposalSource::new(
                Door::Mcp,
                Some("john-key".to_owned()),
                Some("John's agent".to_owned()),
                None,
            );
            let id = RoutineProposalId::new("proposal-1").unwrap();
            let routine = RoutineId::new(routine).unwrap();
            let removes = BTreeSet::from([movement("john-sled")]);
            let ask = RoutineAsk::revise(name, vec![fives("bench-press", kg)], removes).unwrap();
            let propose = ProposeRoutine::new(id, routine, ask, Some(summary), source);
            ProposeRoutineAction::new(propose.unwrap())
        };
        let proposed = gym.write(propose("push-day-1", None, 105.0, "No sled")).await;
        assert_eq!(proposed.logged_count(set.movement()), 1);
        assert_eq!(proposed.proposal().proposal().change_count(), Some(2));

        // The same proposal as it now stands, with the day the commit gave it.
        let standing = gym.write(propose("push-day-1", None, 105.0, "No sled")).await;
        let made = proposed.proposal().proposal().clone();
        let made_at = EpochMillis::new(1_792_000_000_000);
        assert_eq!(
            standing.proposal().proposal(),
            &made.with_created_at(made_at)
        );
        assert_eq!(standing.logged_count(set.movement()), 1);

        for other in [
            propose("push-day-2", None, 105.0, "No sled"),
            propose("push-day-1", Some("Press"), 105.0, "No sled"),
            propose("push-day-1", None, 110.0, "No sled"),
            propose("push-day-1", None, 105.0, "Heavier"),
        ] {
            assert_eq!(
                gym.refused(other).await,
                "routine proposal proposal-1 is there already and is not the one sent"
            );
        }

        let days = gym.read(&ListRoutinesAction::new(Some(push_day.clone()))).await;
        let [held] = &days[..] else {
            panic!("one day is asked for: {days:?}");
        };
        assert_eq!(held.routine(), &created);
        assert_eq!(held.last_trained_at(), Some(set.completed_at()));
        assert_eq!(held.pending(), Some(standing.proposal()));

        // The person renames the day, and the same create answers with it as it now stands.
        gym.admit(
            r#"{"scope": "self/gym", "d": [{"t": "routine", "id": "push-day-1",
                "born": "1792000000000:1:srv", "f": {"name": ["Push day", null]}}]}"#,
        )
        .await;
        assert_eq!(gym.write(day(0)).await.name().as_str(), "Push day");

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
        for id in ["note-0001", "note-0003", "note-0003"] {
            let again = gym.write(save(id, "Big goal")).await;
            assert_eq!((again.note().id(), again.position()), (first.note().id(), 0));
        }
        assert_eq!(
            gym.refused(save("note-0001", "Other goal")).await,
            "note note-0001 is there already and is not the one sent"
        );

        // A note the person deleted stays deleted, whoever sends it again.
        gym.admit(
            r#"{"scope": "self/gym", "d": [{"t": "note", "id": "note-0001",
                "born": "1792000000000:0:srv", "life": ["dead", null]}]}"#,
        )
        .await;
        for id in ["note-0001", "note-0003"] {
            assert_eq!(
                gym.refused(save(id, "Big goal")).await,
                "note note-0001 is deleted"
            );
        }
        let notes = gym.read(&ListNotesAction).await;
        let titles: Vec<&str> = notes.iter().map(|note| note.title().as_str()).collect();
        assert_eq!(titles, ["Small goal"]);

        let edit = |id: &str, name: &str, request: &str| {
            let update = UpdateMovement::new(movement(id), Some(name), None, None).unwrap();
            UpdateMovementAction::new(update, Some(request.to_owned()))
        };
        let edited = gym.write(edit("bench-press", "Flat bench", "request-1")).await;
        let aliases: Vec<&str> =
            edited.aliases().names().iter().map(|name| name.as_str()).collect();
        assert_eq!(edited.name().as_str(), "Flat bench");
        assert_eq!(aliases, ["Bench Press"]);
        assert_eq!(listed(&gym, "bench-press").await, edited);
        assert_eq!(
            gym.write(edit("bench-press", "Flat bench", "request-1")).await,
            edited
        );
        assert_eq!(
            gym.refused(edit("bench-press", "Incline bench", "request-1")).await,
            "the request id was used for another edit than this one of movement bench-press"
        );

        let created = gym.write(sled("Sled")).await;
        assert_eq!(listed(&gym, "john-sled").await, created);
        let renamed = gym.write(edit("john-sled", "Big sled", "request-2")).await;
        assert_eq!(listed(&gym, "john-sled").await, renamed);
        assert_eq!(gym.write(sled("Sled")).await, renamed);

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
