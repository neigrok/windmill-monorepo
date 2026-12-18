use std::collections::BTreeSet;
use std::fmt;

use domain::ids::{StepId, TreeId};
use domain::plans::planned::Grant;
use serde_json::{Map, Value};

use crate::catalogue::Tool;

// Every refusal a call meets, worded here alone from the values that decided it (§7.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoSuchTool,
    NotGranted {
        grant: Grant,
    },
    UnknownArgument {
        path: String,
        holder: Option<String>,
        declared: Vec<String>,
    },
    NotAnObject {
        given: &'static str,
    },
    MissingTreeId,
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
    FieldsNotAnArray {
        argument: String,
        legal: Vec<&'static str>,
    },
    FieldNotAString {
        element: String,
        legal: Vec<&'static str>,
    },
    FieldUnknown {
        element: String,
        name: String,
        legal: Vec<&'static str>,
    },
    LimitOutOfRange {
        given: String,
        max: usize,
    },
    CursorUnknown {
        cursor: String,
    },
    NodeIdCount {
        max: usize,
    },
    NodeIdRepeated {
        id: String,
    },
    NoSuchTree {
        tree: String,
    },
    NoSuchFolder {
        folder: String,
    },
    AnswerTooLarge {
        cap: usize,
    },
    Failed,
}

impl Refusal {
    // The gate refuses under the name the call sent; a tool under its own.
    pub fn sentence(&self, tool: Tool) -> String {
        match self {
            Refusal::NoSuchTool | Refusal::NotGranted { .. } | Refusal::UnknownArgument { .. } => {
                format!("{}: {self}", tool.public_name())
            }
            Refusal::NotAnObject { .. }
            | Refusal::MissingTreeId
            | Refusal::WrongType { .. }
            | Refusal::TooLong { .. }
            | Refusal::NotOneOf { .. }
            | Refusal::NotAStringOneOf { .. }
            | Refusal::FieldsNotAnArray { .. }
            | Refusal::FieldNotAString { .. }
            | Refusal::FieldUnknown { .. }
            | Refusal::LimitOutOfRange { .. }
            | Refusal::CursorUnknown { .. }
            | Refusal::NodeIdCount { .. }
            | Refusal::NodeIdRepeated { .. }
            | Refusal::NoSuchTree { .. }
            | Refusal::NoSuchFolder { .. }
            | Refusal::AnswerTooLarge { .. }
            | Refusal::Failed => format!("{}: {self}", tool.name()),
        }
    }

    // No tool answers a name the catalogue does not hold, so the sentence names what was sent.
    pub fn no_such_tool(sent: &str) -> String {
        format!("{sent}: {}", Refusal::NoSuchTool)
    }

