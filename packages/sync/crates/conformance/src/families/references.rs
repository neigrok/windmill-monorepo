use sync_core::declarations::leaves::Role;
use sync_core::id::{RecordId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::model::references::{Mapping, RecordMap, RecordName, Traversal};

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;
use crate::probe::load_probe_registry;

// `refs/traversal.json`: every record a delta or a command names, each with its role and the scope it lives in, in canonical order; and the holder after each of its maps renamed it, one map after the other.
pub fn traversal(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let registry = load_probe_registry()?;
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let scope = input.get("scope").and_then(Json::as_str);
        let Some(scope) = scope.and_then(|scope| ScopeRef::new(scope).ok()) else {
            return Err(file.malformed(vector, "scope names no scope"));
        };
        let (traversal, holder) = match (input.get("record"), input.get("cmd")) {
            (Some(record), None) => {
                let type_name = record.get("t").and_then(Json::as_str);
                let Some(declared) = type_name.and_then(|name| registry.type_decl(name)) else {
                    return Err(file.malformed(vector, "the record is of no declared type"));
                };
                (Traversal::new(&registry, declared), record)
            }
            (None, Some(cmd)) => {
                let name = cmd.get("name").and_then(Json::as_str);
                let Some(command) = name.and_then(|name| registry.command_id(name)) else {
                    return Err(file.malformed(vector, "the command is not a declared command"));
                };
                (
                    Traversal::command(&registry, registry.command(command)),
                    cmd,
                )
            }
            (Some(_), Some(_)) | (None, None) => {
                return Err(file.malformed(vector, "holds a record or a command, and not both"));
            }
        };

        let mut references = Vec::new();
        for reference in traversal.references(&scope, holder) {
            let role = match reference.role() {
                Role::Identity => "identity",
                Role::Ordinary => "ordinary",
                Role::Creation => "creation",
            };
            let reference = ObjectBuilder::new()
                .str("role", role)
                .str("scope", &reference.scope().to_string())
                .str("t", reference.name().type_name())
                .json("id", reference.name().id().to_json());
            references.push(reference.object());
        }
        references.sort_by_key(Canonical::new);

        let Some(maps) = input.get("maps").and_then(Json::as_array) else {
            return Err(file.malformed(vector, "maps is not a list"));
        };
        let mut after = holder.clone();
        for map in maps {
            let mut mappings = Vec::new();
            for mapping in map.as_array().unwrap_or_default() {
                let type_name = mapping.get("t").and_then(Json::as_str);
                let from = mapping.get("from").and_then(|from| RecordId::new(from).ok());
                let from = type_name.zip(from).map(|(name, from)| RecordName::new(name, from));
                let id = mapping.get("id").and_then(|id| RecordId::new(id).ok());
                let Some((from, id)) = from.zip(id) else {
                    return Err(file.malformed(vector, "a mapping holds no t, from and id"));
                };
                // A mapping names the scope its command renamed it in; the vectors leave it out of a global type's, which the holder's scope stands for.
                let Some(named) = mapping.get("scope") else {
                    mappings.push(Mapping::new(from, id, scope.clone()));
                    continue;
                };
                let renamed_in = named.as_str().and_then(|named| ScopeRef::new(named).ok());
                let Some(renamed_in) = renamed_in else {
                    return Err(file.malformed(vector, "a mapping's scope names no scope"));
                };

                mappings.push(Mapping::new(from, id, renamed_in));
            }

            let map = RecordMap::new(&registry, &mappings);
            after = traversal.renamed(&scope, &after, &map);
        }

        let answer = ObjectBuilder::new()
            .json("references", Json::Array(references.into()))
            .json("after", after);
        answers.push((vector.name().clone(), answer.object()));
    }

    Ok(answers)
}
