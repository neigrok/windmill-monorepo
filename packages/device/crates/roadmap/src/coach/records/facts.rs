use std::collections::BTreeSet;

use product_roadmap::ids::StepId;
use product_roadmap::records::Step;
use product_roadmap::values::{StepLabel, SubtaskLabel};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

use crate::acts::mark_step::StepMark;
use crate::coach::ability::RoadmapAbility;
use crate::coach::coach_write::{CoachWrite, StepWrite};
use crate::coach::standing::StandingRoadmaps;

// Facts of one turn, which a message takes only so many bytes of. A turn that made too many still ends, with less told of its first ones.
struct FittedFacts<'n> {
    facts: Vec<Json>,
    spare: &'n [&'static str],
}

impl<'n> FittedFacts<'n> {
    fn new(facts: Vec<Json>, spare: &'n [&'static str]) -> FittedFacts<'n> {
        FittedFacts { facts, spare }
    }

    fn within(mut self, max_bytes: usize) -> Vec<Json> {
        for name in self.spare {
            for place in 0..self.facts.len() {
                let all = Json::Array(self.facts.clone().into());
                if Canonical::new(&all).as_str().len() <= max_bytes {
                    return self.facts;
                }

                if let Some(fact) = self.facts.get_mut(place) {
                    let members = fact.as_object().into_iter().flat_map(|fact| fact.members());
                    let kept = members.filter(|(member, _)| &**member != *name);
                    let kept = kept.fold(ObjectBuilder::new(), |kept, (member, value)| {
                        kept.json(member, value.clone())
                    });
                    *fact = kept.object();
                }
            }
        }

        self.facts
    }
}

// What a turn records of the calls it made: facts, and none of what a call answered.
#[derive(Clone, Default)]
pub struct CallFacts {
    calls: Vec<Json>,
    // The steps the turn has read, each with its roadmap.
    steps: BTreeSet<(String, String)>,
}

