use std::fmt;

use serde_json::{Map, Value};

use crate::tools::ToolRefusal;

// Why a call's arguments are refused before any tool runs, worded here alone from the values that decided it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgumentRefusal {
    UnknownArguments(UnknownArguments),
    NotAnObject {
        given: &'static str,
    },
    MissingArgument {
        path: String,
    },
    WrongType {
        argument: String,
        wanted: &'static str,
        given: &'static str,
    },
    TooLong {
        path: String,
        chars: usize,
        cap: usize,
    },
    NotOneOf {
        path: String,
        given: String,
        legal: Vec<&'static str>,
    },
    NotAStringOneOf {
        argument: String,
        given: &'static str,
        legal: Vec<&'static str>,
    },
    LimitOutOfRange {
        given: String,
        max: usize,
    },
    NotWhole {
        argument: String,
    },
    PastExact {
        argument: String,
    },
    TooManyItems {
        path: String,
        items: usize,
        max: usize,
    },
    ItemNotAnObject {
        path: String,
        given: &'static str,
    },
    ItemNotAString {
        path: String,
        given: String,
    },
}

impl ArgumentRefusal {
    // One code for them all, a product's own among them: `refused` is left to a sound call its product turned down.
    pub const OUTCOME: &str = "invalid-arguments";

    // The refusal of a call of the tool called `public_name`.
    pub fn named(&self, public_name: &str) -> ToolRefusal {
        ToolRefusal::new(format!("{public_name}: {self}"), self.outcome())
    }

    pub fn outcome(&self) -> &'static str {
        Self::OUTCOME
    }
}

impl fmt::Display for ArgumentRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set = |legal: &[&str]| format!("{{{}}}", legal.join(", "));
        match self {
            ArgumentRefusal::UnknownArguments(unknown) => unknown.fmt(formatter),
            ArgumentRefusal::NotAnObject { given } => write!(
                formatter,
                "arguments must be a JSON object of this tool's named arguments, got {given}"
            ),
            ArgumentRefusal::MissingArgument { path } => {
                write!(formatter, "missing required argument \"{path}\"")
            }
            ArgumentRefusal::WrongType {
                argument,
                wanted,
                given,
            } => write!(
                formatter,
                "argument \"{argument}\" must be {wanted}, got {given}"
            ),
            ArgumentRefusal::TooLong { path, chars, cap } => write!(
                formatter,
                "{path} is {chars} characters, {} over the {cap} cap",
                chars - cap
            ),
            ArgumentRefusal::NotOneOf { path, given, legal } => {
                write!(formatter, "{path} {given} is not one of {}", set(legal))
            }
            ArgumentRefusal::NotAStringOneOf {
                argument,
                given,
                legal,
            } => write!(
                formatter,
                "argument \"{argument}\" must be a string, got {given}, one of {}",
                set(legal)
            ),
            ArgumentRefusal::LimitOutOfRange { given, max } => write!(
                formatter,
                "argument \"limit\" must be a number between 1 and {max}, got {given}"
            ),
            ArgumentRefusal::NotWhole { argument } => {
                write!(formatter, "argument \"{argument}\" must be a whole number")
            }
            ArgumentRefusal::PastExact { argument } => write!(
                formatter,
                "argument \"{argument}\" must be a whole number JSON holds exactly, up to {} either way",
                Arguments::MOST_WHOLE
            ),
            ArgumentRefusal::TooManyItems { path, items, max } => {
                write!(formatter, "{path} has {items} items, max {max}")
            }
            ArgumentRefusal::ItemNotAnObject {
                path,
                given: "string",
            } => write!(
                formatter,
                "{path} must be an object, got string. Each item is a JSON object, not a JSON-encoded string."
            ),
            ArgumentRefusal::ItemNotAnObject { path, given } => {
                write!(formatter, "{path} must be an object, got {given}")
            }
            ArgumentRefusal::ItemNotAString { path, given } => {
                write!(formatter, "{path} must be a non-empty string, got {given}")
            }
        }
    }
}

