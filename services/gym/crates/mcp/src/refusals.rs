use std::fmt;

use domain::errors::{
    IdError, QueryError, Reason, RecordRef, Refusal as DomainRefusal, ValueError,
};
use service_mcp::arguments::ArgumentRefusal;
use service_mcp::tools::{CallRefusal, ToolRefusal};

use crate::catalogue::Tool;

// Every refusal a call meets, worded here alone from the values that decided it.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    Argument(ArgumentRefusal),
    Id {
        argument: String,
        error: IdError,
    },
    // `argument` is left out where the value names itself, as a routine's name does.
    Value {
        argument: Option<String>,
        error: ValueError,
    },
    Empty {
        argument: String,
    },
    Repeated {
        argument: String,
        id: String,
    },
    CursorIdAlone,
    Cursor(QueryError),

    // Gym's own, of what a read asks for or a write would do.
    Read(DomainRefusal),
    Write(DomainRefusal),
    // The engine's, of a write gym let through.
    Stopped {
        code: Box<str>,
    },

    AnswerTooLong {
        bytes: usize,
        most: usize,
    },
    Busy {
        detail: String,
    },
    Failed {
        detail: String,
    },
}

impl Refusal {
    // The service's own failure, told in the log: one that passes is worth sending again.
    pub fn unanswered(passes: bool, detail: String) -> Refusal {
        match passes {
            true => Refusal::Busy { detail },
            false => Refusal::Failed { detail },
        }
    }

    // As the endpoint answers and counts it: opened by the name the call sent, what failed inside told to the log alone.
    pub fn named(self, tool: Tool) -> ToolRefusal {
        let sentence = match self.next_step(tool) {
            Some(step) => format!("{}: {self} {step}", tool.public_name()),
            None => format!("{}: {self}", tool.public_name()),
        };
        let refusal = ToolRefusal::new(sentence, self.outcome());

        match self {
            Refusal::Busy { detail } | Refusal::Failed { detail } => refusal.with_detail(detail),
            Refusal::Argument(_)
            | Refusal::Id { .. }
            | Refusal::Value { .. }
            | Refusal::Empty { .. }
            | Refusal::Repeated { .. }
            | Refusal::CursorIdAlone
            | Refusal::Cursor(_)
            | Refusal::Read(_)
            | Refusal::Write(_)
            | Refusal::Stopped { .. }
            | Refusal::AnswerTooLong { .. } => refusal,
        }
    }

