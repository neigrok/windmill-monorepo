use std::collections::BTreeMap;

use device_kit::service_call::{CallMethod, ServiceAnswer, ServiceCall};
use product_roadmap::account::Counts;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Mark, MarkStatus, Step};
use product_roadmap::time::{EpochMillis, RecordStamp};
use sync_core::json::Json;
use sync_core::stamp::Stamp;

use crate::drawn::DrawnRecord;

// How far the owner of a shared roadmap is. No record that its readers receive says so, and the service tells them on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnersProgress {
    marks: Vec<Mark>,
    subtrees: BTreeMap<TreeId, Counts>,
    is_whole: bool,
}

impl OwnersProgress {
    // What the steps themselves were planted with, for where nobody says more.
    pub fn planted(steps: &[Step]) -> OwnersProgress {
        let done = steps.iter().filter(|step| step.status() == Some(MarkStatus::Complete));
        let marks = done.map(|step| {
            Mark::new(
                step.id().clone(),
                MarkStatus::Complete,
                RecordStamp::Unstamped,
            )
        });

        OwnersProgress {
            marks: marks.collect(),
            subtrees: BTreeMap::new(),
            is_whole: true,
        }
    }

    pub fn request(tree: TreeId) -> ServiceCall {
        let path = format!("/v1/trees/{}/progress", tree.text());

        ServiceCall::new(CallMethod::Get, &path)
    }

    // None of an answer that says nothing of any step. What it says of one in words that this phone does not know is left out.
    pub fn heard(answer: ServiceAnswer<'_>) -> Option<OwnersProgress> {
        let answered = answer.done(200)?;
        let said = answered.get("marks")?.as_array()?;
        let counted = answered.get("subtrees").and_then(Json::as_array).unwrap_or_default();

        let marks: Vec<Mark> = said.iter().filter_map(OwnersProgress::mark).collect();
        let subtrees: BTreeMap<TreeId, Counts> =
            counted.iter().filter_map(OwnersProgress::counts).collect();

        Some(OwnersProgress {
            is_whole: marks.len() == said.len() && subtrees.len() == counted.len(),
            marks,
            subtrees,
        })
    }

    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    // The roadmaps that its steps own.
    pub fn subtrees(&self) -> &BTreeMap<TreeId, Counts> {
        &self.subtrees
    }

    // Whether all that the service said was understood.
    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    fn mark(said: &Json) -> Option<Mark> {
        let step = StepId::new(said.get("node")?.as_str()?).ok()?;
        let named = said.get("status")?.as_str()?;
        let known = [MarkStatus::Unmarked, MarkStatus::Complete];
        let status = known.into_iter().find(|status| status.name() == named)?;
        let stamp = Stamp::parse(said.get("at")?.as_str()?).ok()?;
        let marked_at = said.get("markedAt").and_then(Json::as_number);

        let mark = Mark::new(step, status, DrawnRecord::stamp(stamp))
            .with_out_of_order(said.get("outOfOrder").and_then(Json::as_bool) == Some(true))
            .with_device_at(EpochMillis::new(stamp.ms()));
        Some(match marked_at.and_then(|at| at.safe_count()) {
            Some(at) if at > 0 => mark.with_recorded_at(EpochMillis::new(at)),
            Some(_) | None => mark,
        })
    }