impl CallFacts {
    pub const DONE: &'static str = "ok";
    const MAX_STEPS_NAMED: usize = 50;
    // As much of them as a message takes.
    pub const MAX_BYTES: usize = 32_768;
    // What a call can do without, where they are too much: only the steps a model names have no bound.
    const SPARE: [&'static str; 1] = ["nodeIds"];

    // Those a process that is gone left behind.
    pub fn new(calls: Vec<Json>) -> CallFacts {
        CallFacts {
            calls,
            steps: BTreeSet::new(),
        }
    }

    pub fn calls(&self) -> &[Json] {
        &self.calls
    }

    // What the turn did last, whatever came of it.
    pub fn latest(&self) -> Option<RoadmapAbility> {
        let ability = self.calls.last()?.get("ability").and_then(Json::as_str)?;

        RoadmapAbility::named(ability)
    }

    pub fn fitting(calls: Vec<Json>) -> Vec<Json> {
        FittedFacts::new(calls, &CallFacts::SPARE).within(CallFacts::MAX_BYTES)
    }

    pub fn push(&mut self, call: Json) {
        self.calls.push(call);
    }

    // A call that answered nothing to count, by how it ended.
    pub fn call(ability: &str, input: &Json, outcome: &str) -> Json {
        CallFacts::fields(ability, input, outcome).object()
    }

    // A read, with how much it answered and how much of that the turn had not read.
    pub fn push_read(&mut self, ability: &str, input: &Json, answer: &Json) {
        let listed = |name: &str| answer.get(name).and_then(Json::as_array);
        let answered = listed("steps").or(listed("completed")).or(listed("trees"));
        let steps = listed("steps");

        let tree = input.get("treeId").and_then(Json::as_str).unwrap_or_default();
        let fresh = steps.map(|steps| {
            let ids = steps.iter().filter_map(|step| step.get("id").and_then(Json::as_str));
            ids.filter(|id| self.steps.insert((tree.to_owned(), (*id).to_owned()))).count()
        });
        let states = steps.filter(|_| ability == "get_tree").map(|steps| {
            let states = steps.iter().map(|step| step.get("state").and_then(Json::as_str));
            states.collect::<Option<Vec<&str>>>()
        });
        let done = states
            .flatten()
            .map(|states| states.into_iter().filter(|state| *state == "complete").count());

        let call = CallFacts::fields(ability, input, CallFacts::DONE);
        let counts = [
            ("steps", answered.map(<[Json]>::len)),
            ("fresh", fresh),
            ("done", done),
        ];
        let call = counts.into_iter().fold(call, |call, (name, count)| {
            let count = count.and_then(|count| u64::try_from(count).ok());
            match count {
                Some(count) => call.json(name, Json::Number(Number::count(count))),
                None => call,
            }
        });
        self.calls.push(call.object());
    }

    fn fields(ability: &str, input: &Json, outcome: &str) -> ObjectBuilder {
        let call = ObjectBuilder::new()
            .str("ability", ability)
            .str_or_null("treeId", input.get("treeId").and_then(Json::as_str))
            .str("outcome", outcome);
        let call = match input.get("nodeIds").and_then(Json::as_array) {
            Some(ids) => {
                let named: Vec<Json> =
                    ids.iter().take(CallFacts::MAX_STEPS_NAMED).cloned().collect();
                call.json("nodeIds", Json::Array(named.into()))
            }
            None => call,
        };

        match input.get("fields") {
            Some(fields) => call.json("fields", fields.clone()),
            None => call,
        }
    }
}

// What a turn records of one write that stands: the step under its name as the write left it, and what became of it.
#[derive(Clone, PartialEq)]
pub struct ReceiptFacts(Json);

impl ReceiptFacts {
    // A message keeps so many, which are those a fate can name.
    pub const MAX: usize = 6;
    pub const MAX_BYTES: usize = 16_384;
    const SPARE: [&'static str; 2] = ["items", "prerequisites"];

    // Each keeps its place, by which its fate names it.
    pub fn fitting(receipts: Vec<Json>) -> Vec<Json> {
        FittedFacts::new(receipts, &ReceiptFacts::SPARE).within(ReceiptFacts::MAX_BYTES)
    }

    pub fn from_json(facts: Json) -> ReceiptFacts {
        ReceiptFacts(facts)
    }

    // Over the roadmaps as they stood before it. The subtasks it adds are told once they stand too.
    pub fn new(
        ability: &str,
        write: &CoachWrite,
        step: &StepId,
        roadmaps: &StandingRoadmaps,
    ) -> ReceiptFacts {
        let roadmap = roadmaps.account().roadmap(write.tree());
        let label = |step: &StepId| {
            let held = roadmap.and_then(|roadmap| roadmap.step(step));
            held.map_or("", Step::label).to_owned()
        };
        let texts = |texts: Vec<String>| {
            Json::Array(texts.iter().map(|text| Json::String(text.as_str().into())).collect())
        };
        let receipt = |label: &str, change: &str| {
            ObjectBuilder::new()
                .str("ability", ability)
                .str("treeId", &write.tree().text())
                .str("nodeId", step.as_str())
                .str("label", label)
                .str("change", change)
        };

        let receipt = match write.write() {
            StepWrite::Mark(_, StepMark::Complete { .. }) => receipt(&label(step), "completed"),
            StepWrite::Mark(_, StepMark::Reset) => receipt(&label(step), "reset"),
            StepWrite::Change { words, .. } => {
                let said = words.label().map(StepLabel::as_str);
                let receipt = receipt(said.unwrap_or(&label(step)), "changed");
                let fields = words.changes(None).into_iter().map(|(field, _)| field.to_owned());
                let mut fields: Vec<String> = fields.collect();
                fields.sort();
                match fields.is_empty() {
                    true => receipt,
                    false => receipt.json("fields", texts(fields)),
                }
            }
            StepWrite::Create {
                words,
                prerequisites,
            } => {
                let said = words.label().map_or("", StepLabel::as_str);
                let receipt = receipt(said, "created");
                match prerequisites.is_empty() {
                    true => receipt,
                    false => {
                        let after = prerequisites.iter().map(label);
                        receipt.json("prerequisites", texts(after.collect()))
                    }
                }
            }
            StepWrite::Link(link) => receipt(&label(step), "linked")
                .json("prerequisites", texts(vec![label(link.from())])),
        };
        ReceiptFacts(receipt.object())
    }

    pub fn with_items(self, items: &[SubtaskLabel]) -> ReceiptFacts {
        if items.is_empty() {
            return self;
        }

        let items = items.iter().map(|item| Json::String(item.as_str().into()));
        self.with("items", items.collect())
    }

    pub fn with_missing(self, part: &str) -> ReceiptFacts {
        self.with("missing", vec![Json::String(part.into())])
    }

    fn with(self, name: &str, list: Vec<Json>) -> ReceiptFacts {
        let facts = self.0.as_object().into_iter().flat_map(|facts| facts.members());
        let facts = facts.fold(ObjectBuilder::new(), |facts, (name, value)| {
            facts.json(name, value.clone())
        });

        ReceiptFacts(facts.json(name, Json::Array(list.into())).object())
    }

    // The words of the step that the write changed, by their names.
    pub fn fields(&self) -> Json {
        self.0.get("fields").cloned().unwrap_or(Json::Array([].into()))
    }

    pub fn json(&self) -> &Json {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coach::records::show_text::ShowText;

    fn parsed(text: &str) -> Json {
        Json::parse(text.as_bytes()).unwrap()
    }

    #[test]
    fn a_read_is_told_by_what_it_answered_and_what_of_that_was_new() {
        let mut facts = CallFacts::default();
        let input = parsed(r#"{"treeId":"t_1","fields":["links"]}"#);
        let first =
            r#"{"steps":[{"id":"first","state":"complete"},{"id":"next","state":"locked"}]}"#;
        facts.push_read("get_tree", &input, &parsed(first));
        let second = r#"{"steps":[{"id":"next","label":"Big task"},{"id":"last"}]}"#;
        facts.push_read(
            "get_nodes",
            &parsed(r#"{"treeId":"t_1","nodeIds":["next","last"]}"#),
            &parsed(second),
        );
        facts.push_read("list_trees", &parsed("{}"), &parsed(r#"{"trees":[{}]}"#));
        facts.push(CallFacts::call("find_nodes", &input, "unknown-kind"));

        let expected = r#"[
            {"ability":"get_tree","treeId":"t_1","outcome":"ok","fields":["links"],"steps":2,"fresh":2,"done":1},
            {"ability":"get_nodes","treeId":"t_1","outcome":"ok","nodeIds":["next","last"],"steps":2,"fresh":1},
            {"ability":"list_trees","treeId":null,"outcome":"ok","steps":1},
            {"ability":"find_nodes","treeId":"t_1","outcome":"unknown-kind","fields":["links"]}
        ]"#;
        assert!(Json::Array(facts.calls().into()) == parsed(expected));
    }

    #[test]
    fn facts_that_are_too_much_for_a_message_lose_their_lists_from_the_first_on() {
        let ids = vec![format!("\"{}\"", "a".repeat(600)); 50].join(",");
        let long = parsed(&format!(r#"{{"ability":"get_nodes","nodeIds":[{ids}]}}"#));
        let short = parsed(r#"{"ability":"get_nodes"}"#);
        let fitted = CallFacts::fitting(vec![long.clone(), short.clone(), long.clone()]);
        assert!(fitted == [short.clone(), short, long]);

        let items = vec![format!("\"{}\"", "a".repeat(200)); 50].join(",");
        let long = parsed(&format!(r#"{{"nodeId":"first","items":[{items}]}}"#));
        let fitted = ReceiptFacts::fitting(vec![long.clone(), long.clone()]);
        assert!(fitted == [parsed(r#"{"nodeId":"first"}"#), long]);
    }

    #[test]
    fn a_message_takes_as_much_as_its_registry_says() {
        let registry =
            include_str!("../../../../../../api-contract/roadmap/sync/roadmap.registry.json");
        let registry: serde_json::Value = serde_json::from_str(registry).unwrap();
        let types = registry["types"].as_array().unwrap().iter();
        let message = types.clone().find(|declared| declared["type"] == "coachMessage").unwrap();
        let most = |field: &str| message["fields"][field]["max"].as_u64().unwrap() as usize;

        assert_eq!(most("calls"), CallFacts::MAX_BYTES);
        assert_eq!(most("receipts"), ReceiptFacts::MAX_BYTES);
        assert_eq!(most("text"), ShowText::MAX_BYTES);
    }
}
