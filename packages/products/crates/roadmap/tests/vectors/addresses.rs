use std::fs;
use std::path::Path;

use product_roadmap::addresses::AppOrigin;
use product_roadmap::ids::{StepId, TreeId};
use serde_json::Value;

#[test]
fn a_roadmap_and_its_steps_are_addressed_as_every_case_of_the_shared_file_says() {
    let corpus =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../api-contract/roadmap-addresses.json");
    let text = fs::read_to_string(corpus).unwrap();
    let file: Value = serde_json::from_str(&text).unwrap();
    let local_origin = file["localOrigin"].as_str().unwrap();
    let cases = file["cases"].as_array().unwrap();
    let origin = AppOrigin::new(local_origin);

    let answered: Vec<(&str, String)> = cases
        .iter()
        .map(|case| {
            let tree = TreeId::new(case["treeId"].as_str().unwrap()).unwrap();
            let yours = case["yours"].as_bool().unwrap();
            let address = match case["nodeId"].as_str() {
                None => origin.tree_url(tree, yours),
                Some(step) => origin.step_url(tree, yours, &StepId::new(step).unwrap()),
            };
            (case["why"].as_str().unwrap(), address)
        })
        .collect();
    let expected: Vec<(&str, String)> = cases
        .iter()
        .map(|case| {
            let address = format!("{local_origin}{}", case["address"].as_str().unwrap());
            (case["why"].as_str().unwrap(), address)
        })
        .collect();

    assert_eq!(answered, expected);
}
