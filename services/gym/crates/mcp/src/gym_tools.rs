use std::sync::Arc;

use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::addresses::AppOrigin;
use service_mcp::arguments::Arguments;
use service_mcp::tools::{
    Caller, Catalogue, CatalogueError, ServerCard, ToolAnswer, ToolRefusal, Tools,
};

use crate::account_gym::AccountGym;
use crate::catalogue::{Contract, Grant, Tool};
use crate::tools::create_exercise::CreateExercise;
use crate::tools::create_routine::CreateRoutine;
use crate::tools::delete_note::DeleteNote;
use crate::tools::discard_session::DiscardSession;
use crate::tools::edit_note::EditNote;
use crate::tools::finish_session::FinishSession;
use crate::tools::get_last_times::GetLastTimes;
use crate::tools::get_session::GetSession;
use crate::tools::get_sessions::GetSessions;
use crate::tools::get_stats::GetStats;
use crate::tools::import_session::ImportSession;
use crate::tools::last_time::LastTime;
use crate::tools::list_bodyweight::ListBodyweight;
use crate::tools::list_exercises::ListExercises;
use crate::tools::list_notes::ListNotes;
use crate::tools::list_routines::ListRoutines;
use crate::tools::list_sessions::ListSessions;
use crate::tools::log_set::LogSet;
use crate::tools::log_sets::LogSets;
use crate::tools::propose_routine_change::ProposeRoutineChange;
use crate::tools::propose_routine_removal::ProposeRoutineRemoval;
use crate::tools::revoke_share::RevokeShare;
use crate::tools::save_note::SaveNote;
use crate::tools::share_session::ShareSession;
use crate::tools::start_session::StartSession;
use crate::tools::update_exercise::UpdateExercise;

// Gym's tools behind its MCP endpoint, over the reads and the writes of its accounts.
pub struct GymTools<R, W> {
    reads: R,
    writes: Arc<W>,
    origin: AppOrigin,
    contract: Contract,
}

impl<R, W> GymTools<R, W> {
    pub const INSTRUCTIONS: &str = "Gym: Coach in a friendly, informal voice. Before training decisions, including new \
        routines, review the user's goals, constraints and app history. Reuse known answers; get missing essentials \
        from the user before proposing or changing the plan. Make systematic changes tied to those goals and check \
        consistency across exercises, schedule, volume, progression and constraints. Existing-routine changes are \
        proposals: tell the user they await Apply. Log supplied workout facts without coaching intake. Retry lost \
        replies with the same ID and body. Loads are kg; times are epoch milliseconds. Each `read` tally covers its \
        reply; do not sum tallies across replies.";

    pub fn new(reads: R, writes: Arc<W>, origin: AppOrigin, contract: Contract) -> Self {
        Self {
            reads,
            writes,
            origin,
            contract,
        }
    }
}

impl<R: Reads, W: Writes> Tools for GymTools<R, W> {
    type Tool = Tool;

    fn catalogue(&self) -> Result<Catalogue<Tool>, CatalogueError> {
        let server = ServerCard::new(
            "windmill-gym",
            env!("CARGO_PKG_VERSION"),
            Self::INSTRUCTIONS,
        );
        let grants = Grant::all().into_iter().map(Grant::scope).collect();

        Catalogue::new(server, grants, self.contract.declared_tools(), Vec::new())
    }

    async fn call(
        &self,
        tool: Tool,
        arguments: &Arguments<'_>,
        caller: &Caller,
    ) -> Result<ToolAnswer, ToolRefusal> {
        let gym = AccountGym::new(&self.reads, &*self.writes, &self.origin, caller);

        let answered = match tool {
            Tool::ListRoutines => gym.call::<ListRoutines>(arguments).await,
            Tool::ListExercises => gym.call::<ListExercises>(arguments).await,
            Tool::ListSessions => gym.call::<ListSessions>(arguments).await,
            Tool::GetSession => gym.call::<GetSession>(arguments).await,
            Tool::GetSessions => gym.call::<GetSessions>(arguments).await,
            Tool::LastTime => gym.call::<LastTime>(arguments).await,
            Tool::GetLastTimes => gym.call::<GetLastTimes>(arguments).await,
            Tool::GetStats => gym.call::<GetStats>(arguments).await,
            Tool::ListNotes => gym.call::<ListNotes>(arguments).await,
            Tool::ListBodyweight => gym.call::<ListBodyweight>(arguments).await,
            Tool::CreateRoutine => gym.call::<CreateRoutine>(arguments).await,
            Tool::CreateExercise => gym.call::<CreateExercise>(arguments).await,
            Tool::SaveNote => gym.call::<SaveNote>(arguments).await,
            Tool::EditNote => gym.call::<EditNote>(arguments).await,
            Tool::ShareSession => gym.call::<ShareSession>(arguments).await,
            Tool::ProposeRoutineChange => gym.call::<ProposeRoutineChange>(arguments).await,
            Tool::ProposeRoutineRemoval => gym.call::<ProposeRoutineRemoval>(arguments).await,
            Tool::RevokeShare => gym.call::<RevokeShare>(arguments).await,
            Tool::DeleteNote => gym.call::<DeleteNote>(arguments).await,
            Tool::StartSession => gym.call::<StartSession>(arguments).await,
            Tool::LogSet => gym.call::<LogSet>(arguments).await,
            Tool::LogSets => gym.call::<LogSets>(arguments).await,
            Tool::ImportSession => gym.call::<ImportSession>(arguments).await,
            Tool::FinishSession => gym.call::<FinishSession>(arguments).await,
            Tool::UpdateExercise => gym.call::<UpdateExercise>(arguments).await,
            Tool::DiscardSession => gym.call::<DiscardSession>(arguments).await,
        };
        answered.map_err(|refusal| refusal.named(tool))
    }
}
