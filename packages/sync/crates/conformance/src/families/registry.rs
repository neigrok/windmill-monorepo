use std::collections::BTreeMap;

use sync_core::declarations::registry::Registry;
use sync_core::id::RecordId;
use sync_core::json::{Json, Object};

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;

pub fn refusals(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let Some(document) = vector.input().get("registry") else {
            return Err(file.malformed(vector, "the input holds no registry"));
        };

        let admitted = Registry::load(document).is_ok();
        let members = BTreeMap::from([("admitted".into(), Json::Bool(admitted))]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

pub fn ids(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let document = input
            .get("registry")
            .ok_or_else(|| file.malformed(vector, "the input holds no registry"))?;
        let registry = Registry::load(document).map_err(|error| CorpusError::RefusedRegistry {
            path: file.path().clone(),
            vector: vector.name().clone(),
            error,
        })?;
        let type_id = input
            .get("type")
            .and_then(Json::as_str)
            .and_then(|name| registry.type_id(name))
            .ok_or_else(|| file.malformed(vector, "type is not a declared type"))?;
        let id_text = input
            .get("idJson")
            .and_then(Json::as_str)
            .ok_or_else(|| file.malformed(vector, "idJson is not a string"))?;

        let id = Json::parse(id_text.as_bytes()).ok();
        let is_id = id.as_ref().is_some_and(|id| registry.check_id(type_id, id).is_ok());
        let is_field =
            id.as_ref().is_some_and(|id| registry.check_reference(type_id, false, id).is_ok());
        let key = id.filter(|_| is_id).and_then(|id| RecordId::new(&id).ok());
        let key = key.map_or(Json::Null, |key| {
            Json::String(key.canonical().as_str().into())
        });

        let members = BTreeMap::from([
            ("id".into(), Json::Bool(is_id)),
            ("field".into(), Json::Bool(is_field)),
            ("argument".into(), Json::Bool(is_id)),
            ("key".into(), key),
        ]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

pub fn references(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let document = input
            .get("registry")
            .ok_or_else(|| file.malformed(vector, "the input holds no registry"))?;
        let Ok(registry) = Registry::load(document) else {
            let members = BTreeMap::from([("admitted".into(), Json::Bool(false))]);
            answers.push((vector.name().clone(), Json::Object(Object::new(members))));
            continue;
        };

        let admitted = match (input.get("field"), input.get("command")) {
            (Some(field), None) => {
                let type_id = field
                    .get("type")
                    .and_then(Json::as_str)
                    .and_then(|name| registry.type_id(name));
                let field_name = field.get("name").and_then(Json::as_str);
                let declared = type_id
                    .zip(field_name)
                    .and_then(|(type_id, name)| registry.field(type_id, name));
                let Some(declared) = declared else {
                    return Err(file.malformed(vector, "the field is not a declared field"));
                };
                let Some(value) = field.get("value") else {
                    return Err(file.malformed(vector, "the field holds no value"));
                };

                registry.check_field_value(declared, value).is_ok()
            }
            (None, Some(command)) => {
                let command_id = command
                    .get("name")
                    .and_then(Json::as_str)
                    .and_then(|name| registry.command_id(name));
                let Some(command_id) = command_id else {
                    return Err(file.malformed(vector, "the command is not a declared command"));
                };
                let Some(arguments) = command.get("args") else {
                    return Err(file.malformed(vector, "the command holds no args"));
                };

                registry.check_arguments(command_id, arguments).is_ok()
            }
            (None, None) => true,
            (Some(_), Some(_)) => {
                return Err(file.malformed(vector, "the input holds both a field and a command"));
            }
        };

        let members = BTreeMap::from([("admitted".into(), Json::Bool(admitted))]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}
