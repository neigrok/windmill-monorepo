use product_roadmap::reads::activity::ActivityEvent;
use serde::Serialize;

// The events after the asked seq, oldest first, as the web's activity log reads them.
#[derive(Serialize)]
pub struct ActivityOut {
    events: Vec<EventOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventOut {
    id: String,
    seq: u64,
    at: u64,
    actor: String,
    verb: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    node_id: Option<String>,
    label: String,
    kind: &'static str,
    summary: String,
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
        let told = event.first();

        Self {
            id: event.seq().value().to_string(),
            seq: event.seq().value(),
            at: event.at().millis(),
            actor: event.actor().to_owned(),
            verb: told.verb().name(),
            node_id: told.step().map(|step| step.as_str().to_owned()),
            label: told.label().to_owned(),
            kind: told.kind().map_or("", |hue| hue.name()),
            summary: event.summary().to_owned(),
        }
    }
}
