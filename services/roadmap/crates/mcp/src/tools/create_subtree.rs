use actions::create_subtree::SubtreeAnswer;
use actions::edits::Sending;
use product_roadmap::ids::TreeId;
use product_roadmap::plans::create_subtree::NewSubtree;
use serde_json::{Value, json};
use service_mcp::arguments::Arguments;

use crate::arguments::{Refusal, RoadmapArguments};
use crate::catalogue::Tool;

// `create_subtree`: a step's own subtree, born with the legend sent or the default one; a retry answers the one held.
pub struct CreateSubtree {
    holder: TreeId,
    subtree: NewSubtree,
    sending: Sending,
}

impl CreateSubtree {
    pub const KINDS_KEPT: &str = "This step already owns this subtree, which keeps the legend it was created with: the \
                                  kinds sent were not planted. Change its legend with add_kind, update_kind and \
                                  remove_kind.";

    pub fn new(arguments: &Arguments<'_>) -> Result<CreateSubtree, Refusal> {
        let holder = arguments.tree_id()?;
        let step = match arguments.value("nodeId") {
            Some(_) => arguments.required_step("nodeId")?,
            None => {
                return Err(Refusal::MissingHandle {
                    name: "nodeId",
                    hint: Refusal::NODE_HINT,
                });
            }
        };
        let legend = arguments.born_legend(Tool::CreateSubtree)?;
        let request = arguments.request_id()?;

        let mut subtree = NewSubtree::new(step);
        if let Some(legend) = legend {
            subtree = subtree.with_legend(legend);
        }

        let sending = Sending::new(arguments.sent_but_request()).with_request(request);
        Ok(CreateSubtree {
            holder,
            subtree,
            sending,
        })
    }

    pub fn holder(&self) -> TreeId {
        self.holder
    }

    pub fn subtree(&self) -> &NewSubtree {
        &self.subtree
    }

    pub fn sending(&self) -> &Sending {
        &self.sending
    }

    // `{created, subtree: {id, root, parent, depth}, parentSeq}`, and `kindsError` where a retry kept the first legend.
    pub fn answer(&self, answer: &SubtreeAnswer) -> Value {
        let placed = answer.placed();

        let mut reply = json!({
            "created": answer.created(),
            "subtree": {
                "id": answer.subtree().text(),
                "root": placed.root().text(),
                "parent": {"tree": placed.parent().tree().text(), "step": placed.parent().step().as_str()},
                "depth": placed.depth(),
            },
            "parentSeq": answer.parent_seq().value(),
        });
        if !answer.created() && self.subtree.legend().is_some() {
            reply["kindsError"] = json!(CreateSubtree::KINDS_KEPT);
        }
        reply
    }
}

#[cfg(test)]
mod tests {
    use actions::errors::SubtreeRefused;
    use product_roadmap::account::Account;
    use product_roadmap::ids::{AccountId, Entropy, FracKey, IdSeed, StepId, TreeSeq};
    use product_roadmap::plans::create_subtree;
    use product_roadmap::plans::planned::{Caller, Grant};
    use product_roadmap::records::{Meta, Step, Tree};
    use product_roadmap::roadmap::Roadmap;
    use product_roadmap::time::RecordStamp;
    use serde_json::json;

    use super::*;

    fn refused(sent: Value) -> String {
        match CreateSubtree::new(&Arguments::new(&sent).unwrap()) {
            Ok(_) => "read".to_owned(),
            Err(refusal) => refusal.sentence(Tool::CreateSubtree),
        }
    }

    #[test]
    fn a_retry_answers_the_subtree_the_step_owns_and_says_its_kinds_were_not_planted() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let big_task = Step::new(StepId::new("Big task").unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"));
        let roadmap = Roadmap::new(
            home,
            Some(Meta::new("Big roadmap".to_owned())),
            vec![big_task],
            vec![],
            vec![],
            vec![],
            vec![],
        );
        let account = Account::new(
            AccountId::new("john-doe"),
            vec![Tree::new(home, None)],
            vec![roadmap.unwrap()],
        );
        let writer = Caller::new(AccountId::new("john-doe"), &[Grant::Write]);
        let seed = IdSeed::new(writer.account(), None, Entropy::new([0; 16]));
        let sent = json!({
            "treeId": "t_0000000000000001",
            "nodeId": "Big task",
            "kinds": [{"id": "build", "hue": "terracotta"}],
        });

        let call = CreateSubtree::new(&Arguments::new(&sent).unwrap()).unwrap();
        let planned = create_subtree::plan(&account.unwrap(), &writer, &seed, home, call.subtree());
        let placed = planned.unwrap();
        let owned = TreeId::new("t_0000000000000002").unwrap();
        let answer = call.answer(&SubtreeAnswer::new(placed, owned, false, TreeSeq::new(15)));

        assert_eq!(
            answer,
            json!({
                "created": false,
                "subtree": {
                    "id": "t_0000000000000002",
                    "root": "t_0000000000000001",
                    "parent": {"tree": "t_0000000000000001", "step": "Big task"},
                    "depth": 1,
                },
                "parentSeq": 15,
                "kindsError": CreateSubtree::KINDS_KEPT,
            })
        );
    }

    #[test]
    fn a_planting_is_refused_in_the_words_of_what_refused_it() {
        let step = StepId::new("docs").unwrap();
        let refusals = [
            refused(json!({"treeId": "t_0000000000000001"})),
            refused(json!({"treeId": "t_0000000000000001", "nodeId": "docs", "kinds": []})),
            Refusal::subtree(&SubtreeRefused::StepOpensATree { step: step.clone() })
                .sentence(Tool::CreateSubtree),
            Refusal::subtree(&SubtreeRefused::DepthLimit { limit: 8 })
                .sentence(Tool::CreateSubtree),
            Refusal::subtree(&SubtreeRefused::StepGone { step }).sentence(Tool::CreateSubtree),
        ];

        assert_eq!(
            refusals,
            [
                "roadmap_create_subtree: missing required argument \"nodeId\". Call get_tree with fields \
                 [\"id\",\"label\"] to list the ids this tree has.",
                "roadmap_create_subtree: kinds, when sent, names at least one kind — leave it out for the default \
                 legend",
                "roadmap_create_subtree: step \"docs\" opens a roadmap of yours: clear its opens with update_nodes \
                 before it holds a subtree",
                "roadmap_create_subtree: subtrees go at most 8 levels below their roadmap, and this tree sits 8 \
                 levels below it already",
                "roadmap_create_subtree: no node in this tree is named \"docs\". Call get_tree with fields \
                 [\"id\",\"label\"] to list the ids this tree has.",
            ]
        );
    }
}