// Every key a call sent that no object of its schema declares: the first few by their paths, the rest by their number.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnknownArguments {
    paths: Vec<String>,
    unnamed: usize,
    holders: Vec<Holders>,
}

// The objects of one call that take the same keys, so that a refusal of many rows says once what a row takes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Holders {
    names: Vec<String>,
    takes: String,
}

impl UnknownArguments {
    pub const NAMED: usize = 10;
    pub const NAMED_BYTES: usize = 1_024;

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    // The key at `path`, whose holder is the call itself where `holder` is empty. The first is named whatever its length.
    pub fn with(mut self, path: &str, holder: &str, declared: &[&str]) -> UnknownArguments {
        let named_bytes: usize = self.paths.iter().map(String::len).sum();
        let has_room = match self.paths.len() {
            0 => true,
            Self::NAMED.. => false,
            _ => named_bytes + path.len() <= Self::NAMED_BYTES,
        };
        if self.unnamed > 0 || !has_room {
            self.unnamed += 1;
            return self;
        }
        self.paths.push(path.to_owned());

        let name = match holder.is_empty() {
            true => "This tool".to_owned(),
            false => holder.to_owned(),
        };
        let takes = match declared.is_empty() {
            true => "no arguments".to_owned(),
            false => declared.join(", "),
        };
        match self.holders.iter_mut().find(|holders| holders.takes == takes) {
            Some(holders) if holders.names.contains(&name) => {}
            Some(holders) => holders.names.push(name),
            None => self.holders.push(Holders {
                names: vec![name],
                takes,
            }),
        }
        self
    }

    // Those of `sent`, which sits at `path` of the call, beside the ones already met.
    pub fn with_sent(self, schema: &Value, sent: &Value, path: &str) -> UnknownArguments {
        match sent {
            Value::Object(values) => {
                let closed = schema["additionalProperties"] == Value::Bool(false);
                let properties = schema["properties"].as_object();
                let declared: Vec<&str> =
                    properties.into_iter().flat_map(Map::keys).map(String::as_str).collect();

                values.iter().fold(self, |unknown, (key, value)| {
                    let here = match path.is_empty() {
                        true => key.clone(),
                        false => format!("{path}.{key}"),
                    };
                    match schema["properties"].get(key) {
                        Some(schema) => unknown.with_sent(schema, value, &here),
                        None if closed => unknown.with(&here, path, &declared),
                        None => unknown,
                    }
                })
            }
            Value::Array(items) => {
                let Some(schema) = schema.get("items") else {
                    return self;
                };

                items.iter().enumerate().fold(self, |unknown, (index, item)| {
                    unknown.with_sent(schema, item, &format!("{path}[{index}]"))
                })
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => self,
        }
    }
}

impl fmt::Display for UnknownArguments {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let arguments = match self.paths.len() + self.unnamed {
            1 => "argument",
            _ => "arguments",
        };
        write!(
            formatter,
            "unknown {arguments} \"{}\"",
            self.paths.join("\", \"")
        )?;
        if self.unnamed > 0 {
            write!(formatter, " and {} more", self.unnamed)?;
        }
        formatter.write_str(".")?;

        for holders in &self.holders {
            let take = match holders.names.len() {
                1 => "takes",
                _ => "take",
            };
            write!(
                formatter,
                " {} {take}: {}.",
                holders.names.join(", "),
                holders.takes
            )?;
        }
        Ok(())
    }
}

// A value as a refusal names it: what it is, and what it says, never a wall of JSON.
pub struct Sent<'a>(&'a Value);

impl<'a> Sent<'a> {
    pub const SHOWN_BYTES: usize = 64;

    pub fn new(value: &'a Value) -> Sent<'a> {
        Sent(value)
    }

    // The sent value as a string, its cap counted in code points; null is not sent.
    pub fn string(
        &self,
        path: &str,
        cap: Option<usize>,
    ) -> Result<Option<&'a str>, ArgumentRefusal> {
        let text = match self.0 {
            Value::Null => return Ok(None),
            Value::String(text) => text.as_str(),
            Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_) => {
                return Err(ArgumentRefusal::WrongType {
                    argument: path.to_owned(),
                    wanted: "a string",
                    given: self.type_name(),
                });
            }
        };

