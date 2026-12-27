use product_gym::ladder::LoadLadder;
use product_gym::values::HeldLoad;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::errors::CaseError;
use crate::verdict::Verdict;

pub fn answer_cases(text: &str) -> Result<Verdict, CaseError> {
    let cases: Vec<Case> = serde_json::from_str(text)?;

    let mut verdict = Verdict::default();
    for case in cases {
        if let Some(answered) = case.input.answer()? {
            verdict = verdict.with_answer(&case.name, &case.expect, &answered);
        }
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
struct Asked {
    operation: String,
    #[serde(default)]
    value: Value,
}

impl Asked {
    // None where a device's screens alone word or read a number so.
    fn answer(&self) -> Result<Option<Value>, CaseError> {
        match self.operation.as_str() {
            "ladder" => {
                let from = HeldLoad::new(f64::deserialize(&self.value)?)?;
                let steps = LoadLadder::new(from).steps();
                let labels = steps.map(|step| match step.by_kg() < 0.0 {
                    true => format!("\u{2212}{}", step.by_kg().abs()),
                    false => format!("+{}", step.by_kg()),
                });

                let [long_down, short_down, short_up, long_up] = steps.map(|step| step.to().kg());
                Ok(Some(json!({
                    "labels": labels,
                    "down": short_down,
                    "downBig": long_down,
                    "up": short_up,
                    "upBig": long_up,
                })))
            }
            "display" | "estimate" | "grid" | "input" | "reps" | "round" | "weight" => Ok(None),
            operation => Err(CaseError::Unnamed {
                read: format!("units.{operation}"),
            }),
        }
    }
}