    // The code a refusal is counted under, in spans and logs.
    pub fn outcome(&self) -> &'static str {
        match self {
            Refusal::NoSuchTool => "no-such-tool",
            Refusal::NotGranted { .. } => "not-granted",
            Refusal::UnknownArgument { .. } => "invalid-arguments",
            Refusal::Failed => "failed",
            Refusal::NotAnObject { .. }
            | Refusal::MissingTreeId
            | Refusal::WrongType { .. }
            | Refusal::TooLong { .. }
            | Refusal::NotOneOf { .. }
            | Refusal::NotAStringOneOf { .. }
            | Refusal::FieldsNotAnArray { .. }
            | Refusal::FieldNotAString { .. }
            | Refusal::FieldUnknown { .. }
            | Refusal::LimitOutOfRange { .. }
            | Refusal::CursorUnknown { .. }
            | Refusal::NodeIdCount { .. }
            | Refusal::NodeIdRepeated { .. }
            | Refusal::NoSuchTree { .. }
            | Refusal::NoSuchFolder { .. }
            | Refusal::AnswerTooLarge { .. } => "refused",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set = |legal: &[&str]| format!("{{{}}}", legal.join(", "));
        match self {
            Refusal::NoSuchTool => write!(
                formatter,
                "no such tool on this server — call tools/list for the whole surface."
            ),
            Refusal::NotGranted { grant } => write!(
                formatter,
                "this connection was not granted roadmap:{}, so it cannot run this tool. Reconnect and approve \
                 that level.",
                grant.name()
            ),
            Refusal::UnknownArgument {
                path,
                holder,
                declared,
            } => {
                let holder = holder.as_deref().unwrap_or("This tool");
                let takes = match declared.is_empty() {
                    true => "no arguments".to_owned(),
                    false => declared.join(", "),
                };
                write!(
                    formatter,
                    "unknown argument \"{path}\". {holder} takes: {takes}."
                )
            }
            Refusal::NotAnObject { given } => write!(
                formatter,
                "arguments must be a JSON object of this tool's named arguments, got {given}"
            ),
            Refusal::MissingTreeId => write!(
                formatter,
                "missing required argument \"treeId\". Call list_trees to see the roadmaps you own and their ids."
            ),
            Refusal::WrongType {
                argument,
                wanted,
                given,
            } => write!(
                formatter,
                "argument \"{argument}\" must be {wanted}, got {given}"
            ),
            Refusal::TooLong { path, chars, cap } => write!(
                formatter,
                "{path} is {chars} characters, {} over the {cap} cap",
                chars - cap
            ),
            Refusal::NotOneOf { path, given, legal } => {
                write!(formatter, "{path} {given} is not one of {}", set(legal))
            }
            Refusal::NotAStringOneOf {
                argument,
                given,
                legal,
            } => write!(
                formatter,
                "argument \"{argument}\" must be a string, got {given}, one of {}",
                set(legal)
            ),
            Refusal::FieldsNotAnArray { argument, legal } => write!(
                formatter,
                "argument \"{argument}\" must be an array of field names, one of {}",
                set(legal)
            ),
            Refusal::FieldNotAString { element, legal } => {
                write!(
                    formatter,
                    "{element} must be a string, one of {}",
                    set(legal)
                )
            }
            Refusal::FieldUnknown {
                element,
                name,
                legal,
            } => write!(
                formatter,
                "{element} \"{name}\" is not one of {}",
                set(legal)
            ),
            Refusal::LimitOutOfRange { given, max } => write!(
                formatter,
                "argument \"limit\" must be a number between 1 and {max}, got {given}"
            ),
            Refusal::CursorUnknown { cursor } => write!(
                formatter,
                "cursor \"{cursor}\" names no node in this result set. Call again without a cursor to walk it \
                 from the start."
            ),
            Refusal::NodeIdCount { max } => {
                write!(formatter, "nodeIds must contain 1 to {max} unique node ids")
            }
            Refusal::NodeIdRepeated { id } => write!(formatter, "nodeIds repeats \"{id}\""),
            Refusal::NoSuchTree { tree } => write!(formatter, "no such tree \"{tree}\""),
            Refusal::NoSuchFolder { folder } => write!(
                formatter,
                "no folder \"{folder}\" of yours. Call list_trees without \"folder\" to see each roadmap's folder."
            ),
            Refusal::AnswerTooLarge { cap } => write!(
                formatter,
                "response exceeds the {cap}-byte limit; retry with fewer nodeIds or fewer fields (summary instead \
                 of description). No nodes were omitted silently."
            ),
            Refusal::Failed => write!(
                formatter,
                "that call failed inside the server. The outcome may be uncertain; read the affected records \
                 before retrying. The detail is in the server log."
            ),
        }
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
    pub fn string(&self, path: &str, cap: Option<usize>) -> Result<Option<&'a str>, Refusal> {
        let text = match self.0 {
            Value::Null => return Ok(None),
            Value::String(text) => text.as_str(),
            Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_) => {
                return Err(Refusal::WrongType {
                    argument: path.to_owned(),
                    wanted: "a string",
                    given: self.type_name(),
                });
            }
        };