    // A load past its bound or under its movement's floor, and a proposal that takes out other movements than its call
    // named, have codes of their own, as every client's Coach answers them.
    pub fn outcome(&self) -> &'static str {
        match self {
            Refusal::Argument(refusal) => refusal.outcome(),
            Refusal::Value {
                error: ValueError::LoadBound,
                ..
            } => "load-bound",
            Refusal::Id { .. }
            | Refusal::Value { .. }
            | Refusal::Empty { .. }
            | Refusal::Repeated { .. }
            | Refusal::CursorIdAlone
            | Refusal::Cursor(_) => ArgumentRefusal::OUTCOME,
            Refusal::Read(refusal) | Refusal::Write(refusal) => {
                let cause = refusal.cause();
                if matches!(cause, DomainRefusal::LoadFloor(_)) {
                    return "load-floor";
                }
                if matches!(cause, DomainRefusal::ProposalRemovesDiffer { .. }) {
                    return "removes-differ";
                }
                "refused"
            }
            Refusal::Stopped { .. } => "refused",
            Refusal::AnswerTooLong { .. } => "answer-too-long",
            Refusal::Busy { .. } => "busy",
            Refusal::Failed { .. } => CallRefusal::Failed.outcome(),
        }
    }

    // The next step worth taking, by the tool that was refused: one a tool can take, or the person.
    pub fn next_step(&self, tool: Tool) -> Option<&'static str> {
        match self {
            Refusal::Read(refusal) | Refusal::Write(refusal) => Refusal::step_past(refusal, tool),
            Refusal::Stopped { code } => (**code == *Reason::IdTaken.code())
                .then_some("Another record has one of the ids sent: use new ones."),
            Refusal::Argument(_)
            | Refusal::Id { .. }
            | Refusal::Value { .. }
            | Refusal::Empty { .. }
            | Refusal::Repeated { .. }
            | Refusal::CursorIdAlone
            | Refusal::Cursor(_)
            | Refusal::AnswerTooLong { .. }
            | Refusal::Busy { .. }
            | Refusal::Failed { .. } => None,
        }
    }

    pub fn step_past(refusal: &DomainRefusal, tool: Tool) -> Option<&'static str> {
        match refusal {
            DomainRefusal::UnknownMovement(_) => {
                Some("Call gym_list_exercises for the ids there are.")
            }
            DomainRefusal::RecordDead(record) if tool.mints(record) => {
                Some("It was deleted on purpose, and its id with it: a new record takes a new id.")
            }
            DomainRefusal::RecordDead(RecordRef::Routine(_) | RecordRef::RoutineProposal(_))
                if tool == Tool::ProposeRoutineRemoval =>
            {
                Some("The day is gone from the program, which is what this asked for.")
            }
            DomainRefusal::UnknownRecord(record) | DomainRefusal::RecordDead(record) => {
                match record {
                    RecordRef::Routine(_) => Some("Call gym_list_routines for the ids there are."),
                    RecordRef::RoutineProposal(_) => Some(
                        "It went with its routine: call gym_list_routines for the ids there are.",
                    ),
                    RecordRef::Movement(_) => {
                        Some("Call gym_list_exercises for the ids there are.")
                    }
                    RecordRef::Workout(_) => Some("Call gym_list_sessions for the ids there are."),
                    RecordRef::Note(_) if tool == Tool::SaveNote => {
                        Some("It was deleted on purpose: do not save it again.")
                    }
                    RecordRef::Note(_) => Some("Call gym_list_notes for the ids there are."),
                    RecordRef::Set(_) => {
                        Some("It was taken out of the log on purpose: do not log it again.")
                    }
                    RecordRef::WorkoutProposal(_) | RecordRef::LogShare(_) => None,
                }
            }
            DomainRefusal::LoadFloor(_) => {
                Some("A negative load is assistance, which this movement does not take.")
            }
            DomainRefusal::WorkoutFinished(_) => Some(
                "It takes no more sets from here. The person can add one to it in Windmill on the web.",
            ),
            DomainRefusal::WorkoutOpen(_) if tool == Tool::StartSession => Some(
                "A workout that is over goes in whole with gym_import_session, which leaves the open one alone.",
            ),
            DomainRefusal::WorkoutOpen(_) => Some(
                "Only a workout that is over is deleted: ask the person before you end one you did not start.",
            ),
            DomainRefusal::WorkoutOverlap { .. } => {
                Some("Read that one with gym_get_session: this may be the same workout.")
            }
            DomainRefusal::WorkoutHeld(_)
            | DomainRefusal::WorkoutIdTaken(_)
            | DomainRefusal::IdTaken(_)
            | DomainRefusal::EditRepeatDiffers(_) => Some(
                "An id repeats the call it was first sent with, unchanged: anything else takes a new one.",
            ),
            DomainRefusal::NotesFull { .. } => Some(
                "Change a note there is with gym_edit_note, or ask the person which one goes and take it away with \
                 gym_delete_note.",
            ),
            DomainRefusal::ProposalChangesNothing(_) => {
                Some("Read it with gym_list_routines, and send it back with what is to change.")
            }
            DomainRefusal::ProposalRemovesDiffer { .. } => Some(
                "Send every line the day holds now in `entries`, the unchanged ones too, and name in `removes` each \
                 movement to take out and no other: gym_list_routines has the lines.",
            ),
            DomainRefusal::SetRefused { because, .. } => Refusal::step_past(because, tool),
            DomainRefusal::ServerField(_)
            | DomainRefusal::MissingRegister { .. }
            | DomainRefusal::BlankName(_)
            | DomainRefusal::LoadBound(_)
            | DomainRefusal::RoutineEmpty(_)
            | DomainRefusal::SchemeEmpty(_)
            | DomainRefusal::RoutineUncounted(_)
            | DomainRefusal::RevisionSpent(_)
            | DomainRefusal::CreationKept(_)
            | DomainRefusal::MovementEnded(_)
            | DomainRefusal::OverrideOfNothing(_)
            | DomainRefusal::OverrideNamesOwn(_)
            | DomainRefusal::WorkoutSent(_)
            | DomainRefusal::FinishBeforeStart { .. }
            | DomainRefusal::FinishAhead { .. }
            | DomainRefusal::FinishUndated { .. }
            | DomainRefusal::PlanUnguarded(_)
            | DomainRefusal::PlanAbsent(_)
            | DomainRefusal::PlanRenamed(_)
            | DomainRefusal::PlanRepeats(_)
            | DomainRefusal::PlanLogged(_)
            | DomainRefusal::SetRedated(_)
            | DomainRefusal::SetNumberSpent(_)
            | DomainRefusal::SetOutsideWorkout { .. }
            | DomainRefusal::SetBeforeWorkout { .. }
            | DomainRefusal::SetNamedTwice(_)
            | DomainRefusal::SetNumberTwice { .. }
            | DomainRefusal::SetMovementChanged { .. }
            | DomainRefusal::CorrectionEmpty(_)
            | DomainRefusal::ProposalSourceForeign
            | DomainRefusal::ProposalUnguarded(_)
            | DomainRefusal::ProposalLines { .. }
            | DomainRefusal::ProposalDiffers
            | DomainRefusal::ProposalSettled { .. }
            | DomainRefusal::ProposalSuperseded(_)
            | DomainRefusal::LifterRegister(_)
            | DomainRefusal::QuestionLength { .. }
            | DomainRefusal::AnswerUnsigned(_)
            | DomainRefusal::MessageShape(_)
            | DomainRefusal::MessageFinal { .. }
            | DomainRefusal::WeighInAhead { .. }
            | DomainRefusal::ClockAhead { .. }
            | DomainRefusal::LogShareOver(_) => None,
        }
    }
}

