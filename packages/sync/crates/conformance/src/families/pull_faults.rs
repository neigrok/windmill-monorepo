use sync_core::id::ScopeRef;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;
use sync_replica::instance::puller::PullFaults;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;

// `refusal/pull-faults.json`: what each failed pull makes due over the runs of faults before it, `{returns}`.
pub fn runs(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let events = vector.input().get("events").and_then(Json::as_array);
        let events = events.ok_or_else(|| file.malformed(vector, "holds no list of events"))?;

        let mut faults = PullFaults::default();
        let mut returns = Vec::new();
        for event in events {
            let count = |member: &str| event.get(member)?.as_number().and_then(Number::safe_count);
            let scope = |scope: &Json| ScopeRef::new(scope.as_str()?).ok();
            let now = count("now").unwrap_or_default();

            let due = match event.get("op").and_then(Json::as_str) {
                Some("served") => {
                    faults = faults.served(now);
                    None
                }
                Some("failed") => {
                    let scopes = event.get("scopes").and_then(Json::as_array).unwrap_or_default();
                    let scopes = scopes.iter().map(scope).collect::<Option<Vec<ScopeRef>>>();
                    let status = count("status").and_then(|status| u16::try_from(status).ok());
                    let (Some(scopes), Some(status)) = (scopes, status) else {
                        return Err(file.malformed(vector, "a failure lacks scopes or a status"));
                    };
                    let (failed, due) = faults.failed(&scopes, status, now);
                    faults = failed;
                    due
                }
                Some("ended") => {
                    let Some(scope) = event.get("scope").and_then(scope) else {
                        return Err(file.malformed(vector, "an end names no scope"));
                    };
                    faults = faults.ended(&scope);
                    None
                }
                Some("clear") => {
                    faults = PullFaults::default();
                    None
                }
                Some(_) | None => return Err(file.malformed(vector, "holds no known event")),
            };
            let due = due.map_or(Json::Null, |due| Json::String(due.to_string().into()));
            returns.push(due);
        }

        let answer = ObjectBuilder::new().json("returns", Json::Array(returns.into())).object();
        answers.push((vector.name().clone(), answer));
    }

    Ok(answers)
}
