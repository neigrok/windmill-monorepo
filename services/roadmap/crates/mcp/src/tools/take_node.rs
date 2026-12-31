use domain::agents::agent::{SentAgent, ServedKinds};
use domain::errors::ServedKindsError;
use domain::ids::{AgentId, FolderId};
use domain::values::{AgentLabel, KindLabel};
use serde_json::{Value, json};
use service_mcp::arguments::{ArgumentRefusal, Arguments};

use crate::arguments::{Refusal, SentText};
use crate::tools::list_trees::ListTrees;

// `take_node`: an agent asks for a step, as its runner sends it. None is handed out yet, whatever `ready` says.
pub struct TakeNode {
    sent: SentAgent,
}

impl TakeNode {
    pub fn new(arguments: &Arguments<'_>) -> Result<TakeNode, Refusal> {
        let agent = arguments.required_string("agent", Some(AgentId::MAX_CHARS))?;
        let id = AgentId::new(agent).map_err(|_| Refusal::AgentIdMark {
            agent: agent.to_owned(),
        })?;

        let name = arguments.required_string("name", Some(AgentLabel::MAX_CHARS))?;
        let name = AgentLabel::new(name).map_err(|error| Refusal::TextsTooLong {
            texts: vec![SentText::new("name".to_owned(), error)],
        })?;

        let folder = arguments.required_string("folder", Some(ListTrees::FOLDER_CHARS))?;
        let folder = FolderId::new(folder).map_err(|_| Refusal::NoSuchFolder {
            folder: folder.to_owned(),
        })?;

        let kinds = arguments.ids("kinds", ServedKinds::MOST, KindLabel::MAX_CHARS)?;
        let Some(kinds) = kinds else {
            return Err(ArgumentRefusal::MissingArgument {
                path: "kinds".to_owned(),
            }
            .into());
        };
        let served = ServedKinds::new(folder, &kinds).map_err(|error| match error {
            ServedKindsError::Count { most } => Refusal::KindNameCount { max: most },
            ServedKindsError::Name { index, error } => Refusal::TextsTooLong {
                texts: vec![SentText::new(format!("kinds[{index}]"), error)],
            },
        })?;

        arguments.required_bool("ready")?;

        Ok(TakeNode {
            sent: SentAgent::new(id, name, served),
        })
    }

    pub fn sent(&self) -> &SentAgent {
        &self.sent
    }

    pub fn answer(&self) -> Value {
        json!({"node": null, "holds": []})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // What a runner sends, with the arguments of `changes` in place of its own.
    fn sent(changes: Value) -> Value {
        let mut sent = json!({
            "agent": "laptop-1",
            "name": "windmill · Developer",
            "folder": "f_0000000000000001",
            "kinds": ["Developer", "Designer"],
            "ready": true,
        });
        for (name, value) in changes.as_object().unwrap() {
            sent[name] = value.clone();
        }

        sent
    }

    #[test]
    fn a_request_is_read_whole_and_answered_with_no_step_and_no_holds() {
        let sent = sent(json!({}));

        let call = TakeNode::new(&Arguments::new(&sent).unwrap()).unwrap();

        let folder = FolderId::new("f_0000000000000001").unwrap();
        let served = ServedKinds::new(folder, &["Designer", "Developer"]).unwrap();
        let laptop = SentAgent::new(
            AgentId::new("laptop-1").unwrap(),
            AgentLabel::new("windmill · Developer").unwrap(),
            served,
        );
        assert_eq!(call.sent(), &laptop);
        assert_eq!(call.answer(), json!({"node": null, "holds": []}));
    }

    #[test]
    fn a_request_that_is_not_sound_is_refused_by_the_argument_at_fault() {
        let unsound = [
            json!({"agent": null}),
            json!({"agent": "big laptop"}),
            json!({"agent": "a".repeat(65)}),
            json!({"name": " "}),
            json!({"name": "x".repeat(61)}),
            json!({"folder": "Big folder"}),
            json!({"kinds": null}),
            json!({"kinds": []}),
            json!({"kinds": ["1", "2", "3", "4", "5", "6", "7"]}),
            json!({"kinds": ["Developer", " "]}),
            json!({"kinds": ["Developer", "x".repeat(25)]}),
            json!({"ready": null}),
            json!({"ready": "yes"}),
        ];

        let refusals = unsound.map(|changes| {
            let sent = sent(changes);
            let refused = TakeNode::new(&Arguments::new(&sent).unwrap()).err().unwrap();
            refused.to_string()
        });

        assert_eq!(
            refusals,
            [
                "missing required argument \"agent\"",
                "agent \"big laptop\" may hold only the letters a to z and A to Z, digits, \"-\" and \"_\"",
                "agent is 65 characters, 1 over the 64 cap",
                "name holds nothing but white space",
                "name is 61 characters, 1 over the 60 cap",
                "no folder \"Big folder\" of yours. Call list_trees without \"folder\" to see each roadmap's folder.",
                "missing required argument \"kinds\"",
                "kinds must contain 1 to 6 names of kinds",
                "kinds has 7 items, max 6",
                "kinds[1] holds nothing but white space",
                "kinds[1] is 25 characters, 1 over the 24 cap",
                "missing required argument \"ready\"",
                "argument \"ready\" must be a boolean, got string",
            ]
        );
    }
}
