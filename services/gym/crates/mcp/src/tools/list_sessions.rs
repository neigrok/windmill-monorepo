use actions::list_workouts::ListWorkoutsAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::ids::WorkoutId;
use product_gym::reads::history::{PageCursor, PageLimit};
use product_gym::reads::receipt::ReadReceipt;
use product_gym::time::EpochMillis;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::{LogRowOut, TallyOut};

// `list_sessions`: a page of the log, newest first, and where the next one begins.
pub struct ListSessions {
    cursor: Option<PageCursor>,
    count: usize,
}

impl ListSessions {
    pub const PAGE: usize = 20;
}

#[derive(Serialize)]
pub struct SessionsOut {
    sessions: Vec<LogRowOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<CursorOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read: Option<TallyOut>,
}

// The page's last row, as the call of the next page sends it. A last page has none.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorOut {
    before: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    before_id: Option<String>,
}

impl From<&PageCursor> for CursorOut {
    fn from(cursor: &PageCursor) -> Self {
        Self {
            before: cursor.at().millis(),
            before_id: cursor.workout().map(|workout| workout.as_str().to_owned()),
        }
    }
}

impl ToolCall for ListSessions {
    type Out = SessionsOut;

    const EFFECT: Effect = Effect::Read;

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let before = arguments.optional_whole("before", EpochMillis::entered)?;
        let before_id = arguments.optional_id("beforeId", WorkoutId::new)?;
        let count = arguments.limit(Self::PAGE, *PageLimit::RANGE.end())?;

        let cursor = match (before, before_id) {
            (Some(at), workout) => Some(PageCursor::new(at, workout)?),
            (None, None) => None,
            (None, Some(_)) => return Err(Refusal::CursorIdAlone),
        };
        Ok(Self { cursor, count })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<SessionsOut, Refusal> {
        let page = gym.read(ListWorkoutsAction::new(self.cursor, self.count)).await?;

        let mut receipt = ReadReceipt::default();
        for row in page.rows() {
            receipt.saw_workout(row.workout());
        }
        Ok(SessionsOut {
            sessions: page.rows().iter().map(LogRowOut::from).collect(),
            next: page.next().map(CursorOut::from),
            read: TallyOut::new(&receipt),
        })
    }
}