        let chars = text.chars().count();
        match cap {
            Some(cap) if chars > cap => Err(Refusal::TooLong {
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

    // A fraction is spelled as C's shortest `%g` that reads back as the same double, as today's sentences spell it.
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

// A call's arguments, read by the names its tool publishes; a null is an argument not sent.
pub struct Arguments<'a> {
    values: &'a Map<String, Value>,
}

impl<'a> Arguments<'a> {
    // The cap every id a call sends is held to, a tree's, a step's or a kind's.
    pub const ID_CHARS: usize = StepId::MAX_CHARS;

    pub fn new(sent: &'a Value) -> Result<Arguments<'a>, Refusal> {
        let Value::Object(values) = sent else {
            return Err(Refusal::NotAnObject {
                given: Sent::new(sent).type_name(),
            });
        };

        Ok(Arguments { values })
    }

    pub fn value(&self, name: &str) -> Option<&'a Value> {
        self.values.get(name).filter(|value| !value.is_null())
    }

    // A tree id the store could not hold names no tree, so it is refused as one, quoting what was sent.
    pub fn tree_id(&self) -> Result<TreeId, Refusal> {
        let Some(sent) = self.value("treeId") else {
            return Err(Refusal::MissingTreeId);
        };
        let Some(text) = Sent::new(sent).string("treeId", Some(Self::ID_CHARS))? else {
            return Err(Refusal::MissingTreeId);
        };
        if text.is_empty() {
            return Err(Refusal::MissingTreeId);
        }

        TreeId::new(text).map_err(|_| Refusal::NoSuchTree {
            tree: text.to_owned(),
        })
    }

    pub fn optional_bool(&self, name: &str) -> Result<Option<bool>, Refusal> {
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };

        match sent {
            Value::Bool(flag) => Ok(Some(*flag)),
            Value::Null
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_)
            | Value::Object(_) => Err(Refusal::WrongType {
                argument: name.to_owned(),
                wanted: "a boolean",
                given: Sent::new(sent).type_name(),
            }),
        }
    }

    pub fn optional_string(
        &self,
        name: &str,
        cap: Option<usize>,
    ) -> Result<Option<&'a str>, Refusal> {
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };

