use std::collections::BTreeMap;

use product_roadmap::ids::TreeId;
use sync_core::json::Json;

// The texts a schema of the catalog holds to a form, each by the pattern that states it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextForm {
    Any,
    RoadmapId,
    // A name the model gives a step it is only proposing.
    NewStep,
}

impl TextForm {
    const ROADMAP_ID: &'static str = "^t_[0-9a-f]{16}$";
    const NEW_STEP: &'static str = "^new:[a-z0-9][a-z0-9-]{0,31}$";

    fn new(pattern: &str) -> Option<TextForm> {
        match pattern {
            TextForm::ROADMAP_ID => Some(TextForm::RoadmapId),
            TextForm::NEW_STEP => Some(TextForm::NewStep),
            _ => None,
        }
    }

    pub fn holds(self, text: &str) -> bool {
        match self {
            TextForm::Any => true,
            TextForm::RoadmapId => TreeId::new(text).is_ok(),
            TextForm::NewStep => {
                let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
                let name = text.strip_prefix("new:").unwrap_or_default().as_bytes();
                let starts_plain = name.first().is_some_and(|&first| is_plain(first));
                starts_plain
                    && name.len() <= 32
                    && name.iter().all(|&byte| is_plain(byte) || byte == b'-')
            }
        }
    }
}

// What an ability takes, read from its schema in the catalog. A schema that says anything this does not know is none, so no rule of one is passed over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputSchema {
    Text {
        form: TextForm,
        // None where every text of the form is taken.
        choices: Option<Vec<String>>,
    },
    List {
        of: Box<InputSchema>,
        least: usize,
    },
    Fields {
        fields: BTreeMap<String, InputSchema>,
        required: Vec<String>,
    },
}

impl InputSchema {
    pub fn new(schema: &Json) -> Option<InputSchema> {
        let words = schema.as_object()?.members();
        let says_only = |known: &[&str]| words.iter().all(|(word, _)| known.contains(&&**word));
        let texts = |word: &str| -> Option<Vec<String>> {
            let texts = schema.get(word)?.as_array()?.iter();
            texts.map(|text| text.as_str().map(str::to_owned)).collect()
        };

        match schema.get("type")?.as_str()? {
            "string" if says_only(&["type", "description", "pattern", "enum"]) => {
                Some(InputSchema::Text {
                    form: match schema.get("pattern") {
                        Some(pattern) => TextForm::new(pattern.as_str()?)?,
                        None => TextForm::Any,
                    },
                    choices: match schema.get("enum") {
                        Some(_) => Some(texts("enum")?),
                        None => None,
                    },
                })
            }
            "array" if says_only(&["type", "description", "items", "minItems"]) => {
                let least = match schema.get("minItems") {
                    Some(least) => least.as_number()?.safe_count()?,
                    None => 0,
                };
                Some(InputSchema::List {
                    of: Box::new(InputSchema::new(schema.get("items")?)?),
                    least: usize::try_from(least).ok()?,
                })
            }
            "object"
                if says_only(&[
                    "type",
                    "description",
                    "properties",
                    "required",
                    "additionalProperties",
                ]) =>
            {
                let is_closed = schema.get("additionalProperties")?.as_bool() == Some(false);
                let fields = schema.get("properties")?.as_object()?.members().iter();
                let fields =
                    fields.map(|(name, field)| Some((name.to_string(), InputSchema::new(field)?)));
                let fields = fields.collect::<Option<BTreeMap<String, InputSchema>>>()?;
                let required = texts("required")?;
                is_closed.then_some(InputSchema::Fields { fields, required })
            }
            _ => None,
        }
    }

    pub fn holds(&self, input: &Json) -> bool {
        match self {
            InputSchema::Text { form, choices } => input.as_str().is_some_and(|text| {
                let is_a_choice = |choices: &Vec<String>| choices.iter().any(|one| one == text);
                form.holds(text) && choices.as_ref().is_none_or(is_a_choice)
            }),
            InputSchema::List { of, least } => input.as_array().is_some_and(|items| {
                items.len() >= *least && items.iter().all(|item| of.holds(item))
            }),
            InputSchema::Fields { fields, required } => input.as_object().is_some_and(|said| {
                let mut members = said.members().iter();
                let has_required = required.iter().all(|name| input.get(name).is_some());
                has_required
                    && members.all(|(name, value)| {
                        fields.get(&**name).is_some_and(|field| field.holds(value))
                    })
            }),
        }
    }

