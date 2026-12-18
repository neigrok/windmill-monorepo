use domain::plans::planned::{Caller, Grant};
use serde_json::Value;

use crate::arguments::Refusal;
use crate::catalogue::Tool;

// What every call passes before its tool reads it: the grant the tool needs, and only keys its schema declares.
pub struct Gate;

impl Gate {
    pub fn admit(tool: Tool, caller: &Caller, arguments: &Value) -> Result<(), Refusal> {
        let grant: Grant = tool.grant();
        caller.require(grant).map_err(|_| Refusal::NotGranted { grant })?;

        Gate::declared(&tool.input_schema(), arguments, "")
    }

    // A key a closed object does not declare is named by its JSON path; a value's own shape is the tool's to judge.
    pub fn declared(schema: &Value, sent: &Value, path: &str) -> Result<(), Refusal> {
        match sent {
            Value::Object(values) => {
                let closed = schema["additionalProperties"] == Value::Bool(false);
                for (key, value) in values {
                    let here = match path.is_empty() {
                        true => key.clone(),
                        false => format!("{path}.{key}"),
                    };
                    let Some(declared) = schema["properties"].get(key) else {
                        if !closed {
                            continue;
                        }
                        let properties = schema["properties"].as_object();
                        return Err(Refusal::UnknownArgument {
                            path: here,
                            holder: Some(path.to_owned()).filter(|path| !path.is_empty()),
                            declared: properties.map_or(Vec::new(), |properties| {
                                properties.keys().cloned().collect()
                            }),
                        });
                    };
                    Gate::declared(declared, value, &here)?;
                }
                Ok(())
            }
            Value::Array(items) => {
                let Some(item_schema) = schema.get("items") else {
                    return Ok(());
                };
                for (index, item) in items.iter().enumerate() {
                    Gate::declared(item_schema, item, &format!("{path}[{index}]"))?;
                }
                Ok(())
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use domain::ids::AccountId;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_grant_reaches_its_level_alone_is_judged_before_the_keys_and_an_undeclared_key_is_named_by_its_path()
     {
        let reader = Caller::new(AccountId::new("john-doe"), &[Grant::Read]);
        let writer = Caller::new(AccountId::new("john-doe"), &[Grant::Write, Grant::Delete]);
        let sent = json!({"treeId": "t_0000000000000001"});
        let misnamed = json!({"treeId": "t_0000000000000001", "nodeId": "Big task"});

        let calls = [
            (Tool::GetTree, &reader, &sent),
            (Tool::GetTree, &writer, &sent),
            (Tool::GetDiagnostics, &reader, &misnamed),
            (Tool::GetDiagnostics, &writer, &misnamed),
        ];

        let sentences = calls.map(|(tool, caller, arguments)| {
            Gate::admit(tool, caller, arguments).map_err(|refusal| refusal.sentence(tool))
        });
        assert_eq!(
            sentences,
            [
                Ok(()),
                Err("roadmap_get_tree: this connection was not granted roadmap:read, so it cannot run this tool. \
                     Reconnect and approve that level."
                    .to_owned()),
                Err("roadmap_get_diagnostics: unknown argument \"nodeId\". This tool takes: includePointers, \
                     treeId."
                    .to_owned()),
                Err("roadmap_get_diagnostics: this connection was not granted roadmap:read, so it cannot run this \
                     tool. Reconnect and approve that level."
                    .to_owned()),
            ]
        );
    }
}