        let chars = text.chars().count();
        match cap {
            Some(cap) if chars > cap => Err(ArgumentRefusal::TooLong {
                path: path.to_owned(),
                chars,
                cap,
            }),
            Some(_) | None => Ok(Some(text)),
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self.0 {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        }
    }

    // A fraction is spelled as C's shortest `%g` that reads back as the same double.
    pub fn literal(&self) -> String {
        match self.0 {
            Value::Array(_) | Value::Object(_) => format!("an {}", self.type_name()),
            Value::String(text) if text.len() > Self::SHOWN_BYTES => {
                format!("a {}-character string", text.len())
            }
            Value::Number(number) if number.is_f64() => {
                let fraction = number.as_f64().unwrap_or_default();
                let scientific = format!("{fraction:e}");
                let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
                let exponent: i32 = exponent.parse().unwrap_or_default();
                let digits = mantissa.chars().filter(char::is_ascii_digit).count();
                let precision = digits.max(15) as i32;
                if exponent < -4 || exponent >= precision {
                    let sign = if exponent < 0 { '-' } else { '+' };
                    return format!("{mantissa}e{sign}{:02}", exponent.abs());
                }
                format!("{fraction}")
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
                self.0.to_string()
            }
        }
    }
}

// A call's arguments, or one row of them, read by the names its tool declares; a null is an argument not sent.
pub struct Arguments<'a> {
    values: &'a Map<String, Value>,
    path: String,
}

impl<'a> Arguments<'a> {
    // The furthest whole number every JSON reader holds exactly.
    pub const MOST_WHOLE: i64 = 9_007_199_254_740_991;

    pub fn new(sent: &'a Value) -> Result<Arguments<'a>, ArgumentRefusal> {
        let Value::Object(values) = sent else {
            return Err(ArgumentRefusal::NotAnObject {
                given: Sent::new(sent).type_name(),
            });
        };

        Ok(Arguments {
            values,
            path: String::new(),
        })
    }

    // One row of a list, or an object an argument holds, read under its own path.
    pub fn row(item: &'a Value, path: String) -> Result<Arguments<'a>, ArgumentRefusal> {
        let Value::Object(values) = item else {
            return Err(ArgumentRefusal::ItemNotAnObject {
                path,
                given: Sent::new(item).type_name(),
            });
        };

        Ok(Arguments { values, path })
    }

    // Every key a closed object does not declare is refused at once; a value's own shape is the tool's to judge.
    pub fn declared(schema: &Value, sent: &Value) -> Result<(), ArgumentRefusal> {
        let unknown = UnknownArguments::default().with_sent(schema, sent, "");
        match unknown.is_empty() {
            true => Ok(()),
            false => Err(ArgumentRefusal::UnknownArguments(unknown)),
        }
    }

    // What was sent as it was sent, nulls among it, for a reader that tells a null from an argument left out.
    pub fn values(&self) -> &'a Map<String, Value> {
        self.values
    }

    // Where these arguments sit in the call: empty for the call's own, `updates[2]` for a row.
    pub fn location(&self) -> &str {
        &self.path
    }

    // `name` as a refusal names it: under the row's path, where the arguments are a row.
    pub fn path(&self, name: &str) -> String {
        match self.path.is_empty() {
            true => name.to_owned(),
            false => format!("{}.{name}", self.path),
        }
    }

    pub fn value(&self, name: &str) -> Option<&'a Value> {
        self.values.get(name).filter(|value| !value.is_null())
    }

    pub fn optional_bool(&self, name: &str) -> Result<Option<bool>, ArgumentRefusal> {
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };

