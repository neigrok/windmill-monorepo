use sync_core::json::Json;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::tables::ProbeTables;
use sync_server::actions::pull::PullLimits;
use sync_server::actions::push::PushLimits;
use sync_server::ports::store::Store;

use crate::differential::server::DifferentialServer;
use crate::differential::step::Members;
use crate::families::cut_store::Cuts;
use crate::families::probe_server::ProbeServer;
use crate::families::requests::CallVector;
use crate::families::sent::SentRequest;
use crate::stores::CorpusStore;

// The Rust server over a corpus store: the probe's engine, started again by each seed, reading each line as
// the corpus's readers read an entry. Its live events are the frames each request published.
pub struct RustServer<'c, C: CorpusStore<MemoryProbeTables>> {
    stores: &'c C,
    server: Option<ProbeServer<'c, C>>,
    published: usize,
}

impl<'c, C> RustServer<'c, C>
where
    C: CorpusStore<MemoryProbeTables, Store: Store<Write: ProbeTables>>,
{
    pub fn new(stores: &'c C) -> Self {
        Self {
            stores,
            server: None,
            published: 0,
        }
    }

    // What the line's request answers beside its op, or why it is not served.
    async fn serve(&mut self, op: &str, line: &Json) -> Result<Members, String> {
        if op == "seed" {
            let Some(state) = line.get("state") else {
                return Err("the line holds no state".to_string());
            };
            let started = ProbeServer::new(self.stores, state).await;
            self.server = Some(started.map_err(|error| error.to_string())?);
            self.published = 0;
            return Ok(Members::new().bool("seeded", true));
        }

        let Some(server) = &self.server else {
            return Err("no state is seeded yet".to_string());
        };
        let answered = match op {
            "push" => {
                let sent = SentRequest::new(line)?;
                let response = server.push(&sent, PushLimits::new(), Cuts::new()).await?;
                Members::new().json("response", response)
            }
            "call" => {
                let call = CallVector::new(line)?;
                Members::new().json("result", server.call(call).await)
            }
            "pull" => {
                let sent = SentRequest::new(line)?;
                let response = server.pull(&sent, PullLimits::new()).await?;
                Members::new().json("response", response)
            }
            "hello" => {
                let sent = SentRequest::new(line)?;
                return Ok(Members::new().json("response", server.hello(&sent).await?));
            }
            "dump" => {
                let state = server.state().await.map_err(|error| error.to_string())?;
                return Ok(Members::new().json("state", state));
            }
            "digests" => {
                let digests = server.digests().await.map_err(|error| error.to_string())?;
                return Ok(Members::new().json("digests", digests));
            }
            _ => return Err("no such request".to_string()),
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
    C: CorpusStore<MemoryProbeTables, Store: Store<Write: ProbeTables>>,
{
    async fn answer(&mut self, line: &Json) -> Json {
        let op = line.get("op").and_then(Json::as_str).unwrap_or_default();
        let served = self.serve(op, line).await;
        let statements = self.stores.take_statements().await;

        match (served, statements) {
            (Ok(answer), Ok(_)) => answer.str("op", op).object(),
            (Err(reason), _) => {
                let error = format!("{op}: {reason}");
                Members::new().str("op", op).str("error", &error).object()
            }
            (Ok(_), Err(fault)) => {
                let error = format!("{op}: its statements could not be counted: {fault}");
                Members::new().str("op", op).str("error", &error).object()
            }
        }
    }
}
