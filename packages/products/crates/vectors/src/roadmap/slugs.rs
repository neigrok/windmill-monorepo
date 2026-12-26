use product_roadmap::ids::{FracKey, StepId, TreeId};
use product_roadmap::records::Step;
use product_roadmap::roadmap::Roadmap;
use product_roadmap::time::RecordStamp;
use serde::Deserialize;
use serde_json::json;

use crate::errors::CaseError;
use crate::verdict::Verdict;

// The slugs of steps alone: a kind's falls back to another word, and no rule here derives one.
pub fn answer_cases(text: &str) -> Result<Verdict, CaseError> {
    let cases: Vec<Case> = serde_json::from_str(text)?;

    let mut verdict = Verdict::default();
    for case in cases.iter().filter(|case| case.input.fallback == StepId::FALLBACK) {
        let derived = case.input.derived_step_id()?;
        verdict = verdict.with_answer(&case.name, &json!(case.expect.id), &json!(derived.as_str()));
    }
    Ok(verdict)
}

#[derive(Deserialize)]
struct Case {
    name: String,
    input: SlugAsk,
    expect: Expected,
}

#[derive(Deserialize)]
struct Expected {
    id: String,
}

#[derive(Deserialize)]
struct SlugAsk {
    label: String,
    fallback: String,
    taken: Vec<String>,
}

impl SlugAsk {
    fn derived_step_id(&self) -> Result<StepId, CaseError> {
        let mut taken = Vec::new();
        for id in &self.taken {
            let step = Step::new(StepId::new(id)?, RecordStamp::Unstamped);
            taken.push(step.with_ord(FracKey::new(FracKey::FIRST)));
        }

        let tree = TreeId::new("t_0000000000000001")?;
        let roadmap = Roadmap::new(tree, None, taken, vec![], vec![], vec![], vec![])?;
        Ok(roadmap.derived_step_id(&self.label))
    }
}
