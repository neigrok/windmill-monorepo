use actions::list_weigh_ins::ListWeighInsAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::body::WeighIn;
use product_gym::time::Day;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::NumberOut;

// `list_bodyweight`: what the person weighed, oldest first, from one day to another with both of them.
pub struct ListBodyweight {
    from: Option<Day>,
    to: Option<Day>,
}

#[derive(Serialize)]
pub struct WeighInsOut {
    entries: Vec<WeighInOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeighInOut {
    date_local: String,
    weight_kg: NumberOut,
}

impl From<&WeighIn> for WeighInOut {
    fn from(weigh_in: &WeighIn) -> Self {
        Self {
            date_local: weigh_in.day().text(),
            weight_kg: NumberOut::new(weigh_in.weight().kg()),
        }
    }
}

impl ToolCall for ListBodyweight {
    type Out = WeighInsOut;

    const EFFECT: Effect = Effect::Read;

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        Ok(Self {
            from: arguments.optional_day("from")?,
            to: arguments.optional_day("to")?,
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<WeighInsOut, Refusal> {
        let weigh_ins = gym.read(ListWeighInsAction::new(self.from, self.to)).await?;

        Ok(WeighInsOut {
            entries: weigh_ins.iter().map(WeighInOut::from).collect(),
        })
    }
}
