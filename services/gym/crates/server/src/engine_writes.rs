use std::sync::Arc;

use actions::errors::WriteFailure;
use actions::writes::{DoorAnswer, WriteAction, Writes};
use binding::declarations::Declarations;
use binding::door::write_action::DoorAdmits;
use product_gym::ids::AccountId;
use service_shell::engine::calls::ToolCalls;
use service_shell::engine::turns::AccountTurns;
use service_shell::errors::Unturned;
use sync_core::json::ObjectBuilder;

use crate::service::{GymDoorDesk, GymEngine};

// The writes of the doors that are no sync door, each one call of the engine on a turn of its account's share.
pub struct EngineWrites {
    turns: AccountTurns,
    engine: Arc<GymEngine>,
    desk: Arc<GymDoorDesk>,
}

impl EngineWrites {
    pub fn new(turns: AccountTurns, engine: Arc<GymEngine>, desk: Arc<GymDoorDesk>) -> Self {
        Self {
            turns,
            engine,
            desk,
        }
    }
}

impl Writes for EngineWrites {
    async fn write<A: WriteAction + 'static>(
        &self,
        account: &AccountId,
        action: A,
    ) -> Result<DoorAnswer<A::Answer>, WriteFailure> {
        let caller = Declarations::engine_account(account).map_err(WriteFailure::Account)?;

        let engine = Arc::clone(&self.engine);
        let desk = Arc::clone(&self.desk);
        let admitting = caller.clone();
        // Boxed, as the engine's call state is large.
        let work = Box::pin(async move {
            let admits = DoorAdmits::new(&action, &desk, &admitting);
            let args = ObjectBuilder::new().object();
            let called = ToolCalls::call(&*engine, &admitting, None, A::NAME, &args, &admits);
            let admitted = called.await.map_err(WriteFailure::Call)?;

            Ok(admits.answer(&admitted)?)
        });

        match self.turns.run(&caller, work).await {
            Ok(answered) => answered,
            Err(Unturned::Exchanges { most }) => Err(WriteFailure::Exchanges { most }),
            Err(Unturned::Threads(refusal)) => Err(WriteFailure::Unserved(refusal)),
        }
    }
}
