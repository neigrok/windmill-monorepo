use actions::read_last_times::{LastTimeRead, ReadLastTimesAction};
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::ids::MovementId;
use product_gym::reads::receipt::ReadReceipt;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::{SessionOut, SetOut, TallyOut};

// `get_last_times`: the last time of each of these movements, in the order asked, and the ids that name none.
pub struct GetLastTimes {
    asked: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastTimesOut {
    exercises: Vec<TrainedOut>,
    missing_exercise_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read: Option<TallyOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrainedOut {
    exercise_id: String,
    trained: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<SessionOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sets: Option<Vec<SetOut>>,
}

impl ToolCall for GetLastTimes {
    type Out = LastTimesOut;

    const EFFECT: Effect = Effect::Read;
    const MOST_BYTES: Option<usize> = Some(262_144);

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let asked = arguments.sent_ids("exerciseIds")?;
        Ok(Self {
            asked: asked.into_iter().map(str::to_owned).collect(),
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<LastTimesOut, Refusal> {
        let asked = self.asked.iter().filter_map(|id| MovementId::new(id).ok()).collect();
        let reads = gym.read(ReadLastTimesAction::new(asked)).await?;

        let mut exercises = Vec::new();
        let mut receipt = ReadReceipt::default();
        for read in &reads {
            match read {
                LastTimeRead::Unknown(_) => {}
                LastTimeRead::Untrained(movement) => exercises.push(TrainedOut {
                    exercise_id: movement.as_str().to_owned(),
                    trained: false,
                    session: None,
                    sets: None,
                }),
                LastTimeRead::Trained(movement, last) => {
                    receipt.saw_workout(last.workout());
                    for noted in last.sets() {
                        receipt.saw_set(noted.set());
                    }
                    exercises.push(TrainedOut {
                        exercise_id: movement.as_str().to_owned(),
                        trained: true,
                        session: Some(SessionOut::from(last.workout())),
                        sets: Some(last.sets().iter().map(SetOut::from).collect()),
                    });
                }
            }
        }

        let is_known = |id: &str| exercises.iter().any(|known| known.exercise_id == id);
        let missing_exercise_ids = self.asked.iter().filter(|id| !is_known(id)).cloned().collect();
        Ok(LastTimesOut {
            exercises,
            missing_exercise_ids,
            read: TallyOut::new(&receipt),
        })
    }
}
