use actions::read_statistics::ReadStatisticsAction;
use actions::reads::Reads;
use actions::writes::Writes;
use domain::ids::MovementId;
use domain::reads::receipt::ReadReceipt;
use domain::reads::stats::{MovementLine, TrainedWeek};
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::{MarkOut, TallyOut};

// `get_stats`: the log by its weeks, and by its movements or one of them.
pub struct GetStats {
    movement: Option<MovementId>,
}

#[derive(Serialize)]
pub struct StatisticsOut {
    weeks: Vec<WeekOut>,
    movements: Vec<MovementLineOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read: Option<TallyOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekOut {
    started_at: u64,
    sessions: usize,
    working_sets: usize,
}

impl From<&TrainedWeek> for WeekOut {
    fn from(week: &TrainedWeek) -> Self {
        Self {
            started_at: week.week().start().millis(),
            sessions: week.workout_count(),
            working_sets: week.set_count(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovementLineOut {
    exercise_id: String,
    last_trained_at: u64,
    points: Vec<MarkOut>,
    #[serde(rename = "bestE1rm", skip_serializing_if = "Option::is_none")]
    best: Option<MarkOut>,
    heaviest: MarkOut,
}

impl From<&MovementLine> for MovementLineOut {
    fn from(line: &MovementLine) -> Self {
        Self {
            exercise_id: line.movement().as_str().to_owned(),
            last_trained_at: line.last_trained_at().millis(),
            points: line.tops().iter().map(MarkOut::from).collect(),
            best: line.best().as_ref().map(MarkOut::from),
            heaviest: MarkOut::from(&line.heaviest()),
        }
    }
}

impl ToolCall for GetStats {
    type Out = StatisticsOut;

    const EFFECT: Effect = Effect::Read;

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let movement = arguments.optional_id("exerciseId", MovementId::new)?;
        Ok(Self { movement })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<StatisticsOut, Refusal> {
        let statistics = gym.read(ReadStatisticsAction).await?;

        let mut receipt = ReadReceipt::default();
        for week in statistics.weeks() {
            receipt.saw_week(week.week());
        }
        let lines = statistics.movements().iter();
        let asked = lines
            .filter(|line| self.movement.as_ref().is_none_or(|asked| line.movement() == asked));
        Ok(StatisticsOut {
            weeks: statistics.weeks().iter().map(WeekOut::from).collect(),
            movements: asked.map(MovementLineOut::from).collect(),
            read: TallyOut::new(&receipt),
        })
    }
}
