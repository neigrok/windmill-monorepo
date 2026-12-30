use product_journal::document::{Document, Source};
use product_journal::quote::Quote;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::errors::CaseError;
use crate::verdict::Verdict;

// Where a page says the words that an echo quotes from it.
pub fn answer_cases(text: &str) -> Result<Verdict, CaseError> {
    let cases: Vec<Case> = serde_json::from_str(text)?;

    let mut verdict = Verdict::default();
    for case in cases {
        verdict = verdict.with_answer(&case.name, &case.expect, &case.input.answer());
    }
    Ok(verdict)
}

#[derive(Deserialize)]
struct Case {
    name: String,
    input: Asked,
    expect: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Asked {
    body: String,
    text: String,
    occurrence_hint: Option<i64>,
}

impl Asked {
    // The corpus counts a page in UTF-16 units.
    fn answer(self) -> Value {
        let page = Document::new(self.body, Source::Typed);
        let place = Quote::new(self.text, self.occurrence_hint).find_in(&page);

        let units = |bytes: usize| page.body()[..bytes].encode_utf16().count();
        json!({"range": place.map(|place| [units(place.start), units(place.end)])})
    }
}
