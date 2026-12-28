use std::collections::BTreeMap;

use sync_core::json::Json;
use sync_core::number::Number;

// The shapes a value of a call may have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueShape {
    // None where any text is taken.
    Text(Option<Vec<String>>),
    Whole,
    Number,
    Flag,
    List {
        of: Box<InputSchema>,
        least: usize,
    },
    Fields {
        fields: BTreeMap<String, InputSchema>,
        required: Vec<String>,
    },
}

// What an ability takes, read from its schema in the catalog. A schema that says anything this does not know is none, so no rule of one is passed over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputSchema {
    shape: ValueShape,
    takes_null: bool,
}

impl InputSchema {
    pub fn new(schema: &Json) -> Option<InputSchema> {
        let words = schema.as_object()?.members();
        let says_only = |known: &[&str]| {
            let known =
                |word: &str| ["type", "description"].contains(&word) || known.contains(&word);
            words.iter().all(|(word, _)| known(word))
        };
        let texts = |word: &str| -> Option<Vec<String>> {
            let texts = schema.get(word)?.as_array()?.iter();
            texts.map(|text| text.as_str().map(str::to_owned)).collect()
        };

        let said = schema.get("type")?;
        let (kind, takes_null) = match said.as_array() {
            Some([kind, or_null]) if or_null.as_str() == Some("null") => (kind.as_str()?, true),
            Some(_) => return None,
            None => (said.as_str()?, false),
        };

        let shape = match kind {
            "string" if says_only(&["enum"]) => ValueShape::Text(match schema.get("enum") {
                Some(_) => Some(texts("enum")?),
                None => None,
            }),
            "integer" if says_only(&[]) => ValueShape::Whole,
            "number" if says_only(&[]) => ValueShape::Number,
            "boolean" if says_only(&[]) => ValueShape::Flag,
            "array" if says_only(&["items", "minItems"]) => {
                let least = match schema.get("minItems") {
                    Some(least) => least.as_number()?.safe_count()?,
                    None => 0,
                };
                ValueShape::List {
                    of: Box::new(InputSchema::new(schema.get("items")?)?),
                    least: usize::try_from(least).ok()?,
                }
            }
            "object" if says_only(&["properties", "required", "additionalProperties"]) => {
                // One that takes members it does not name could be sent what nobody reads.
                if schema.get("additionalProperties")?.as_bool() != Some(false) {
                    return None;
                }

                let fields = schema.get("properties")?.as_object()?.members().iter();
                let fields =
                    fields.map(|(name, field)| Some((name.to_string(), InputSchema::new(field)?)));
                ValueShape::Fields {
                    fields: fields.collect::<Option<BTreeMap<String, InputSchema>>>()?,
                    required: match schema.get("required") {
                        Some(_) => texts("required")?,
                        None => Vec::new(),
                    },
                }
            }
            _ => return None,
        };

        Some(InputSchema { shape, takes_null })
    }

    pub fn holds(&self, input: &Json) -> bool {
        if *input == Json::Null {
            return self.takes_null;
        }

        match &self.shape {
            ValueShape::Text(None) => input.as_str().is_some(),
            ValueShape::Text(Some(choices)) => {
                input.as_str().is_some_and(|text| choices.iter().any(|choice| choice == text))
            }
            ValueShape::Whole => input.as_number().and_then(Number::safe_integer).is_some(),
            ValueShape::Number => input.as_number().is_some(),
            ValueShape::Flag => input.as_bool().is_some(),
            ValueShape::List { of, least } => input.as_array().is_some_and(|items| {
                items.len() >= *least && items.iter().all(|item| of.holds(item))
            }),
            ValueShape::Fields { fields, required } => input.as_object().is_some_and(|said| {
                let has_required = required.iter().all(|name| said.get(name).is_some());
                let is_known = |name: &str, value: &Json| {
                    fields.get(name).is_some_and(|field| field.holds(value))
                };
                has_required && said.members().iter().all(|(name, value)| is_known(name, value))
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Json {
        Json::parse(text.as_bytes()).unwrap()
    }

    #[test]
    fn an_input_is_held_to_every_rule_its_schema_states() {
        let schema = parsed(
            r#"{"type":"object","additionalProperties":false,"required":["id"],"properties":{
                "id":{"type":"string","description":"a routine"},
                "equipment":{"type":"string","enum":["barbell","dumbbell"]},
                "limit":{"type":["integer","null"]},
                "stepKg":{"type":"number"},
                "review":{"type":"boolean"},
                "entries":{"type":"array","minItems":1,"items":{"type":"string"}}}}"#,
        );
        let schema = InputSchema::new(&schema).unwrap();
        let holds = |rest: &str| schema.holds(&parsed(&format!(r#"{{"id":"routine-1"{rest}}}"#)));

        let taken = [
            "",
            r#","equipment":"barbell""#,
            r#","limit":20"#,
            r#","limit":null"#,
            r#","stepKg":2.5"#,
            r#","review":true"#,
            r#","entries":["squat"]"#,
        ];
        assert_eq!(taken.map(holds), [true; 7]);

        let refused = [
            r#","equipment":"kettle""#,
            r#","equipment":null"#,
            r#","limit":2.5"#,
            r#","limit":"20""#,
            r#","stepKg":"2.5""#,
            r#","review":1"#,
            r#","entries":[]"#,
            r#","entries":[7]"#,
            r#","entries":"squat""#,
            r#","title":"Big task""#,
        ];
        assert_eq!(refused.map(holds), [false; 10]);
        assert!(!schema.holds(&parsed("{}")));
        assert!(!schema.holds(&parsed(r#"["id"]"#)));
    }

    #[test]
    fn a_schema_with_a_rule_nobody_wrote_here_is_none() {
        let unknown = [
            r#"{"type":"string","pattern":"^[a-z]+$"}"#,
            r#"{"type":"integer","minimum":1}"#,
            r#"{"type":["string","number"]}"#,
            r#"{"type":"array","items":{"type":"string"},"maxItems":7}"#,
            r#"{"type":"object","properties":{},"required":[]}"#,
            r#"{"type":"object","properties":{},"required":[],"additionalProperties":true}"#,
            r#"{"enum":["done"]}"#,
        ];

        assert_eq!(
            unknown.map(|schema| InputSchema::new(&parsed(schema))),
            [const { None }; 7]
        );
    }
}
