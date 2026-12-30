use product_roadmap::addresses::{AppOrigin, RoadmapAddress};
use product_roadmap::ids::{StepId, TreeId};
use serde::Deserialize;
use serde_json::json;

use crate::errors::CaseError;
use crate::verdict::Verdict;

pub fn answer_cases(text: &str) -> Result<Verdict, CaseError> {
    let file: AddressFile = serde_json::from_str(text)?;
    let origin = AppOrigin::new(&file.local_origin);

    let mut verdict = Verdict::default();
    for case in &file.cases {
        let expected = format!("{}{}", file.local_origin, case.address);
        let read = RoadmapAddress::new(&expected, &origin);
        let read = read.map(|read| {
            (
                read.tree().text(),
                read.step().map(|step| step.as_str().to_owned()),
            )
        });

        let expected = json!([expected, [case.tree_id, case.node_id]]);
        verdict = verdict.with_answer(&case.why, &expected, &json!([case.shown(&origin)?, read]));
    }
    Ok(verdict)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddressFile {
    local_origin: String,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    why: String,
    tree_id: String,
    node_id: Option<String>,
    yours: bool,
    address: String,
}

impl Case {
    fn shown(&self, origin: &AppOrigin) -> Result<String, CaseError> {
        let tree = TreeId::new(&self.tree_id)?;
        match &self.node_id {
            None => Ok(origin.tree_url(tree, self.yours)),
            Some(step) => Ok(origin.step_url(tree, self.yours, &StepId::new(step)?)),
        }
    }
}
