use std::fs;
use std::path::Path;

use product_roadmap::ids::{FracKey, StepId, TreeId};
use product_roadmap::records::Step;
use product_roadmap::roadmap::Roadmap;
use product_roadmap::time::RecordStamp;
use serde_json::Value;

#[test]
fn a_derived_step_id_answers_every_slug_case_that_falls_back_to_step() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../api-contract/sync/corpus/derive/slug.json");
    let text = fs::read_to_string(corpus).unwrap();
    let cases: Value = serde_json::from_str(&text).unwrap();
    let step_cases: Vec<&Value> = cases
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| case["input"]["fallback"] == StepId::FALLBACK)
        .collect();

    let mut answered = Vec::new();
    let mut expected = Vec::new();
    for case in step_cases {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let taken = case["input"]["taken"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| StepId::new(id.as_str().unwrap()).unwrap())
            .map(|id| Step::new(id, RecordStamp::Unstamped).with_ord(FracKey::new(FracKey::FIRST)))
            .collect();
        let roadmap = Roadmap::new(tree, None, taken, vec![], vec![], vec![], vec![]).unwrap();

        let name = case["name"].as_str().unwrap();
        let derived = roadmap.derived_step_id(case["input"]["label"].as_str().unwrap());
        answered.push((name, derived.as_str().to_owned()));
        expected.push((name, case["expect"]["id"].as_str().unwrap().to_owned()));
    }

    assert_eq!(answered.len(), 20);
    assert_eq!(answered, expected);
}
