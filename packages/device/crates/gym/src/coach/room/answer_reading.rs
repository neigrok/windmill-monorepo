use device_coach::end::AnswerStanding;
use product_gym::coach::{Call, CallOutcome, CallRead, MessageState};
use product_gym::coach_calls::TurnCalls;
use product_gym::time::EpochMillis;
use product_gym::values::Name;

use crate::coach::ability::GymAbility;
use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::turn_mark::TurnMark;
use crate::coach::room::room_records::{Made, RoomRecords};
use crate::errors::Unreadable;

// What an answer rests on, in one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadLine {
    // Each once, however many calls read it.
    Workouts { count: u32, weeks: u32 },
    MovementHistory,
    // It made something and looked at nothing first.
    Nothing,
}

// What one call read or made, beside its ability.
#[derive(Clone, Debug, PartialEq)]
pub enum StepDetail {
    Workouts {
        count: u32,
        weeks: u32,
        // When the first and the last of those that are still there began.
        began: Option<(EpochMillis, EpochMillis)>,
    },
    // How many there are now.
    Notes(usize),
    Routines(Vec<Name>),
    Made(Vec<Made>),
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReadStep {
    ability: GymAbility,
    detail: StepDetail,
}

impl ReadStep {
    pub fn ability(&self) -> GymAbility {
        self.ability
    }

    pub fn detail(&self) -> &StepDetail {
        &self.detail
    }
}

// The calls of an answer that ran, in their order. One of an ability this build has not is passed over.
pub struct AnswerReading(Vec<(GymAbility, Call)>);

impl AnswerReading {
    pub fn new(calls: &TurnCalls) -> AnswerReading {
        let ran = calls.all().iter().filter(|call| call.outcome() == CallOutcome::Ok);
        let known = ran.filter_map(|call| {
            let mut abilities = GymAbility::all().into_iter();
            let ability = abilities.find(|ability| ability.name() == call.name())?;
            Some((ability, call.clone()))
        });

        AnswerReading(known.collect())
    }

    pub fn standing(answer: &CoachMessage, mark: &TurnMark) -> AnswerStanding<GymAbility> {
        let is_run_here = mark.names(answer.message().id());

        match answer.message().state() {
            MessageState::Running | MessageState::Interrupted if is_run_here => {
                let ran = AnswerReading::new(&answer.calls().unwrap_or_default());
                AnswerStanding::Working(ran.0.last().map(|(ability, _)| *ability))
            }
            MessageState::Running => AnswerStanding::WorkingElsewhere,
            MessageState::Interrupted => AnswerStanding::Interrupted,
            MessageState::Completed if answer.is_truncated() => AnswerStanding::CutShort,
            MessageState::Completed => AnswerStanding::Whole,
            MessageState::Declined => AnswerStanding::Declined,
            MessageState::Failed => AnswerStanding::Failed,
            MessageState::Stopped => AnswerStanding::Stopped,
        }
    }

    // None where it neither read the log nor made anything.
    pub fn line(&self) -> Option<ReadLine> {
        let calls = self.0.iter().map(|(_, call)| call.clone()).collect();
        let read = TurnCalls::new(calls).receipt().read();
        if read.workouts() > 0 {
            return Some(ReadLine::Workouts {
                count: read.workouts(),
                weeks: read.weeks(),
            });
        }

        let mut abilities = self.0.iter().map(|(ability, _)| *ability);
        if abilities.clone().any(|ability| ability == GymAbility::GetStats) {
            return Some(ReadLine::MovementHistory);
        }

        let only_made = abilities.all(|ability| ability.creates().is_some());
        let has_made = self.0.iter().any(|(_, call)| !call.created().is_empty());
        (only_made && has_made).then_some(ReadLine::Nothing)
    }

    pub fn steps(&self, records: &RoomRecords) -> Result<Vec<ReadStep>, Unreadable> {
        let steps = self.0.iter().map(|(ability, call)| {
            Ok(ReadStep {
                ability: *ability,
                detail: AnswerReading::detail(*ability, call, records)?,
            })
        });

        steps.collect()
    }

    fn detail(
        ability: GymAbility,
        call: &Call,
        records: &RoomRecords,
    ) -> Result<StepDetail, Unreadable> {
        let read = TurnCalls::new(vec![call.clone()]).receipt().read();
        if read.workouts() > 0 {
            return Ok(StepDetail::Workouts {
                count: read.workouts(),
                weeks: read.weeks(),
                began: AnswerReading::began(call.read(), records)?,
            });
        }

        let detail = match ability {
            GymAbility::ListNotes => {
                let count = records.note_count()?;
                (count > 0).then_some(StepDetail::Notes(count))
            }
            GymAbility::ListRoutines => {
                let names = records.routine_names()?;
                (!names.is_empty()).then_some(StepDetail::Routines(names))
            }
            GymAbility::ListExercises
            | GymAbility::ListSessions
            | GymAbility::GetSession
            | GymAbility::GetSessions
            | GymAbility::LastTime
            | GymAbility::GetLastTimes
            | GymAbility::GetStats
            | GymAbility::ListBodyweight
            | GymAbility::CreateRoutine
            | GymAbility::CreateExercise
            | GymAbility::SaveNote
            | GymAbility::EditNote
            | GymAbility::DeleteNote
            | GymAbility::ProposeRoutineChange
            | GymAbility::ProposeRoutineRemoval
            | GymAbility::ProposeWorkoutChange
            | GymAbility::ShareSession
            | GymAbility::RevokeShare => {
                let made = call.created().iter().map(|created| records.made(created));
                let made = made.collect::<Result<Vec<Option<Made>>, Unreadable>>()?;
                let mut made: Vec<Made> = made.into_iter().flatten().collect();
                made.retain(|made| *made != Made::GoneProposal);
                (!made.is_empty()).then_some(StepDetail::Made(made))
            }
        };
        Ok(detail.unwrap_or(StepDetail::Nothing))
    }

    fn began(
        read: &CallRead,
        records: &RoomRecords,
    ) -> Result<Option<(EpochMillis, EpochMillis)>, Unreadable> {
        let workouts = match read {
            CallRead::Served { workouts, .. } => workouts.as_slice(),
            CallRead::Counted(_) => &[],
        };
        let began = workouts.iter().map(|workout| records.began(workout));
        let began = began.collect::<Result<Vec<Option<EpochMillis>>, Unreadable>>()?;

        let first = began.iter().flatten().min().copied();
        let last = began.iter().flatten().max().copied();
        Ok(first.zip(last))
    }
}
