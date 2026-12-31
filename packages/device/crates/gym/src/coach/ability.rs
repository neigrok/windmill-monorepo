use product_gym::addresses::AppOrigin;
use product_gym::coach::CreatedKind;
use sync_core::json::Json;

use crate::coach::answer::CoachAnswer;
use crate::coach::input::CallInput;
use crate::coach::link_call::LinkCall;
use crate::coach::reads::get_last_times::GetLastTimes;
use crate::coach::reads::get_session::GetSession;
use crate::coach::reads::get_sessions::GetSessions;
use crate::coach::reads::get_stats::GetStats;
use crate::coach::reads::last_time::LastTimeOfOne;
use crate::coach::reads::list_bodyweight::ListBodyweight;
use crate::coach::reads::list_exercises::ListExercises;
use crate::coach::reads::list_notes::ListNotes;
use crate::coach::reads::list_routines::ListRoutines;
use crate::coach::reads::list_sessions::ListSessions;
use crate::coach::refusal::Unanswered;
use crate::coach::standing_gym::StandingGym;
use crate::coach::writes::create_exercise::CreateExercise;
use crate::coach::writes::create_routine::CreateRoutine;
use crate::coach::writes::delete_note::DeleteNote;
use crate::coach::writes::edit_note::EditNote;
use crate::coach::writes::propose_routine::ProposeRoutine;
use crate::coach::writes::propose_workout_change::ProposeWorkoutChange;
use crate::coach::writes::save_note::SaveNote;

// What Coach may do here, by the catalog's names. The phone answers each by itself but for a workout's link, which the service makes and ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GymAbility {
    ListRoutines,
    ListExercises,
    ListSessions,
    GetSession,
    GetSessions,
    LastTime,
    GetLastTimes,
    GetStats,
    ListNotes,
    ListBodyweight,
    CreateRoutine,
    CreateExercise,
    SaveNote,
    EditNote,
    DeleteNote,
    ProposeRoutineChange,
    ProposeRoutineRemoval,
    ProposeWorkoutChange,
    ShareSession,
    RevokeShare,
}

impl GymAbility {
    pub fn all() -> [GymAbility; 20] {
        [
            GymAbility::ListRoutines,
            GymAbility::ListExercises,
            GymAbility::ListSessions,
            GymAbility::GetSession,
            GymAbility::GetSessions,
            GymAbility::LastTime,
            GymAbility::GetLastTimes,
            GymAbility::GetStats,
            GymAbility::ListNotes,
            GymAbility::ListBodyweight,
            GymAbility::CreateRoutine,
            GymAbility::CreateExercise,
            GymAbility::SaveNote,
            GymAbility::EditNote,
            GymAbility::DeleteNote,
            GymAbility::ProposeRoutineChange,
            GymAbility::ProposeRoutineRemoval,
            GymAbility::ProposeWorkoutChange,
            GymAbility::ShareSession,
            GymAbility::RevokeShare,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            GymAbility::ListRoutines => "list_routines",
            GymAbility::ListExercises => "list_exercises",
            GymAbility::ListSessions => "list_sessions",
            GymAbility::GetSession => "get_session",
            GymAbility::GetSessions => "get_sessions",
            GymAbility::LastTime => "last_time",
            GymAbility::GetLastTimes => "get_last_times",
            GymAbility::GetStats => "get_stats",
            GymAbility::ListNotes => "list_notes",
            GymAbility::ListBodyweight => "list_bodyweight",
            GymAbility::CreateRoutine => "create_routine",
            GymAbility::CreateExercise => "create_exercise",
            GymAbility::SaveNote => "save_note",
            GymAbility::EditNote => "edit_note",
            GymAbility::DeleteNote => "delete_note",
            GymAbility::ProposeRoutineChange => "propose_routine_change",
            GymAbility::ProposeRoutineRemoval => "propose_routine_removal",
            GymAbility::ProposeWorkoutChange => "propose_workout_change",
            GymAbility::ShareSession => "share_session",
            GymAbility::RevokeShare => "revoke_share",
        }
    }

    // The record it makes, under an id the turn gives and never the model. None of one that reads, or that changes what there is, or of a link, which is no record.
    pub fn creates(self) -> Option<CreatedKind> {
        match self {
            GymAbility::CreateRoutine => Some(CreatedKind::Routine),
            GymAbility::CreateExercise => Some(CreatedKind::Movement),
            GymAbility::SaveNote => Some(CreatedKind::Note),
            GymAbility::ProposeRoutineChange | GymAbility::ProposeRoutineRemoval => {
                Some(CreatedKind::RoutineProposal)
            }
            GymAbility::ProposeWorkoutChange => Some(CreatedKind::WorkoutProposal),
            GymAbility::ListRoutines
            | GymAbility::ListExercises
            | GymAbility::ListSessions
            | GymAbility::GetSession
            | GymAbility::GetSessions
            | GymAbility::LastTime
            | GymAbility::GetLastTimes
            | GymAbility::GetStats
            | GymAbility::ListNotes
            | GymAbility::ListBodyweight
            | GymAbility::EditNote
            | GymAbility::DeleteNote
            | GymAbility::ShareSession
            | GymAbility::RevokeShare => None,
        }
    }

    pub fn answer(
        self,
        input: &Json,
        gym: &StandingGym<'_>,
        app: &AppOrigin,
    ) -> Result<CoachAnswer, Unanswered> {
        let input = CallInput::new(input);

        match self {
            GymAbility::ListRoutines => ListRoutines::new(input)?.answer(gym),
            GymAbility::ListExercises => ListExercises.answer(gym),
            GymAbility::ListSessions => ListSessions::new(input)?.answer(gym),
            GymAbility::GetSession => GetSession::new(input)?.answer(gym),
            GymAbility::GetSessions => GetSessions::new(input)?.answer(gym),
            GymAbility::LastTime => LastTimeOfOne::new(input)?.answer(gym),
            GymAbility::GetLastTimes => GetLastTimes::new(input)?.answer(gym),
            GymAbility::GetStats => GetStats::new(input)?.answer(gym),
            GymAbility::ListNotes => ListNotes.answer(gym),
            GymAbility::ListBodyweight => ListBodyweight::new(input)?.answer(gym),
            GymAbility::CreateRoutine => CreateRoutine::new(input)?.answer(gym),
            GymAbility::CreateExercise => CreateExercise::new(input)?.answer(gym),
            GymAbility::SaveNote => SaveNote::new(input)?.answer(gym),
            GymAbility::EditNote => EditNote::new(input)?.answer(gym),
            GymAbility::DeleteNote => DeleteNote::new(input)?.answer(gym),
            GymAbility::ProposeRoutineChange => ProposeRoutine::change(input)?.answer(gym, app),
            GymAbility::ProposeRoutineRemoval => ProposeRoutine::removal(input)?.answer(gym, app),
            GymAbility::ProposeWorkoutChange => ProposeWorkoutChange::new(input)?.answer(gym),
            GymAbility::ShareSession => Err(LinkCall::making(input)?.into()),
            GymAbility::RevokeShare => Err(LinkCall::ending(input)?.into()),
        }
    }
}