    // The first of a list that is not one of those it takes, in an input that is right in all else.
    pub fn misfit(&self, input: &Json, list: &str) -> Option<usize> {
        let InputSchema::Fields { fields, required } = self else {
            return None;
        };
        let Some(InputSchema::List { of, least }) = fields.get(list) else {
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

    fn parsed(text: &str) -> Json {
        Json::parse(text.as_bytes()).unwrap()
    }

    #[test]
    fn an_input_is_held_to_every_rule_its_schema_states() {
        let schema = InputSchema::new(&parsed(
            r#"{"type":"object","additionalProperties":false,"required":["treeId"],"properties":{
                "treeId":{"type":"string","pattern":"^t_[0-9a-f]{16}$"},
                "ref":{"type":"string","pattern":"^new:[a-z0-9][a-z0-9-]{0,31}$"},
                "state":{"type":"string","enum":["done","locked"]},
                "steps":{"type":"array","minItems":1,"items":{"type":"string","description":"a step"}}}}"#,
        ));
        let schema = schema.unwrap();
        let holds = |rest: &str| {
            schema.holds(&parsed(&format!(
                r#"{{"treeId":"t_0000000000000001"{rest}}}"#
            )))
        };

        let taken = [
            "",
            r#","ref":"new:a""#,
            r#","ref":"new:0-a-""#,
            r#","state":"done""#,
            r#","steps":["first"]"#,
        ];
        assert_eq!(taken.map(holds), [true; 5]);

        let refused = [
            r#","ref":"new:""#,
            r#","ref":"new:-a""#,
            r#","ref":"new:A""#,
            r#","ref":"a""#,
            r#","ref":"new:a23456789012345678901234567890123""#,
            r#","state":"open""#,
            r#","state":null"#,
            r#","steps":[]"#,
            r#","steps":[7]"#,
            r#","steps":"first""#,
            r#","title":"Big task""#,
        ];
        assert_eq!(refused.map(holds), [false; 11]);
        assert!(!schema.holds(&parsed("{}")));
        assert!(!schema.holds(&parsed(r#"{"treeId":"t_1"}"#)));
        assert!(!schema.holds(&parsed(r#"["treeId"]"#)));
    }

    #[test]
    fn the_first_wrong_one_of_a_list_is_told_where_nothing_else_is_wrong() {
        let schema = InputSchema::new(&parsed(
            r#"{"type":"object","additionalProperties":false,"required":["treeId","steps"],"properties":{
                "treeId":{"type":"string"},
                "steps":{"type":"array","minItems":1,"items":{"type":"string"}}}}"#,
        ));
        let schema = schema.unwrap();
        let misfit = |input: &str| schema.misfit(&parsed(input), "steps");

        assert_eq!(
            misfit(r#"{"treeId":"one","steps":["first",7,"next",8]}"#),
            Some(1)
        );
        let elsewhere = [
            r#"{"treeId":"one","steps":["first"]}"#,
            r#"{"treeId":"one","steps":[]}"#,
            r#"{"treeId":"one","steps":"first"}"#,
            r#"{"steps":[7]}"#,
            r#"{"treeId":7,"steps":[7]}"#,
            r#"{"treeId":"one","steps":[7],"title":"Big task"}"#,
        ];
        assert_eq!(elsewhere.map(misfit), [None; 6]);
    }

    #[test]
    fn a_schema_with_a_rule_nobody_wrote_here_is_none() {
        let unknown = [
            r#"{"type":"string","maxLength":7}"#,
            r#"{"type":"string","pattern":"^[a-z]+$"}"#,
            r#"{"type":"array","items":{"type":"number"}}"#,
            r#"{"type":"object","properties":{},"required":[]}"#,
            r#"{"type":"object","properties":{},"required":[],"additionalProperties":true}"#,
            r#"{"enum":["done"]}"#,
        ];

        assert_eq!(
            unknown.map(|schema| InputSchema::new(&parsed(schema))),
            [const { None }; 6]
        );
    }
}
