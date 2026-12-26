use actions::read_last_times::{LastTimeRead, ReadLastTimesAction};
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::errors::Refusal as DomainRefusal;
use product_gym::ids::MovementId;
use product_gym::reads::receipt::ReadReceipt;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::{SessionOut, SetOut, TallyOut};

// `last_time`: what was done of one movement the last time it was trained.
pub struct LastTime {
    movement: MovementId,
}

// A movement never trained answers with its id alone.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastTimeOut {
    exercise_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<SessionOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    routine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sets: Option<Vec<SetOut>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read: Option<TallyOut>,
}

impl ToolCall for LastTime {
    type Out = LastTimeOut;

    const EFFECT: Effect = Effect::Read;

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let movement = arguments.required_id("exerciseId", MovementId::new)?;
        Ok(Self { movement })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<LastTimeOut, Refusal> {
        let reads = gym.read(ReadLastTimesAction::new(vec![self.movement.clone()])).await?;

        let untrained = LastTimeOut {
            exercise_id: self.movement.as_str().to_owned(),
            session: None,
            routine: None,
            sets: None,
            read: None,
        };
        match reads.first() {
            None | Some(LastTimeRead::Unknown(_)) => {
                Err(Refusal::Read(DomainRefusal::UnknownMovement(self.movement)))
            }
            Some(LastTimeRead::Untrained(_)) => Ok(untrained),
            Some(LastTimeRead::Trained(_, last)) => {
                let mut receipt = ReadReceipt::default();
                receipt.saw_workout(last.workout());
                for noted in last.sets() {
                    receipt.saw_set(noted.set());
                }

                Ok(LastTimeOut {
                    session: Some(SessionOut::from(last.workout())),
                    routine: last.workout().shown_name().map(str::to_owned),
                    sets: Some(last.sets().iter().map(SetOut::from).collect()),
                    read: TallyOut::new(&receipt),
                    ..untrained
                })
            }
        }
    }
}
