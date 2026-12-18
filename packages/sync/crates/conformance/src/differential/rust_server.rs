use sync_core::json::{Json, ObjectBuilder};
use sync_core::limits::ByteCount;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::tables::ProbeTables;
use sync_server::actions::pull::PullLimits;
use sync_server::actions::push::PushLimits;
use sync_server::admission::bounds::Bounds;
use sync_server::ports::store::Store;

use crate::differential::server::DifferentialServer;
use crate::differential::step::Step;
use crate::errors::ServerFault;
use crate::families::cut_store::Cuts;
use crate::families::probe_server::ProbeServer;
use crate::families::requests::CallVector;
use crate::families::sent::SentRequest;
use crate::stores::CorpusStore;

// The Rust server over a corpus store: the probe's engine, started again by each seed, reading each line as
// the corpus's readers read an entry. Its live events are the frames each request published. Its dumps read
// the store alone, so one seed's steps build one store through the engine; once they are done, the store's
// dump must seed it again as it is.
pub struct RustServer<'c, C: CorpusStore<MemoryProbeTables>> {
    stores: &'c C,
    bounds: Bounds,
    server: Option<ProbeServer<'c, C>>,
    published: usize,
}

impl<'c, C> RustServer<'c, C>
where
    C: CorpusStore<MemoryProbeTables, Store: Store<ProductStorage: ProbeTables>>,
{
    pub fn new(stores: &'c C, push_response: ByteCount) -> Self {
        Self {
            stores,
            bounds: Bounds::new().shrink_push_response(push_response),
            server: None,
            published: 0,
        }
    }

    // What the step's request answers beside its op, or why it is not served.
    async fn serve(&mut self, step: &Step) -> Result<ObjectBuilder, String> {
        if let Step::Seed { state } = step {
            let started = ProbeServer::new(self.stores, state).await;
            let started = started.map_err(|error| error.to_string())?;
            self.server = Some(started.with_bounds(self.bounds));
            self.published = 0;
            return Ok(ObjectBuilder::new().bool("seeded", true));
        }

        let Some(server) = &self.server else {
            return Err("no state is seeded yet".to_string());
        };
        let line = step.line();
        let answered = match step {
            Step::Seed { .. } => unreachable!("a seed is served above"),
            Step::Push { .. } => {
                let sent = SentRequest::new(&line)?;
                let response = server.push(&sent, PushLimits::new(), Cuts::new()).await?;
                ObjectBuilder::new().json("response", response)
            }
            Step::Call { .. } => {
                let call = CallVector::new(&line)?;
                ObjectBuilder::new().json("result", server.call(call).await)
            }
            Step::Pull { .. } => {
                let sent = SentRequest::new(&line)?;
                let response = server.pull(&sent, PullLimits::new()).await?;
                ObjectBuilder::new().json("response", response)
            }
            Step::Hello { .. } => {
                let sent = SentRequest::new(&line)?;
                return Ok(ObjectBuilder::new().json("response", server.hello(&sent).await?));
            }
            Step::Dump => {
                let state = server.read_state().await.map_err(|error| error.to_string())?;
                return Ok(ObjectBuilder::new().json("state", state));
            }
            Step::Digests => {
                let digests = server.digests().await.map_err(|error| error.to_string())?;
                return Ok(ObjectBuilder::new().json("digests", digests));
            }
        };

        let Json::Array(frames) = server.live()? else {
            unreachable!("the live events are a list");
        };
        let fresh = frames.get(self.published..).unwrap_or_default();
        self.published = frames.len();
        Ok(answered.json("live", Json::Array(fresh.into())))
    }
}

impl<'c, C> DifferentialServer for RustServer<'c, C>
where
    C: CorpusStore<MemoryProbeTables, Store: Store<ProductStorage: ProbeTables>>,
{
    async fn answer(&mut self, step: &Step) -> Result<Json, ServerFault> {
        let op = step.op();
        let served = self.serve(step).await;
        let statements = self.stores.take_statements().await;

        let answer = match (served, statements) {
            (Ok(answer), Ok(_)) => answer.str("op", op).object(),
            (Err(reason), _) => {
                let error = format!("{op}: {reason}");
                ObjectBuilder::new().str("op", op).str("error", &error).object()
            }
            (Ok(_), Err(fault)) => {
                let error = format!("{op}: its statements could not be counted: {fault}");
                ObjectBuilder::new().str("op", op).str("error", &error).object()
            }
        };
        Ok(answer)
    }

    async fn finish(&mut self) -> Result<(), ServerFault> {
        let Some(server) = &self.server else {
            return Ok(());
        };
        match server.state().await {
            Ok(_) => Ok(()),
            Err(error) => {
                let reason = format!("store's dump does not seed it again as it is: {error}");
                Err(ServerFault::new("Rust server", &reason))
            }
        }
    }
}