        Sent::new(sent).string(name, cap)
    }

    pub fn optional_one_of<T: Copy>(
        &self,
        name: &str,
        legal: &[(&'static str, T)],
    ) -> Result<Option<T>, Refusal> {
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };
        let names: Vec<&'static str> = legal.iter().map(|(legal_name, _)| *legal_name).collect();
        let Value::String(text) = sent else {
            return Err(Refusal::NotAStringOneOf {
                argument: name.to_owned(),
                given: Sent::new(sent).type_name(),
                legal: names,
            });
        };

        match legal.iter().find(|(legal_name, _)| legal_name == text) {
            Some((_, chosen)) => Ok(Some(*chosen)),
            None => Err(Refusal::NotOneOf {
                path: name.to_owned(),
                given: Sent::new(sent).literal(),
                legal: names,
            }),
        }
    }

    // The fields `name` asks for, none where it asks for nothing.
    pub fn fields<F: Copy + Ord>(
        &self,
        name: &str,
        vocabulary: &[(&'static str, F)],
    ) -> Result<Option<BTreeSet<F>>, Refusal> {
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };
        let legal: Vec<&'static str> = vocabulary.iter().map(|(field, _)| *field).collect();
        let Value::Array(asked) = sent else {
            return Err(Refusal::FieldsNotAnArray {
                argument: name.to_owned(),
                legal,
            });
        };

        let mut chosen = BTreeSet::new();
        for (index, field) in asked.iter().enumerate() {
            let element = format!("{name}[{index}]");
            let Value::String(field) = field else {
                return Err(Refusal::FieldNotAString { element, legal });
            };
            let Some((_, known)) = vocabulary.iter().find(|(legal_name, _)| legal_name == field)
            else {
                return Err(Refusal::FieldUnknown {
                    element,
                    name: field.clone(),
                    legal,
                });
            };
            chosen.insert(*known);
        }
        Ok(Some(chosen))
    }

    // A whole page size, a fraction cut down to its whole part.
    pub fn limit(&self, default: usize, max: usize) -> Result<usize, Refusal> {
        let Some(sent) = self.value("limit") else {
            return Ok(default);
        };
        let refused = Refusal::LimitOutOfRange {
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

    pub fn cursor(&self) -> Option<&'a str> {
        self.value("cursor").and_then(Value::as_str).filter(|cursor| !cursor.is_empty())
    }

    // The ids asked for, in the order asked, each once.
    pub fn node_ids(&self, max: usize) -> Result<Vec<&'a str>, Refusal> {
        let count_refused = Refusal::NodeIdCount { max };
        let Some(Value::Array(sent)) = self.value("nodeIds") else {
            return Err(count_refused);
        };
        if sent.is_empty() || sent.len() > max {
            return Err(count_refused);
        }

        let mut ids: Vec<&'a str> = Vec::with_capacity(sent.len());
        for (index, id) in sent.iter().enumerate() {
            let path = format!("nodeIds[{index}]");
            let Some(id) = Sent::new(id).string(&path, Some(Self::ID_CHARS))? else {
                return Err(Refusal::WrongType {
                    argument: path,
                    wanted: "a string",
                    given: "null",
                });
            };
            if id.is_empty() {
                return Err(Refusal::WrongType {
                    argument: path,
                    wanted: "a non-empty string",
                    given: "\"\"",
                });
            }
            if ids.contains(&id) {
                return Err(Refusal::NodeIdRepeated { id: id.to_owned() });
            }
            ids.push(id);
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn every_refusal_is_worded_once_from_the_values_that_decided_it() {
        let fields = vec!["id", "label"];
        let refusals = [
            (Tool::GetTree, Refusal::NoSuchTool),
            (Tool::GetTree, Refusal::NotGranted { grant: Grant::Read }),
            (
                Tool::GetTree,
                Refusal::UnknownArgument {
                    path: "nodeId".to_owned(),
                    holder: None,
                    declared: vec!["treeId".to_owned(), "fields".to_owned()],
                },
            ),
            (
                Tool::GetNodes,
                Refusal::UnknownArgument {
                    path: "fields[0].name".to_owned(),
                    holder: Some("fields[0]".to_owned()),
                    declared: vec![],
                },
            ),
            (Tool::GetTree, Refusal::NotAnObject { given: "string" }),
            (Tool::GetProgress, Refusal::MissingTreeId),
            (
                Tool::FindNodes,
                Refusal::WrongType {
                    argument: "owns".to_owned(),
                    wanted: "a boolean",
                    given: "string",
                },
            ),
            (
                Tool::GetNodes,
                Refusal::TooLong {
                    path: "nodeIds[0]".to_owned(),
                    chars: 130,
                    cap: 128,
                },
            ),
            (
                Tool::FindNodes,
                Refusal::NotOneOf {
                    path: "state".to_owned(),
                    given: "\"done\"".to_owned(),
                    legal: vec!["locked", "available", "complete"],
                },
            ),
            (
                Tool::FindNodes,
                Refusal::NotAStringOneOf {
                    argument: "color".to_owned(),
                    given: "number",
                    legal: vec!["gold", "sky"],
                },
            ),
            (
                Tool::GetTree,
                Refusal::FieldsNotAnArray {
                    argument: "kindFields".to_owned(),
                    legal: fields.clone(),
                },
            ),
            (
                Tool::GetNodes,
                Refusal::FieldNotAString {
                    element: "fields[1]".to_owned(),
                    legal: fields.clone(),
                },
            ),
            (
                Tool::GetProgress,
                Refusal::FieldUnknown {
                    element: "fields[0]".to_owned(),
                    name: "colour".to_owned(),
                    legal: fields,
                },
            ),
            (
                Tool::GetTree,
                Refusal::LimitOutOfRange {
                    given: "0".to_owned(),
                    max: 1000,
                },
            ),
            (
                Tool::FindNodes,
                Refusal::CursorUnknown {
                    cursor: "Big task".to_owned(),
                },
            ),
            (Tool::GetNodes, Refusal::NodeIdCount { max: 200 }),
            (
                Tool::GetNodes,
                Refusal::NodeIdRepeated {
                    id: "Big task".to_owned(),
                },
            ),
            (
                Tool::GetDiagnostics,
                Refusal::NoSuchTree {
                    tree: "t_00000000000000ff".to_owned(),
                },
            ),
            (
                Tool::ListTrees,
                Refusal::NoSuchFolder {
                    folder: "f_00000000000000ff".to_owned(),
                },
            ),
            (Tool::GetNodes, Refusal::AnswerTooLarge { cap: 262144 }),
            (Tool::GetTree, Refusal::Failed),
        ];

        let mut sentences: Vec<String> =
            refusals.iter().map(|(tool, refusal)| refusal.sentence(*tool)).collect();
        sentences.push(Refusal::no_such_tool("roadmap_nope"));

        assert_eq!(
            sentences,
            [
                "roadmap_get_tree: no such tool on this server — call tools/list for the whole surface.",
                "roadmap_get_tree: this connection was not granted roadmap:read, so it cannot run this tool. \
                 Reconnect and approve that level.",
                "roadmap_get_tree: unknown argument \"nodeId\". This tool takes: treeId, fields.",
                "roadmap_get_nodes: unknown argument \"fields[0].name\". fields[0] takes: no arguments.",
                "get_tree: arguments must be a JSON object of this tool's named arguments, got string",
                "get_progress: missing required argument \"treeId\". Call list_trees to see the roadmaps you own \
                 and their ids.",
                "find_nodes: argument \"owns\" must be a boolean, got string",
                "get_nodes: nodeIds[0] is 130 characters, 2 over the 128 cap",
                "find_nodes: state \"done\" is not one of {locked, available, complete}",
                "find_nodes: argument \"color\" must be a string, got number, one of {gold, sky}",
                "get_tree: argument \"kindFields\" must be an array of field names, one of {id, label}",
                "get_nodes: fields[1] must be a string, one of {id, label}",
                "get_progress: fields[0] \"colour\" is not one of {id, label}",
                "get_tree: argument \"limit\" must be a number between 1 and 1000, got 0",
                "find_nodes: cursor \"Big task\" names no node in this result set. Call again without a cursor to \
                 walk it from the start.",
                "get_nodes: nodeIds must contain 1 to 200 unique node ids",
                "get_nodes: nodeIds repeats \"Big task\"",
                "get_diagnostics: no such tree \"t_00000000000000ff\"",
                "list_trees: no folder \"f_00000000000000ff\" of yours. Call list_trees without \"folder\" to see each \
                 roadmap's folder.",
                "get_nodes: response exceeds the 262144-byte limit; retry with fewer nodeIds or fewer fields \
                 (summary instead of description). No nodes were omitted silently.",
                "get_tree: that call failed inside the server. The outcome may be uncertain; read the affected \
                 records before retrying. The detail is in the server log.",
                "roadmap_nope: no such tool on this server — call tools/list for the whole surface.",
            ]
        );
    }

    #[test]
    fn a_sent_value_is_judged_by_code_points_and_quoted_as_the_sentence_spells_it() {
        let sent = json!({
            "treeId": "t_1",
            "limit": 1e-7,
            "nodeIds": ["Big task", "Big task"],
            "fields": ["id", 12],
            "color": "x".repeat(70),
            "state": 12,
            "owns": null,
            "query": "é".repeat(129),
        });
        let arguments = Arguments::new(&sent).unwrap();
        let hues = [("gold", 0), ("sky", 1)];
        let fields = [("id", 0), ("label", 1)];

        let refusals = [
            arguments.tree_id().err(),
            arguments.limit(200, 1000).err(),
            arguments.node_ids(200).err(),
            arguments.fields("fields", &fields).err(),
            arguments.optional_one_of("color", &hues).err(),
            arguments.optional_one_of("state", &hues).err(),
            arguments.optional_string("query", Some(Arguments::ID_CHARS)).err(),
        ];
        let accepted = (
            arguments.optional_bool("owns"),
            arguments.optional_string("query", None).map(|query| query.map(str::len)),
            Arguments::new(&json!({"treeId": "", "limit": 2.9}))
                .map(|empty| (empty.tree_id(), empty.limit(200, 1000))),
        );
        let literals = [json!(0.1), json!(1e300), json!(-3), json!(true), json!([1])]
            .map(|value| Sent::new(&value).literal());

        assert_eq!(
            refusals,
            [
                Some(Refusal::NoSuchTree {
                    tree: "t_1".to_owned()
                }),
                Some(Refusal::LimitOutOfRange {
                    given: "1e-07".to_owned(),
                    max: 1000
                }),
                Some(Refusal::NodeIdRepeated {
                    id: "Big task".to_owned()
                }),
                Some(Refusal::FieldNotAString {
                    element: "fields[1]".to_owned(),
                    legal: vec!["id", "label"]
                }),
                Some(Refusal::NotOneOf {
                    path: "color".to_owned(),
                    given: "a 70-character string".to_owned(),
                    legal: vec!["gold", "sky"]
                }),
                Some(Refusal::NotAStringOneOf {
                    argument: "state".to_owned(),
                    given: "number",
                    legal: vec!["gold", "sky"]
                }),
                Some(Refusal::TooLong {
                    path: "query".to_owned(),
                    chars: 129,
                    cap: 128
                }),
            ]
        );
        assert_eq!(
            accepted,
            (
                Ok(None),
                Ok(Some(258)),
                Ok((Err(Refusal::MissingTreeId), Ok(2)))
            )
        );
        assert_eq!(literals, ["0.1", "1e+300", "-3", "true", "an array"]);
    }
}
