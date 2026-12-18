use std::collections::{BTreeMap, BTreeSet};

use domain::deeds::{ActivityRow, Deed};
use serde_json::{Map, Value, json};

use crate::errors::CopyError;
use crate::verification::cpp_answers::CppAnswers;

// One tree's C++ activity events by seq, held to its rows written on what C++ names from the deed itself.
pub struct ActivityAnswer<'a> {
    events: BTreeMap<u64, &'a Value>,
}

impl<'a> ActivityAnswer<'a> {
    // The verbs the C++ feed still shows of commands the service burned: their events alone tell no row.
    pub const BURNED_VERBS: [&str; 3] = ["reordered-kinds", "rerouted", "tidied"];

    pub fn new(tree: &str, answer: &'a Value) -> Result<ActivityAnswer<'a>, CopyError> {
        let unread = || CopyError::UnreadAnswers {
            cause: format!("activity.json holds no list of events with seqs for {tree}"),
        };

        let events = answer.get("events").and_then(Value::as_array).ok_or_else(unread)?;
        let mut by_seq = BTreeMap::new();
        for event in events {
            let seq = event.get("seq").and_then(Value::as_u64).ok_or_else(unread)?;
            by_seq.insert(seq, event);
        }

        Ok(ActivityAnswer { events: by_seq })
    }

    // What the C++ feed names from a deed alone: its verb, its subject step, and the label or hue it told.
    pub fn told_event(deed: &Deed) -> Value {
        match deed {
            Deed::StepAdded { step, .. } => json!({"verb": "added", "nodeId": step.as_str()}),
            Deed::StepRemoved { step } => json!({"verb": "removed", "nodeId": step.as_str()}),
            Deed::StepRenamed { step, label } => {
                json!({"verb": "renamed", "nodeId": step.as_str(), "label": label})
            }
            Deed::StepRecolored { step, hue } => {
                json!({"verb": "recolored", "nodeId": step.as_str(), "kind": hue.name()})
            }
            Deed::Linked { to, .. } => json!({"verb": "linked", "nodeId": to.as_str()}),
            Deed::Unlinked { to, .. } => json!({"verb": "unlinked", "nodeId": to.as_str()}),
            Deed::KindAdded { hue, .. } => json!({"verb": "added-kind", "kind": hue.name()}),
            Deed::KindRemoved { .. } => json!({"verb": "removed-kind"}),
            Deed::KindRecolored { hue, .. } => {
                json!({"verb": "recolored-kind", "kind": hue.name()})
            }
            Deed::KindRenamed { label, .. } => json!({"verb": "renamed-kind", "label": label}),
            Deed::KindDescribed { .. } => json!({"verb": "described-kind"}),
        }
    }

    // Where the rows depart from the events: `/<seq>` for one a side lacks, `/<seq>/<member>` for a member.
    pub fn find_differences(&self, written: &[&ActivityRow]) -> Vec<String> {
        let rows: BTreeMap<u64, &ActivityRow> =
            written.iter().map(|row| (row.seq().value(), *row)).collect();
        let seqs: BTreeSet<&u64> = self.events.keys().chain(rows.keys()).collect();

        let mut differences = Vec::new();
        for seq in seqs {
            let (event, row) = match (self.events.get(seq), rows.get(seq)) {
                (Some(event), Some(row)) => (*event, *row),
                (Some(event), None) => {
                    let verb = event.get("verb").and_then(Value::as_str).unwrap_or_default();
                    if !ActivityAnswer::BURNED_VERBS.contains(&verb) {
                        differences.push(format!("/{seq}"));
                    }
                    continue;
                }
                (None, Some(_)) | (None, None) => {
                    differences.push(format!("/{seq}"));
                    continue;
                }
            };

            let told_at = json!({"at": row.at().millis()});
            let shown_at = json!({"at": event.get("at")});
            let at_differences = CppAnswers::find_differences(&shown_at, &told_at);
            differences.extend(at_differences.iter().map(|path| format!("/{seq}{path}")));

            let verb = event.get("verb").and_then(Value::as_str).unwrap_or_default();
            if ActivityAnswer::BURNED_VERBS.contains(&verb) {
                continue;
            }
            let Some(first) = row.deeds().deeds().first() else {
                differences.push(format!("/{seq}/verb"));
                continue;
            };
            let told = ActivityAnswer::told_event(first);
            let mut shown = Map::new();
            let named = ["verb", "nodeId"]
                .into_iter()
                .chain(["label", "kind"].into_iter().filter(|member| told.get(member).is_some()));
            for member in named {
                if let Some(value) = event.get(member) {
                    shown.insert(member.to_owned(), value.clone());
                }
            }
            let event_differences = CppAnswers::find_differences(&Value::Object(shown), &told);
            differences.extend(event_differences.iter().map(|path| format!("/{seq}{path}")));
        }

        differences
    }
}
