use std::collections::BTreeMap;

use sync_core::declarations::pattern::Pattern;
use sync_core::json::Json;
use sync_core::number::Number;

// The shapes a value of a call may have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueShape {
    // Of the form its pattern states and one of its choices, where it has them.
    Text {
        pattern: Option<Pattern>,
        choices: Option<Vec<String>>,
    },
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

// What an ability takes, read from its schema in a room's catalog. A schema that says anything this does not know is none, so no rule of one is passed over.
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
            "string" if says_only(&["pattern", "enum"]) => ValueShape::Text {
                pattern: match schema.get("pattern") {
                    Some(pattern) => Some(Pattern::new(pattern.as_str()?).ok()?),
                    None => None,
                },
                choices: match schema.get("enum") {
                    Some(_) => Some(texts("enum")?),
                    None => None,
                },
            },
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
            ValueShape::Text { pattern, choices } => input.as_str().is_some_and(|text| {
                let is_a_choice = |choices: &Vec<String>| choices.iter().any(|one| one == text);
                pattern.as_ref().is_none_or(|pattern| pattern.matches(text))
                    && choices.as_ref().is_none_or(is_a_choice)
            }),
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

    // The first of a list that is not one of those it takes, in an input that is right in all else.
    pub fn misfit(&self, input: &Json, list: &str) -> Option<usize> {
        let ValueShape::Fields { fields, required } = &self.shape else {
            return None;
        };
        let ValueShape::List { of, least } = &fields.get(list)?.shape else {
            return None;
        };
        let items = input.get(list).and_then(Json::as_array)?;

        let has_required = required.iter().all(|name| input.get(name).is_some());
        let mut others = input.as_object()?.members().iter().filter(|(name, _)| &**name != list);
        let is_right =
            others.all(|(name, value)| fields.get(&**name).is_some_and(|field| field.holds(value)));
        if !has_required || !is_right || items.len() < *least {
            return None;
        }
        items.iter().position(|item| !of.holds(item))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(text: &str) -> Option<InputSchema> {
        InputSchema::new(&Json::parse(text.as_bytes()).unwrap())
    }

    #[test]
    fn an_input_is_held_to_every_rule_its_schema_states() {
        let schema = schema(
            r#"{"type":"object","additionalProperties":false,"required":["id"],"properties":{
                "id":{"type":"string","description":"a task"},
                "ref":{"type":"string","pattern":"^new:[a-z0-9]{1,4}$"},
                "size":{"type":"string","enum":["big","small"]},
                "limit":{"type":["integer","null"]},
                "weight":{"type":"number"},
                "done":{"type":"boolean"},
                "steps":{"type":"array","minItems":1,"items":{"type":"string"}}}}"#,
        );
        let schema = schema.unwrap();
        let holds = |rest: &str| {
            let input = format!(r#"{{"id":"task-1"{rest}}}"#);
            schema.holds(&Json::parse(input.as_bytes()).unwrap())
        };

        let taken = [
            "",
            r#","ref":"new:a""#,
            r#","size":"big""#,
            r#","limit":20"#,
            r#","limit":null"#,
            r#","weight":2.5"#,
            r#","done":true"#,
            r#","steps":["first"]"#,
        ];
        assert_eq!(taken.map(holds), [true; 8]);

        let refused = [
            r#","ref":"a""#,
            r#","ref":"new:abcde""#,
            r#","size":"middle""#,
            r#","size":null"#,
            r#","limit":2.5"#,
            r#","limit":"20""#,
            r#","weight":"2.5""#,
            r#","done":1"#,
            r#","steps":[]"#,
            r#","steps":[7]"#,
            r#","steps":"first""#,
            r#","title":"Big task""#,
        ];
        assert_eq!(refused.map(holds), [false; 12]);
        assert!(!schema.holds(&Json::parse(b"{}").unwrap()));
        assert!(!schema.holds(&Json::parse(br#"["id"]"#).unwrap()));
    }

    #[test]
    fn the_first_wrong_one_of_a_list_is_told_where_nothing_else_is_wrong() {
        let schema = schema(
            r#"{"type":"object","additionalProperties":false,"required":["id","steps"],"properties":{
                "id":{"type":"string"},
                "steps":{"type":"array","minItems":2,"items":{"type":"string"}}}}"#,
        );
        let schema = schema.unwrap();
        let misfit = |input: &str| schema.misfit(&Json::parse(input.as_bytes()).unwrap(), "steps");

        assert_eq!(
            misfit(r#"{"id":"one","steps":["first",7,"next",8]}"#),
            Some(1)
        );
        let elsewhere = [
            r#"{"id":"one","steps":["first","next"]}"#,
            r#"{"id":"one","steps":[7]}"#,
            r#"{"id":"one","steps":"first"}"#,
            r#"{"steps":["first",7]}"#,
            r#"{"id":7,"steps":["first",7]}"#,
            r#"{"id":"one","steps":["first",7],"title":"Big task"}"#,
        ];
        assert_eq!(elsewhere.map(misfit), [None; 6]);
    }

    #[test]
    fn a_schema_with_a_rule_nobody_here_knows_is_none() {
        let unknown = [
            r#"{"type":"string","maxLength":7}"#,
            r#"{"type":"string","pattern":"no anchors"}"#,
            r#"{"type":"integer","minimum":1}"#,
            r#"{"type":["string","number"]}"#,
            r#"{"type":"array","items":{"type":"string"},"maxItems":7}"#,
            r#"{"type":"array"}"#,
            r#"{"type":"object","properties":{}}"#,
            r#"{"type":"object","properties":{},"additionalProperties":true}"#,
            r#"{"type":"object","properties":{},"additionalProperties":false,"minProperties":1}"#,
        ];

        assert_eq!(unknown.map(schema), [const { None }; 9]);
    }
}
