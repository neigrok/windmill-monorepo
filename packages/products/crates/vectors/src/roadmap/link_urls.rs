use product_roadmap::values::Links;
use serde::Deserialize;
use serde_json::json;

use crate::errors::CaseError;
use crate::verdict::Verdict;

pub fn answer_cases(text: &str) -> Result<Verdict, CaseError> {
    let file: LinkUrlFile = serde_json::from_str(text)?;

    let mut verdict = Verdict::default();
    for case in &file.cases {
        let shown = Links::shown_url(&case.url).is_some();
        verdict = verdict.with_answer(&case.url, &json!(case.shown), &json!(shown));
    }
    Ok(verdict)
}

#[derive(Deserialize)]
struct LinkUrlFile {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    url: String,
    shown: bool,
}
