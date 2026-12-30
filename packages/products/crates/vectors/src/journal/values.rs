use product_journal::day::Day;
use product_journal::errors::{Breach, Violation};
use product_journal::first_run::{FirstRun, WrittenFirstRun};
use product_journal::page::{Answer, Page, WrittenPage};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::errors::CaseError;
use crate::verdict::Verdict;

// The values of a page and of the first run. A row of a device's own store is judged by the engine, and by no product.
pub fn answer_cases(text: &str) -> Result<Verdict, CaseError> {
    let cases: Vec<Case> = serde_json::from_str(text)?;

    let mut verdict = Verdict::default();
    for case in cases {
        let answered = match case.input {
            Asked::Value { spec, value } => spec.answer(value)?,
            Asked::Record { entity, id, fields } => entity.answer(&id, fields)?,
            Asked::DeviceRow {
                op: DeviceRow::DeviceRow,
            } => continue,
        };
        verdict = verdict.with_answer(&case.name, &case.expect, &answered);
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
#[serde(untagged)]
enum Asked {
    Value {
        spec: Spec,
        value: Value,
    },
    Record {
        entity: Entity,
        id: String,
        fields: Value,
    },
    DeviceRow {
        op: DeviceRow,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum DeviceRow {
    DeviceRow,
}

#[derive(Deserialize)]
struct Spec {
    path: String,
}

impl Spec {
    // One value alone is a record that holds nothing else, so the record's own check answers for it.
    fn answer(&self, value: Value) -> Result<Value, CaseError> {
        let (entity, field) = match self.path.split_once('.') {
            Some(("page", field)) => (Entity::Page, field),
            Some(("journalState", field)) => (Entity::JournalState, field),
            Some(_) | None => {
                return Err(CaseError::Unknown {
                    what: "value of the journal",
                    name: self.path.clone(),
                });
            }
        };

        let fields = Map::from_iter([(field.to_owned(), value)]);
        let answered = entity.answer("2026-10-01", Value::Object(fields))?;
        match answered.pointer(&format!("/fields/{field}")) {
            Some(kept) => Ok(json!({"value": kept})),
            None => Ok(answered),
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Entity {
    Page,
    JournalState,
}

impl Entity {
    fn answer(self, id: &str, fields: Value) -> Result<Value, CaseError> {
        let checked = match self {
            Entity::Page => {
                let written: PageFields = serde_json::from_value(fields)?;
                let Ok(day) = Day::new(id) else {
                    return Ok(json!({"error": true}));
                };
                Page::new(day, WrittenPage::from(written)).map(|page| {
                    json!({
                        "body": page.document().body(),
                        "mood": page.mood().map(Answer::number),
                        "energy": page.energy().map(Answer::number),
                        "source": page.document().source().name(),
                    })
                })
            }
            Entity::JournalState => {
                let written: FirstRunFields = serde_json::from_value(fields)?;
                FirstRun::new(&WrittenFirstRun::from(written)).map(|first_run| {
                    json!({
                        "placeholder": first_run.placeholder().name(),
                        "privacyLine": first_run.privacy_line().name(),
                        "firstPage": first_run.first_page().name(),
                        "scales": first_run.scales().name(),
                    })
                })
            }
        };

        Ok(match checked {
            Ok(fields) => json!({"fields": fields}),
            Err(violation) => json!({"violation": violation_as_written(violation)}),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageFields {
    body: Option<String>,
    mood: Option<i64>,
    energy: Option<i64>,
    source: Option<String>,
}

impl From<PageFields> for WrittenPage {
    fn from(fields: PageFields) -> Self {
        WrittenPage {
            body: fields.body,
            mood: fields.mood,
            energy: fields.energy,
            source: fields.source,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FirstRunFields {
    placeholder: Option<String>,
    privacy_line: Option<String>,
    first_page: Option<String>,
    scales: Option<String>,
}

impl From<FirstRunFields> for WrittenFirstRun {
    fn from(fields: FirstRunFields) -> Self {
        WrittenFirstRun {
            placeholder: fields.placeholder,
            privacy_line: fields.privacy_line,
            first_page: fields.first_page,
            scales: fields.scales,
        }
    }
}

fn violation_as_written(violation: Violation) -> Value {
    let field = violation.field();
    let mut written = match violation.breach() {
        Breach::Nul => json!({"reason": "nul"}),
        Breach::TooLong { max, measured } => {
            json!({"reason": "tooLong", "max": max, "unit": "bytes", "measured": measured})
        }
        Breach::Below { min } => json!({"reason": "below", "min": min}),
        Breach::Above { max } => json!({"reason": "above", "max": max}),
        Breach::NotOneOf => json!({"reason": "notOneOf"}),
    };
    written["rule"] = json!(format!("{}.{}", field.record(), field.name()));
    written["path"] = json!(field.name());

    written
}