    fn counts(said: &Json) -> Option<(TreeId, Counts)> {
        let tree = TreeId::new(said.get("tree")?.as_str()?).ok()?;
        let number = |name| usize::try_from(said.get(name)?.as_number()?.safe_count()?).ok();
        let done = number("done")?;
        let total = number("total")?;

        (done <= total).then(|| (tree, Counts::new(done, total)))
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::reads::progress::Progress;
    use product_vectors::roadmap::answers;
    use product_vectors::roadmap::records::{Names, RoadmapRecord};
    use serde_json::Value;

    use super::*;

    fn heard(body: &str) -> Option<OwnersProgress> {
        OwnersProgress::heard(ServiceAnswer::new(Some((200, body.as_bytes()))))
    }

    #[test]
    fn an_owner_is_as_far_as_the_service_says_and_what_it_says_in_other_words_is_left_out() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let below = TreeId::new("t_0000000000000002").unwrap();
        let call = OwnersProgress::request(tree);
        assert_eq!(
            (call.method(), call.path(), call.body()),
            (
                CallMethod::Get,
                "/v1/trees/t_0000000000000001/progress",
                None
            )
        );

        let progress = heard(
            r#"{"marks":[
                {"node":"big","status":"complete","at":"3000:1:phone","markedAt":4000},
                {"node":"small","status":"complete","at":"0:0:","markedAt":5000,"outOfOrder":true},
                {"node":"open","status":"none","at":"6000:0:phone","markedAt":0}
            ],"subtrees":[{"node":"last","tree":"t_0000000000000002","done":2,"total":3}]}"#,
        );
        let progress = progress.unwrap();
        let marks = progress.marks().iter();
        let marks = marks.map(|mark| {
            (
                mark.step().as_str(),
                mark.is_complete(),
                mark.out_of_order(),
                mark.at().map(EpochMillis::millis),
            )
        });
        assert_eq!(
            marks.collect::<Vec<_>>(),
            [
                ("big", true, false, Some(3000)),
                ("small", true, true, Some(5000)),
                ("open", false, false, Some(6000)),
            ]
        );
        let subtrees = BTreeMap::from([(below, Counts::new(2, 3))]);
        assert_eq!(
            (progress.subtrees(), progress.is_whole()),
            (&subtrees, true)
        );

        let partly = heard(
            r#"{"marks":[
                {"node":"big","status":"complete","at":"3000:1:phone","markedAt":4000},
                {"node":"small","status":"half","at":"3000:1:phone","markedAt":4000}
            ],"subtrees":[{"node":"last","tree":"t_0000000000000002","done":4,"total":3}]}"#,
        );
        let partly = partly.unwrap();
        assert_eq!((partly.marks().len(), partly.subtrees().len()), (1, 0));
        assert!(!partly.is_whole());

        assert_eq!(heard("a page of the network's"), None);
        let refused = ServiceAnswer::new(Some((404, br#"{"marks":[]}"#)));
        assert_eq!(OwnersProgress::heard(refused), None);
    }

    #[test]
    fn a_roadmap_counts_as_a_read_elsewhere_tells_as_the_shared_cases_say() {
        let cases = include_str!("../../../../api-contract/roadmap/domain/replica.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

        let mut answered = Vec::new();
        for case in cases {
            let input = &case["input"];
            let operation = input["operation"].as_str().unwrap();
            if !["openings", "progress"].contains(&operation) {
                continue;
            }
            answered.push(operation.to_owned());

            let records: Vec<RoadmapRecord> =
                serde_json::from_value(input["trees"].clone()).unwrap();
            let names = Names::new(&records, None).unwrap();
            let id = |name: &Value| names.id(name.as_str().unwrap()).unwrap();
            let count = |told: &Value, name: &str| told[name].as_u64().unwrap() as usize;
            let told = input["told"].as_array().into_iter().flatten().map(|told| {
                let counts = Counts::new(count(told, "done"), count(told, "total"));
                (id(&told["tree"]), counts)
            });
            let account = RoadmapRecord::account(&records, &names).unwrap();
            let account = account.with_told(told.collect());

            let tree = id(&input["tree"]);
            let answer = match operation {
                "openings" => answers::openings(&account, tree, &names),
                _ => answers::progress(Progress::new(&account, tree)),
            };
            assert_eq!(answer, case["expect"], "{}", case["name"]);
        }

        answered.sort();
        assert_eq!(
            answered,
            [
                "openings", "openings", "openings", "openings", "openings", "progress", "progress",
                "progress"
            ]
        );
    }
}
