use std::future::Future;

use actions::errors::{ReadFailure, WriteFailure};
use actions::reads::{ReadAction, Reads};
use actions::writes::{DoorAnswer, WriteAction, Writes};
use product_gym::addresses::AppOrigin;
use product_gym::ids::AccountId;
use product_gym::proposal::{Door, ProposalSource};
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::{Caller, Effect, ToolAnswer};

use crate::refusals::Refusal;

// One call of one tool: its arguments read whole, then its answer made from the caller's gym.
pub trait ToolCall: Sized + Send {
    type Out: Serialize;

    // What the call has done by the time it is answered.
    const EFFECT: Effect;
    // The longest answer the tool sends, where its own promise is tighter than the endpoint's.
    const MOST_BYTES: Option<usize> = None;

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal>;

    fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> impl Future<Output = Result<Self::Out, Refusal>> + Send;
}

// The gym of whoever calls, through the two ports its tools stand on.
pub struct AccountGym<'a, R, W> {
    reads: &'a R,
    writes: &'a W,
    origin: &'a AppOrigin,
    account: AccountId,
    source: ProposalSource,
}

impl<'a, R: Reads, W: Writes> AccountGym<'a, R, W> {
    // What the caller proposes is its connection's: the next one from it takes the place of the one waiting.
    pub fn new(reads: &'a R, writes: &'a W, origin: &'a AppOrigin, caller: &Caller) -> Self {
        let connection = caller.credential().as_str().to_owned();
        let agent = caller.agent().as_str().to_owned();

        Self {
            reads,
            writes,
            origin,
            account: AccountId::new(caller.account().as_str()),
            source: ProposalSource::new(Door::Mcp, Some(connection), Some(agent), None),
        }
    }

    pub fn origin(&self) -> &AppOrigin {
        self.origin
    }

    pub fn source(&self) -> &ProposalSource {
        &self.source
    }

    pub async fn call<C: ToolCall>(
        &self,
        arguments: &Arguments<'_>,
    ) -> Result<ToolAnswer, Refusal> {
        let call = C::new(arguments)?;
        let out = call.answer(self).await?;

        let value = serde_json::to_value(out).map_err(|error| Refusal::Failed {
            detail: format!("the answer is no JSON: {error}"),
        })?;
        let answer = ToolAnswer::new(value, C::EFFECT);
        match C::MOST_BYTES {
            Some(most) if answer.bytes() > most => Err(Refusal::AnswerTooLong {
                bytes: answer.bytes(),
                most,
            }),
            Some(_) | None => Ok(answer),
        }
    }

    pub async fn read<A: ReadAction>(&self, action: A) -> Result<A::Answer, Refusal> {
        let read = self.reads.read(&self.account, &action).await;
        read.map_err(|failure| match failure {
            ReadFailure::Refused(refusal) => Refusal::Read(refusal),
            ReadFailure::NoLogTurn(_)
            | ReadFailure::Store(_)
            | ReadFailure::Write(_)
            | ReadFailure::Unsettled { .. } => {
                Refusal::unanswered(failure.is_transient(), failure.to_string())
            }
        })
    }

    pub async fn write<A: WriteAction + 'static>(&self, action: A) -> Result<A::Answer, Refusal> {
        let written = self.writes.write(&self.account, action).await;
        let written = written.map_err(|failure: WriteFailure| {
            Refusal::unanswered(failure.is_transient(), failure.to_string())
        })?;

        match written {
            DoorAnswer::Done(answer) => Ok(answer),
            DoorAnswer::Refused(refusal) => Err(Refusal::Write(refusal)),
            DoorAnswer::Stopped { code } => Err(Refusal::Stopped { code }),
        }
    }
}
