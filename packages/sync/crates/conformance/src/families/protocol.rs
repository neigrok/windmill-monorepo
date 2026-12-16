use sync_core::json::Json;
use sync_core::number::Number;
use sync_server::actions::pull::PullLimits;
use sync_server::actions::push::PushLimits;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::families::cut_store::{Cut, Cuts};
use crate::families::probe_server::ProbeServer;
use crate::families::sent::SentRequest;
use crate::names::EntryName;

// `protocol/*.jsonl` as its server lives it: seeded from the header, it answers each http line in order,
// lost or not, takes the state a restore loads, and ends in one state. The other lines are a client's.
pub fn transcripts(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut lines = file.lines()?;
    let header = lines.next().map(|(_, header)| header);
    let registry = header.and_then(|header| header.get("registry")).and_then(Json::as_str);
    let state = header.and_then(|header| header.get("server"));
    let (Some("probe"), Some(state)) = (registry, state) else {
        return Err(file.malformed_line(1, "the header names no server of the probe"));
    };

    let mut server = ProbeServer::new(state);
    let mut answers = Vec::new();
    for (line, entry) in lines {
        let malformed = |reason| file.malformed_line(line, reason);

        if let Some(endpoint) = entry.get("http") {
            let sent = SentRequest::new(entry).map_err(malformed)?;
            let response = match endpoint.as_str() {
                Some("push") => server.push(&sent, PushLimits::new(), injected(file, line, entry)?),
                Some("pull") => server.pull(&sent, PullLimits::new()),
                Some("hello") => server.hello(&sent),
                Some(_) | None => Err("http names no endpoint"),
            };
            let response = response.map_err(malformed)?;
            answers.push((EntryName::line(line, "response"), response));
        }
        if entry.get("server").and_then(Json::as_str) == Some("load") {
            let Some(state) = entry.get("state") else {
                return Err(malformed("a load has no state"));
            };
            server = ProbeServer::new(state);
        }
        if entry.get("end").is_some() {
            answers.push((EntryName::line(line, "server"), server.state().clone()));
        }
    }
    Ok(answers)
}

// `inject: {budget?, fault?: [n]}` of a push line.
fn injected(file: &CorpusFile, line: usize, entry: &Json) -> Result<Cuts, CorpusError> {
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
