use domain::reads::activity::{ActivityEvent, Change, LinkedFrom, Told};
use domain::records::Hue;
use serde::Serialize;

// The events after the asked seq, oldest first, as the web's activity log reads them.
#[derive(Serialize)]
pub struct ActivityOut {
    events: Vec<EventOut>,
}

// `changes` is all the act did. One of them again, beside the English `summary`, is for the pages opened before it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventOut {
    id: String,
    seq: u64,
    at: u64,
    actor: String,
    changes: Vec<ChangeOut>,
    verb: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    node_id: Option<String>,
    label: String,
    kind: &'static str,
    summary: String,
}

// What the act did by one verb: `count` steps, links or kinds, the first of them in `named`.
#[derive(Serialize)]
pub struct ChangeOut {
    verb: &'static str,
    count: usize,
    named: Vec<ToldOut>,
}

// A step or a kind by the name and the hue it goes by now; `from` is the step a link comes from.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToldOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    node_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<FromOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind_id: Option<String>,
    label: String,
    kind: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FromOut {
    node_id: String,
    label: String,
    kind: &'static str,
}

impl From<Vec<ActivityEvent>> for ActivityOut {
    fn from(events: Vec<ActivityEvent>) -> Self {
        Self {
            events: events.iter().map(EventOut::from).collect(),
        }
    }
}

impl From<&ActivityEvent> for EventOut {
    fn from(event: &ActivityEvent) -> Self {
        let mut changes = event.changes().iter();
        let shown =
            changes.find(|change| change.verb().shown_by_summary()).or(event.changes().first());
        let told = shown.and_then(|change| change.named().first());

        Self {
            id: event.seq().value().to_string(),
            seq: event.seq().value(),
            at: event.at().millis(),
            actor: event.actor().to_owned(),
            changes: event.changes().iter().map(ChangeOut::from).collect(),
            verb: shown.map_or("", |change| change.verb().name()),
            node_id: told.and_then(Told::step).map(|step| step.as_str().to_owned()),
            label: told.map_or("", Told::label).to_owned(),
            kind: told.and_then(Told::kind).map_or("", Hue::name),
            summary: event.summary().to_owned(),
        }
    }
}

impl From<&Change> for ChangeOut {
    fn from(change: &Change) -> Self {
        Self {
            verb: change.verb().name(),
            count: change.count(),
            named: change.named().iter().map(ToldOut::from).collect(),
        }
    }
}

impl From<&Told> for ToldOut {
    fn from(told: &Told) -> Self {
        Self {
            node_id: told.step().map(|step| step.as_str().to_owned()),
            from: told.from().map(FromOut::from),
            kind_id: told.kind_id().map(|kind| kind.as_str().to_owned()),
            label: told.label().to_owned(),
            kind: told.kind().map_or("", Hue::name),
        }
    }
}

impl From<&LinkedFrom> for FromOut {
    fn from(from: &LinkedFrom) -> Self {
        Self {
            node_id: from.step().as_str().to_owned(),
            label: from.label().to_owned(),
            kind: from.kind().map_or("", Hue::name),
        }
    }
}