impl From<ArgumentRefusal> for Refusal {
    fn from(refusal: ArgumentRefusal) -> Self {
        Refusal::Argument(refusal)
    }
}

impl From<ValueError> for Refusal {
    fn from(error: ValueError) -> Self {
        Refusal::Value {
            argument: None,
            error,
        }
    }
}

impl From<QueryError> for Refusal {
    fn from(error: QueryError) -> Self {
        Refusal::Cursor(error)
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Argument(refusal) => refusal.fmt(formatter),
            Refusal::Id { argument, error } => write!(formatter, "{argument}: {error}"),
            Refusal::Value {
                argument: Some(argument),
                error,
            } => write!(formatter, "{argument}: {error}"),
            Refusal::Value {
                argument: None,
                error,
            } => error.fmt(formatter),
            Refusal::Empty { argument } => {
                write!(formatter, "{argument} is an empty list: send at least one")
            }
            Refusal::Repeated { argument, id } => {
                write!(formatter, "{argument} names {id:?} twice: name each once")
            }
            Refusal::CursorIdAlone => write!(
                formatter,
                "\"beforeId\" alone names no row: send that same row's `startedAt` as \"before\" with it"
            ),
            Refusal::Cursor(error) => error.fmt(formatter),

            Refusal::Read(refusal) => write!(formatter, "{refusal}."),
            Refusal::Write(refusal) => write!(formatter, "{refusal}. Nothing was written."),
            Refusal::Stopped { code } => write!(
                formatter,
                "the log refuses this write, by the code {code:?}. Nothing was written."
            ),

            Refusal::AnswerTooLong { bytes, most } => write!(
                formatter,
                "the answer is {bytes} bytes, and one call of this tool answers {most} at most: ask for fewer ids, \
                 or for one alone with gym_get_session or gym_last_time."
            ),
            Refusal::Busy { .. } => write!(
                formatter,
                "the log could not answer just now. Send the same call again with the same ids: what it has already \
                 written is not written twice."
            ),
            Refusal::Failed { .. } => CallRefusal::Failed.fmt(formatter),
        }
    }
}

