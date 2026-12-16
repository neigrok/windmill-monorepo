use std::sync::Arc;

use axum::response::Response;
use sync_core::limits::{ByteCount, PULL_PAGE_BYTES};
use sync_server::envelope::{Answer, Envelope, Received};
use sync_server::errors::{ActionFault, EngineRefusal, Panic};
use sync_server::ports::store::Epoch;
use sync_server::threads::EngineThreads;

use sync_server::client::Client;

use crate::actions::Actions;
use crate::allowance::{Allowance, Share};
use crate::answer::HeldAnswer;
use crate::errors::Unserved;
use crate::exchange::Exchange;
use crate::head::{AddressSource, RequestHead};
use crate::line::Operation;
use crate::live::handshake::Origins;

// What the doors share: the actions, the threads pushes and pulls run on, what their exchanges may hold, and
// whom they trust for an address and a live socket's origin.
pub struct Doors<A> {
    actions: Arc<A>,
    engine: Arc<EngineThreads>,
    allowance: Arc<Allowance>,
    addresses: AddressSource,
    origins: Origins,
    epoch: Epoch,
}

impl<A: Actions> Doors<A> {
    // `held` is what its exchanges may hold in memory, which the service knows its room for, `origins` the
    // pages a browser may open a live socket from, and `epoch` the store's as the service started: it
    // changes only while no service runs.
    pub fn new(
        actions: A,
        engine: Arc<EngineThreads>,
        held: ByteCount,
        addresses: AddressSource,
        origins: Origins,
        epoch: Epoch,
    ) -> Self {
        let allowance = Allowance::new(held, engine.workers());
        Self {
            actions: Arc::new(actions),
            engine,
            allowance: Arc::new(allowance),
            addresses,
            origins,
            epoch,
        }
    }

    pub fn actions(&self) -> &Arc<A> {
        &self.actions
    }

    pub fn allowance(&self) -> &Arc<Allowance> {
        &self.allowance
    }

    pub fn addresses(&self) -> &AddressSource {
        &self.addresses
    }

    pub fn origins(&self) -> &Origins {
        &self.origins
    }

    // Whom a head is served as. Its refusal is final, so a body is only read for an account or for the
    // anonymous, and the action, which checks again, sees it whole.
    pub async fn envelope(&self, head: &RequestHead) -> Result<Envelope, Unserved> {
        let lines = head.lines();
        let received = Received::new(head.schema(), &lines, &[]);
        let envelope = self.actions.envelope(&received).await?;
        Ok(envelope)
    }

    // Once the stop begins no more of a body is waited for: the engine would refuse what it asks.
    pub async fn read_body(
        &self,
        exchange: &mut Exchange,
        share: &mut Share,
    ) -> Result<Vec<u8>, Unserved> {
        tokio::select! {
            biased;
            body = exchange.read_body(share) => body,
            () = self.engine.closed() => Err(EngineRefusal::Closed.into()),
        }
    }

    // A client's work on the engine's threads, once it has a turn of its client's and then one of theirs, and
    // the answer it made. It is refused before it begins where its share has no room for a page beside its
    // body, and after it where none is left for the answer: what it wrote stays, and is answered when asked again.
    pub async fn run<W>(
        &self,
        operation: Operation,
        mut share: Share,
        work: W,
    ) -> Result<HeldAnswer, Unserved>
    where
        W: Future<Output = Result<Answer, ActionFault>> + Send + 'static,
    {
        let turn = tokio::select! {
            turn = share.turn() => turn,
            () = self.engine.closed() => return Err(EngineRefusal::Closed.into()),
        };

        let answered = async move {
            let _turn = turn;
            share.hold(share.bytes() + PULL_PAGE_BYTES.get())?;
            let answer = work.await?;
            let held = HeldAnswer::new(answer, share)?;
            Ok(held)
        };
        let logged = async move {
            let answered: Result<HeldAnswer, Unserved> = Panic::catch(answered).await;
            answered.map_err(|unserved| unserved.logged(operation))
        };
        self.engine.run(logged).await?
    }

    // The answer an exchange ends in: its action's, or the door's own where there is none. A refused
    // request's body is taken in under its address's share, until the stop begins, and with none left its
    // connection closes on it.
    pub async fn answer(
        &self,
        mut exchange: Exchange,
        answered: Result<HeldAnswer, Unserved>,
    ) -> Response {
        let unserved = match answered {
            Ok(answer) => {
                let outcome = answer.outcome();
                return answer.response(outcome, exchange.into_line());
            }
            Err(unserved) => unserved.logged(exchange.operation()),
        };
        exchange.settle(unserved.name());

        let address = Client::Address(exchange.address());
        if let Ok(_share) = self.allowance.share(address) {
            tokio::select! {
                biased;
                () = exchange.drain_body() => {}
                () = self.engine.closed() => {}
            }
        }

        let server_now = self.actions.server_now();
        let answer = Answer::refused(unserved.code(), &self.epoch, server_now);
        HeldAnswer::unheld(answer).response(unserved.name(), exchange.into_line())
    }
}
