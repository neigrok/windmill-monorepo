use product_roadmap::agents::agent::{SentAgent, ServedKinds};
use product_roadmap::agents::assignments::AgentSteps;
use product_roadmap::agents::standings::HeldStanding;
use product_roadmap::errors::ServedKindsError;
use product_roadmap::ids::{AgentId, FolderId};
use product_roadmap::records::Parent;
use product_roadmap::values::{AgentLabel, KindLabel};
use serde_json::{Value, json};
use service_mcp::arguments::{ArgumentRefusal, Arguments};

use crate::arguments::{Refusal, SentText};
use crate::tools::list_trees::ListTrees;

// `take_node`: an agent asks for a step, as its runner sends it, and says whether it is ready for a new one.
pub struct TakeNode {
    sent: SentAgent,
    ready: bool,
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

        let ready = arguments.required_bool("ready")?;

        Ok(TakeNode {
            sent: SentAgent::new(id, name, served),
            ready,
        })
    }

    pub fn sent(&self) -> &SentAgent {
        &self.sent
    }

    pub fn ready(&self) -> bool {
        self.ready
    }

    // Ids alone: the runner reads the step itself.
    pub fn answer(&self, steps: &AgentSteps) -> Value {
        let node = |place: &Parent| json!({"treeId": place.tree().text(), "nodeId": place.step().as_str()});

        let holds: Vec<Value> = steps
            .holds()
            .iter()
            .map(|held| {
                let mut hold = node(held.place());
                hold["standing"] = match held.standing() {
                    HeldStanding::Workable => json!("workable"),
                    HeldStanding::Locked => json!("locked"),
                };
                hold
            })
            .collect();

        json!({"node": steps.next().map(node), "holds": holds})
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::agents::assignments::HeldStep;
    use product_roadmap::ids::{StepId, TreeId};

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
    fn a_request_is_read_whole() {
        let sent = sent(json!({"ready": false}));

        let call = TakeNode::new(&Arguments::new(&sent).unwrap()).unwrap();

        let folder = FolderId::new("f_0000000000000001").unwrap();
        let served = ServedKinds::new(folder, &["Designer", "Developer"]).unwrap();
        let laptop = SentAgent::new(
            AgentId::new("laptop-1").unwrap(),
            AgentLabel::new("windmill · Developer").unwrap(),
            served,
        );
        assert_eq!(call.sent(), &laptop);
        assert!(!call.ready());
    }

    #[test]
    fn an_agent_is_told_the_first_step_it_can_work_and_all_it_holds_or_that_there_is_none() {
        let held = |step: &str, standing: HeldStanding| {
            let tree = TreeId::new("t_0000000000000001").unwrap();
            HeldStep::new(Parent::new(tree, StepId::new(step).unwrap()), standing)
        };
        let sent = sent(json!({}));
        let call = TakeNode::new(&Arguments::new(&sent).unwrap()).unwrap();

        let answers = [
            vec![
                held("small-task", HeldStanding::Locked),
                held("big-task", HeldStanding::Workable),
                held("last-task", HeldStanding::Workable),
            ],
            vec![held("small-task", HeldStanding::Locked)],
            vec![],
        ]
        .map(|holds| call.answer(&AgentSteps::new(holds)));

        let tree = "t_0000000000000001";
        let small = json!({"treeId": tree, "nodeId": "small-task", "standing": "locked"});
        let big = json!({"treeId": tree, "nodeId": "big-task", "standing": "workable"});
        let last = json!({"treeId": tree, "nodeId": "last-task", "standing": "workable"});
        assert_eq!(
            answers,
            [
                json!({"node": {"treeId": tree, "nodeId": "big-task"}, "holds": [small, big, last]}),
                json!({"node": null, "holds": [small]}),
                json!({"node": null, "holds": []}),
            ]
        );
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
