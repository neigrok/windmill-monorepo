use sync_core::json::Json;
use sync_core::number::Number;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::tables::ProbeTables;
use sync_server::actions::pull::PullLimits;
use sync_server::actions::push::PushLimits;
use sync_server::ports::store::Store;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::families::cut_store::{Cut, Cuts};
use crate::families::live::LiveDevices;
use crate::families::probe_server::ProbeServer;
use crate::families::sent::SentRequest;
use crate::names::EntryName;
use crate::runner::{Answer, Run};
use crate::stores::CorpusStore;

// `protocol/*.jsonl` as its server lives it: seeded from the header, it answers each http line in order,
// lost or not, sends each device the frames it is delivered, takes the state a restore loads, and ends in
// one state with no frame left over. The other lines are a client's.
pub async fn transcript<C>(file: &CorpusFile, stores: &C) -> Result<Run, CorpusError>
where
    C: CorpusStore<MemoryProbeTables, Store: Store<ProductStorage: ProbeTables>>,
{
    let mut lines = file.lines()?;
    let header = lines.next().map(|(_, header)| header);
    let registry = header.and_then(|header| header.get("registry")).and_then(Json::as_str);
    let state = header.and_then(|header| header.get("server"));
    let (Some("probe"), Some(state)) = (registry, state) else {
        return Err(file.malformed_line(1, "the header names no server of the probe"));
    };

    let mut devices = LiveDevices::new(file)?;
    let mut server = ProbeServer::new(stores, state).await;
    let mut answers = Vec::new();
    for (line, entry) in lines {
        let malformed = |reason| file.malformed_line(line, reason);

        if let Some(endpoint) = entry.get("http") {
            let sent = SentRequest::new(entry).map_err(malformed)?;
            let response = match (&server, endpoint.as_str()) {
                (Err(error), _) => Ok(Json::String(format!("refused: {error}").into())),
                (Ok(server), Some("push")) => {
                    let cuts = injected(file, line, entry)?;
                    server.push(&sent, PushLimits::new(), cuts).await
                }
                (Ok(server), Some("pull")) => {
                    devices.follow(server, entry).await.map_err(malformed)?;
                    server.pull(&sent, PullLimits::new()).await
                }
                (Ok(server), Some("hello")) => server.hello(&sent).await,
                (Ok(_), Some(_) | None) => Err("http names no endpoint"),
            };
            let response = response.map_err(malformed)?;
            let answer = Answer::new(EntryName::line(line, "response"), response);
            answers.push(answer.with_statements(stores.take_statements().await?));
        }
        if let Some(frame) = entry.get("frame") {
            let sent = devices.deliver(entry, frame).map_err(malformed)?;
            answers.push(Answer::new(EntryName::line(line, "frame"), sent));
        }
        if entry.get("server").and_then(Json::as_str) == Some("load") {
            let Some(state) = entry.get("state") else {
                return Err(malformed("a load has no state"));
            };
            server = ProbeServer::new(stores, state).await;
        }
        if entry.get("end").is_some() {
            let state = match &server {
                Ok(server) => server.state().await,
                Err(error) => Ok(Json::String(format!("refused: {error}").into())),
            };
            let state =
                state.unwrap_or_else(|error| Json::String(format!("refused: {error}").into()));
            answers.push(Answer::new(EntryName::line(line, "server"), state));

            let undelivered = devices.undelivered().map_err(malformed)?;
            let undelivered = undelivered.into_iter();
            answers.extend(
                undelivered.map(|frame| Answer::new(EntryName::line(line, "undelivered"), frame)),
            );
        }
    }
    Ok(Run::new(answers))
}

// `inject: {budget?, fault?: [n]}` of a push line.
pub fn injected(file: &CorpusFile, line: usize, entry: &Json) -> Result<Cuts, CorpusError> {
    let injected = entry.get("inject");
    let mut cuts = Cuts::new();

    if let Some(budget) = injected.and_then(|injected| injected.get("budget")) {
        let Some(budget) = budget.as_number().and_then(Number::safe_count) else {
            return Err(file.malformed_line(line, "inject.budget is not a safe count"));
        };
        cuts = cuts.with_budget(budget);
    }

    let faults = injected.and_then(|injected| injected.get("fault")).and_then(Json::as_array);
    for n in faults.unwrap_or_default() {
        let Some(n) = n.as_number().and_then(Number::safe_count) else {
            return Err(file.malformed_line(line, "inject.fault names no intent number"));
        };
        cuts = cuts.with_cut(n, Cut::Fault);
    }
    Ok(cuts)
}
