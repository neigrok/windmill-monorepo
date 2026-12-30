use product_gym::ids::NoteId;
use product_gym::note::{Note, NoteText};
use product_gym::values::Name;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::errors::CaseError;
use crate::verdict::Verdict;

pub fn answer_cases(text: &str) -> Result<Verdict, CaseError> {
    let cases: Vec<Case> = serde_json::from_str(text)?;

    let mut verdict = Verdict::default();
    for case in cases {
        let answered = case.input.answer()?;
        verdict = verdict.with_answer(&case.name, &case.expect, &answered);
    }
    Ok(verdict)
}

#[derive(Deserialize)]
struct Case {
    name: String,
    input: Written,
    expect: Value,
}

// A note as a person typed it, or as it is kept.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    Typed { typed: String },
    Kept { title: String, body: String },
}

impl Written {
    fn answer(&self) -> Result<Value, CaseError> {
        match self {
            Written::Typed { typed } => {
                let text = NoteText::new(typed);
                Ok(json!({
                    "title": text.title(),
                    "body": text.body(),
                    "text": Written::text(text.title(), text.body())?,
                }))
            }
            Written::Kept { title, body } => Ok(json!({ "text": Written::text(title, body)? })),
        }
    }

    fn text(title: &str, body: &str) -> Result<String, CaseError> {
        let id = NoteId::new("big-note")?;

        Ok(Note::new(id, Name::new(title), body.to_owned(), String::new()).text())
    }
}