        match sent {
            Value::Bool(flag) => Ok(Some(*flag)),
            Value::Null
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_)
            | Value::Object(_) => Err(ArgumentRefusal::WrongType {
                argument: self.path(name),
                wanted: "a boolean",
                given: Sent::new(sent).type_name(),
            }),
        }
    }

    pub fn required_bool(&self, name: &str) -> Result<bool, ArgumentRefusal> {
        match self.optional_bool(name)? {
            Some(flag) => Ok(flag),
            None => Err(ArgumentRefusal::MissingArgument {
                path: self.path(name),
            }),
        }
    }

    pub fn optional_string(
        &self,
        name: &str,
        cap: Option<usize>,
    ) -> Result<Option<&'a str>, ArgumentRefusal> {
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };

        Sent::new(sent).string(&self.path(name), cap)
    }

    pub fn optional_one_of<T: Copy>(
        &self,
        name: &str,
        legal: &[(&'static str, T)],
    ) -> Result<Option<T>, ArgumentRefusal> {
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };
        let names: Vec<&'static str> = legal.iter().map(|(legal_name, _)| *legal_name).collect();
        let Value::String(text) = sent else {
            return Err(ArgumentRefusal::NotAStringOneOf {
                argument: self.path(name),
                given: Sent::new(sent).type_name(),
                legal: names,
            });
        };

        match legal.iter().find(|(legal_name, _)| legal_name == text) {
            Some((_, chosen)) => Ok(Some(*chosen)),
            None => Err(ArgumentRefusal::NotOneOf {
                path: self.path(name),
                given: Sent::new(sent).literal(),
                legal: names,
            }),
        }
    }

    // A string the tool requires: sent, a string, not empty and within its cap.
    pub fn required_string(
        &self,
        name: &str,
        cap: Option<usize>,
    ) -> Result<&'a str, ArgumentRefusal> {
        let path = self.path(name);
        let Some(sent) = self.value(name) else {
            return Err(ArgumentRefusal::MissingArgument { path });
        };
        let Some(text) = Sent::new(sent).string(&path, cap)? else {
            return Err(ArgumentRefusal::MissingArgument { path });
        };
        if text.is_empty() {
            return Err(ArgumentRefusal::WrongType {
                argument: path,
                wanted: "a non-empty string",
                given: "\"\"",
            });
        }

        Ok(text)
    }

    // A number, a fraction or not: what it may be is its product's to judge.
    pub fn optional_number(&self, name: &str) -> Result<Option<f64>, ArgumentRefusal> {
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };

        match sent.as_f64() {
            Some(number) => Ok(Some(number)),
            None => Err(ArgumentRefusal::WrongType {
                argument: self.path(name),
                wanted: "a number",
                given: Sent::new(sent).type_name(),
            }),
        }
    }

    pub fn required_number(&self, name: &str) -> Result<f64, ArgumentRefusal> {
        match self.optional_number(name)? {
            Some(number) => Ok(number),
            None => Err(ArgumentRefusal::MissingArgument {
                path: self.path(name),
            }),
        }
    }

    // A whole number, `5.0` as `5`; a fraction is refused, never cut, and the range it must lie in is its product's.
    pub fn optional_integer(&self, name: &str) -> Result<Option<i64>, ArgumentRefusal> {
        let Some(number) = self.optional_number(name)? else {
            return Ok(None);
        };
        if number.abs() > Self::MOST_WHOLE as f64 {
            return Err(ArgumentRefusal::PastExact {
                argument: self.path(name),
            });
        }
        if number.fract() != 0.0 {
            return Err(ArgumentRefusal::NotWhole {
                argument: self.path(name),
            });
        }
        Ok(Some(number as i64))
    }

    pub fn required_integer(&self, name: &str) -> Result<i64, ArgumentRefusal> {
        match self.optional_integer(name)? {
            Some(number) => Ok(number),
            None => Err(ArgumentRefusal::MissingArgument {
                path: self.path(name),
            }),
        }
    }

    // A list of rows, each an object, at most `max` of them, each read under its own path.
    pub fn objects(
        &self,
        name: &str,
        max: usize,
    ) -> Result<Option<Vec<Arguments<'a>>>, ArgumentRefusal> {
        let path = self.path(name);
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };
        let Value::Array(items) = sent else {
            return Err(ArgumentRefusal::WrongType {
                argument: path,
                wanted: "an array of objects",
                given: Sent::new(sent).type_name(),
            });
        };
        if items.len() > max {
            return Err(ArgumentRefusal::TooManyItems {
                path,
                items: items.len(),
                max,
            });
        }

        let mut rows = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            rows.push(Arguments::row(item, format!("{path}[{index}]"))?);
        }
        Ok(Some(rows))
    }

    // A list of ids, at most `max` of them, each a non-empty string of at most `cap` characters.
    pub fn ids(
        &self,
        name: &str,
        max: usize,
        cap: usize,
    ) -> Result<Option<Vec<&'a str>>, ArgumentRefusal> {
        let path = self.path(name);
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };
        let Value::Array(items) = sent else {
            return Err(ArgumentRefusal::WrongType {
                argument: path,
                wanted: "an array of strings",
                given: Sent::new(sent).type_name(),
            });
        };
        if items.len() > max {
            return Err(ArgumentRefusal::TooManyItems {
                path,
                items: items.len(),
                max,
            });
        }

        let mut ids = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let path = format!("{path}[{index}]");
            let id = match item {
                Value::String(id) if !id.is_empty() => id.as_str(),
                Value::Null
                | Value::Bool(_)
                | Value::Number(_)
                | Value::String(_)
                | Value::Array(_)
                | Value::Object(_) => {
                    return Err(ArgumentRefusal::ItemNotAString {
                        path,
                        given: Sent::new(item).literal(),
                    });
                }
            };
            Sent::new(item).string(&path, Some(cap))?;
            ids.push(id);
        }
        Ok(Some(ids))
    }

    // A whole page size, a fraction cut down to its whole part.
    pub fn limit(&self, default: usize, max: usize) -> Result<usize, ArgumentRefusal> {
        let Some(sent) = self.value("limit") else {
            return Ok(default);
        };
        let refused = ArgumentRefusal::LimitOutOfRange {
            given: Sent::new(sent).literal(),
            max,
        };

        let Some(number) = sent.as_f64() else {
            return Err(refused);
        };
        if !(1.0..=max as f64).contains(&number) {
            return Err(refused);
        }
        Ok(number as usize)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn every_refusal_is_worded_once_from_the_values_that_decided_it() {
        let refusals = [
            ArgumentRefusal::UnknownArguments(UnknownArguments::default().with(
                "nodeId",
                "",
                &["treeId", "fields"],
            )),
            ArgumentRefusal::UnknownArguments(UnknownArguments::default().with(
                "fields[0].name",
                "fields[0]",
                &[],
            )),
            ArgumentRefusal::NotAnObject { given: "string" },
            ArgumentRefusal::MissingArgument {
                path: "rows[0].name".to_owned(),
            },
            ArgumentRefusal::WrongType {
                argument: "owns".to_owned(),
                wanted: "a boolean",
                given: "string",
            },
            ArgumentRefusal::TooLong {
                path: "nodeIds[0]".to_owned(),
                chars: 130,
                cap: 128,
            },
            ArgumentRefusal::NotOneOf {
                path: "state".to_owned(),
                given: "\"done\"".to_owned(),
                legal: vec!["locked", "available", "complete"],
            },
            ArgumentRefusal::NotAStringOneOf {
                argument: "color".to_owned(),
                given: "number",
                legal: vec!["gold", "sky"],
            },
            ArgumentRefusal::LimitOutOfRange {
                given: "0".to_owned(),
                max: 1000,
            },
            ArgumentRefusal::NotWhole {
                argument: "rows[0].row".to_owned(),
            },
            ArgumentRefusal::PastExact {
                argument: "row".to_owned(),
            },
            ArgumentRefusal::TooManyItems {
                path: "rows".to_owned(),
                items: 11,
                max: 10,
            },
            ArgumentRefusal::ItemNotAnObject {
                path: "rows[0]".to_owned(),
                given: "string",
            },
            ArgumentRefusal::ItemNotAnObject {
                path: "rows[1]".to_owned(),
                given: "number",
            },
            ArgumentRefusal::ItemNotAString {
                path: "nodeIds[0]".to_owned(),
                given: "7".to_owned(),
            },
        ];

        let sentences = refusals.map(|refusal| refusal.to_string());

        assert_eq!(
            sentences,
            [
                "unknown argument \"nodeId\". This tool takes: treeId, fields.",
                "unknown argument \"fields[0].name\". fields[0] takes: no arguments.",
                "arguments must be a JSON object of this tool's named arguments, got string",
                "missing required argument \"rows[0].name\"",
                "argument \"owns\" must be a boolean, got string",
                "nodeIds[0] is 130 characters, 2 over the 128 cap",
                "state \"done\" is not one of {locked, available, complete}",
                "argument \"color\" must be a string, got number, one of {gold, sky}",
                "argument \"limit\" must be a number between 1 and 1000, got 0",
                "argument \"rows[0].row\" must be a whole number",
                "argument \"row\" must be a whole number JSON holds exactly, up to 9007199254740991 either way",
                "rows has 11 items, max 10",
                "rows[0] must be an object, got string. Each item is a JSON object, not a JSON-encoded string.",
                "rows[1] must be an object, got number",
                "nodeIds[0] must be a non-empty string, got 7",
            ]
        );
    }

    #[test]
    fn every_undeclared_key_of_a_call_is_refused_at_once_and_what_its_holder_takes_is_said_once() {
        let plant = json!({
            "type": "object",
            "properties": {"seed": {"type": "string"}, "row": {"type": "integer"}},
            "additionalProperties": false,
        });
        let bed = json!({
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "plants": {"type": "array", "items": plant},
                "notes": {"type": "object"},
                "fence": {"type": "object", "additionalProperties": false},
            },
            "additionalProperties": false,
        });

        let read_back = json!({
            "id": "b_1",
            "name": "Roses",
            "notes": {"colour": "red"},
            "plants": [
                {"seed": "Rose", "row": 1, "label": "Big rose", "age": 2},
                {"seed": "Rose", "row": 2},
                {"seed": "Tulip", "row": 3, "label": "Small tulip"},
            ],
            "revision": 7,
            "fence": {"height": 1},
        });
        let sent = [
            read_back,
            json!({"name": "Roses", "plants": [{"seed": "Rose", "row": 1}]}),
            json!("Roses"),
        ];

        let refused = sent.map(|sent| {
            let refusal = Arguments::declared(&bed, &sent).err()?;
            Some((refusal.to_string(), refusal.outcome()))
        });

        assert_eq!(
            refused,
            [
                Some((
                    "unknown arguments \"fence.height\", \"id\", \"plants[0].age\", \"plants[0].label\", \
                     \"plants[2].label\", \"revision\". fence takes: no arguments. This tool takes: fence, name, \
                     notes, plants. plants[0], plants[2] take: row, seed."
                        .to_owned(),
                    "invalid-arguments"
                )),
                None,
                None,
            ]
        );
    }

    #[test]
    fn a_refusal_names_the_first_few_unknown_keys_and_counts_the_rest() {
        let schema = json!({
            "type": "object",
            "properties": {"bed": {"type": "string"}},
            "additionalProperties": false,
        });
        let numbered = |count: usize| {
            let keys = (0..count).map(|index| (format!("key{index:06}"), Value::Null));
            Value::Object(keys.collect())
        };
        let long = "k".repeat(2_000);
        let long_first = json!({long.clone(): 1, "last": 2});
        let long_second = json!({"first": 1, long.clone(): 2, "last": 3});

        let sentences = [numbered(10), numbered(90_000), long_first, long_second]
            .map(|sent| Arguments::declared(&schema, &sent).unwrap_err().to_string());

        let ten = "\"key000000\", \"key000001\", \"key000002\", \"key000003\", \"key000004\", \"key000005\", \
                   \"key000006\", \"key000007\", \"key000008\", \"key000009\"";
        assert_eq!(
            sentences,
            [
                format!("unknown arguments {ten}. This tool takes: bed."),
                format!("unknown arguments {ten} and 89990 more. This tool takes: bed."),
                format!("unknown arguments \"{long}\" and 1 more. This tool takes: bed."),
                "unknown arguments \"first\" and 2 more. This tool takes: bed.".to_owned(),
            ]
        );
    }

    #[test]
    fn a_sent_value_is_judged_by_code_points_and_quoted_as_the_sentence_spells_it() {
        let sent = json!({
            "limit": 1e-7,
            "color": "x".repeat(70),
            "state": 12,
            "owns": null,
            "query": "é".repeat(129),
            "prerequisites": "Big task",
        });
        let arguments = Arguments::new(&sent).unwrap();
        let hues = [("gold", 0), ("sky", 1)];

        let refusals = [
            arguments.limit(200, 1000).err(),
            arguments.optional_one_of("color", &hues).err(),
            arguments.optional_one_of("state", &hues).err(),
            arguments.optional_string("query", Some(128)).err(),
            arguments.ids("prerequisites", 200, 128).err(),
        ];
        let accepted = (
            arguments.optional_bool("owns"),
            arguments.optional_string("query", None).map(|query| query.map(str::len)),
            Arguments::new(&json!({"limit": 2.9})).map(|sent| sent.limit(200, 1000)),
        );
        let literals = [json!(0.1), json!(1e300), json!(-3), json!(true), json!([1])]
            .map(|value| Sent::new(&value).literal());

        assert_eq!(
            refusals,
            [
                Some(ArgumentRefusal::LimitOutOfRange {
                    given: "1e-07".to_owned(),
                    max: 1000
                }),
                Some(ArgumentRefusal::NotOneOf {
                    path: "color".to_owned(),
                    given: "a 70-character string".to_owned(),
                    legal: vec!["gold", "sky"]
                }),
                Some(ArgumentRefusal::NotAStringOneOf {
                    argument: "state".to_owned(),
                    given: "number",
                    legal: vec!["gold", "sky"]
                }),
                Some(ArgumentRefusal::TooLong {
                    path: "query".to_owned(),
                    chars: 129,
                    cap: 128
                }),
                Some(ArgumentRefusal::WrongType {
                    argument: "prerequisites".to_owned(),
                    wanted: "an array of strings",
                    given: "string"
                }),
            ]
        );
        assert_eq!(accepted, (Ok(None), Ok(Some(258)), Ok(Ok(2))));
        assert_eq!(literals, ["0.1", "1e+300", "-3", "true", "an array"]);
    }

    #[test]
    fn a_flag_a_tool_requires_is_read_as_sent_and_refused_where_it_is_left_out_null_or_no_flag() {
        let sent = json!({"dry": false, "shaded": null, "row": "true"});
        let arguments = Arguments::new(&sent).unwrap();

        let flags = ["dry", "shaded", "sunny", "row"]
            .map(|name| arguments.required_bool(name).map_err(|refusal| refusal.to_string()));

        assert_eq!(
            flags,
            [
                Ok(false),
                Err("missing required argument \"shaded\"".to_owned()),
                Err("missing required argument \"sunny\"".to_owned()),
                Err("argument \"row\" must be a boolean, got string".to_owned()),
            ]
        );
    }

    #[test]
    fn a_whole_number_is_read_however_it_is_spelled_and_a_fraction_is_refused_not_cut() {
        let sent = json!({
            "row": 5,
            "seeds": 5.0,
            "at": 9_007_199_254_740_991_u64,
            "depth": -2.5,
            "count": 9_007_199_254_740_992_u64,
            "label": "5",
            "width": null,
        });
        let arguments = Arguments::new(&sent).unwrap();

        let whole = ["row", "seeds", "at"].map(|name| arguments.required_integer(name));
        let numbers = ["row", "depth", "width"].map(|name| arguments.optional_number(name));
        let refused = ["depth", "count", "label", "width"]
            .map(|name| arguments.required_integer(name).unwrap_err().to_string());

        assert_eq!(whole, [Ok(5), Ok(5), Ok(9_007_199_254_740_991)]);
        assert_eq!(numbers, [Ok(Some(5.0)), Ok(Some(-2.5)), Ok(None)]);
        assert_eq!(
            refused,
            [
                "argument \"depth\" must be a whole number",
                "argument \"count\" must be a whole number JSON holds exactly, up to 9007199254740991 either way",
                "argument \"label\" must be a number, got string",
                "missing required argument \"width\"",
            ]
        );
    }
}