#[cfg(test)]
mod tests {
    use domain::ids::{RoutineId, RoutineProposalId, SetId, WorkoutId};

    use super::*;

    #[test]
    fn the_next_step_is_chosen_from_the_tool_and_what_it_met() {
        let workout = WorkoutId::new("workout-1").unwrap();
        let dead_workout = Refusal::Write(DomainRefusal::RecordDead(RecordRef::Workout(
            workout.clone(),
        )));
        let proposal = RecordRef::RoutineProposal(RoutineProposalId::new("proposal-1").unwrap());
        let dead_proposal = Refusal::Write(DomainRefusal::RecordDead(proposal));
        let routine = RecordRef::Routine(RoutineId::new("routine-1").unwrap());
        let dead_routine = Refusal::Write(DomainRefusal::RecordDead(routine));
        let over = Refusal::Write(DomainRefusal::SetRefused {
            set: SetId::new("set-0001").unwrap(),
            because: Box::new(DomainRefusal::WorkoutFinished(workout.clone())),
        });
        let open = Refusal::Write(DomainRefusal::WorkoutOpen(workout));
        let taken = Refusal::Stopped {
            code: "id-taken".into(),
        };

        let steps = [
            (&dead_workout, Tool::StartSession),
            (&dead_workout, Tool::FinishSession),
            (&dead_routine, Tool::CreateRoutine),
            (&dead_routine, Tool::ProposeRoutineChange),
            (&dead_routine, Tool::ProposeRoutineRemoval),
            (&dead_proposal, Tool::ProposeRoutineChange),
            (&dead_proposal, Tool::ProposeRoutineRemoval),
            (&over, Tool::LogSet),
            (&open, Tool::StartSession),
            (&open, Tool::DiscardSession),
            (&taken, Tool::ImportSession),
        ]
        .map(|(refusal, tool)| format!("{}: {}", tool.name(), refusal.next_step(tool).unwrap()));

        assert_eq!(
            steps,
            [
                "start_session: It was deleted on purpose, and its id with it: a new record takes a new id.",
                "finish_session: Call gym_list_sessions for the ids there are.",
                "create_routine: It was deleted on purpose, and its id with it: a new record takes a new id.",
                "propose_routine_change: Call gym_list_routines for the ids there are.",
                "propose_routine_removal: The day is gone from the program, which is what this asked for.",
                "propose_routine_change: It went with its routine: call gym_list_routines for the ids there are.",
                "propose_routine_removal: The day is gone from the program, which is what this asked for.",
                "log_set: It takes no more sets from here. The person can add one to it in Windmill on the web.",
                "start_session: A workout that is over goes in whole with gym_import_session, which leaves the open \
                 one alone.",
                "discard_session: Only a workout that is over is deleted: ask the person before you end one you did \
                 not start.",
                "import_session: Another record has one of the ids sent: use new ones.",
            ]
        );
    }

    #[test]
    fn a_failure_of_the_services_own_is_told_to_the_log_and_never_to_the_caller() {
        let detail = "the store is gone";
        let refusals = [
            Refusal::unanswered(true, detail.to_owned()),
            Refusal::unanswered(false, detail.to_owned()),
            Refusal::Stopped {
                code: "scope-full".into(),
            },
        ];

        let named = refusals.map(|refusal| {
            let refusal = refusal.named(Tool::LogSet);
            (
                refusal.outcome(),
                refusal.detail().map(str::to_owned),
                refusal.sentence().to_owned(),
            )
        });

        assert_eq!(
            named,
            [
                (
                    "busy",
                    Some(detail.to_owned()),
                    "gym_log_set: the log could not answer just now. Send the same call again with the same ids: what \
                     it has already written is not written twice."
                        .to_owned()
                ),
                (
                    "failed",
                    Some(detail.to_owned()),
                    "gym_log_set: that call failed inside the server. The outcome may be uncertain; read the affected \
                     records before retrying. The detail is in the server log."
                        .to_owned()
                ),
                (
                    "refused",
                    None,
                    "gym_log_set: the log refuses this write, by the code \"scope-full\". Nothing was written."
                        .to_owned()
                ),
            ]
        );
    }
}
