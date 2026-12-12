use std::collections::BTreeMap;

use sync_core::declarations::registry::Registry;
use sync_core::digest::{Digest, RowHash};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::record::{Life, LifeState};
use sync_core::row::Row;

use crate::corpus::{CorpusFile, Vector};
use crate::errors::CorpusError;
use crate::names::EntryName;
use crate::probe::load_probe_registry;

// A row's hash as a client holds it: by page form, as received for an unknown type, none when dead.
pub fn received_row_hash(
    file: &CorpusFile,
    vector: &Vector,
    registry: &Registry,
    row: &Json,
) -> Result<Option<RowHash>, CorpusError> {
    let declared = row.get("t").and_then(Json::as_str).and_then(|name| registry.type_decl(name));
    if declared.is_some() {
        let row = Row::decode(registry, row).map_err(|error| CorpusError::RefusedRecord {
            path: file.path().clone(),
            vector: vector.name().clone(),
            error,
        })?;
        return Ok(row.page_form().hash());
    }

    let life = row.get("life").map(Life::decode).transpose();
    let life = life.map_err(|_| file.malformed(vector, "not a life"))?;
    let alive = LifeState::new(life.as_ref()) == LifeState::Alive;

    Ok(alive.then(|| RowHash::new(&Canonical::new(row))))
}

// digest/row: one row's hash, as 64 hexadecimal characters.
pub fn rows(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let registry = load_probe_registry()?;

    let mut answers = Vec::new();
    for vector in file.vectors()? {
        let Some(row) = vector.input().get("row") else {
            return Err(file.malformed(vector, "the input holds no row"));
        };

        let hash = received_row_hash(file, vector, &registry, row)?;
        let hash = Digest::ZERO.apply(None, hash);

        let members = BTreeMap::from([(Box::from("hash"), Json::String(hash.to_string().into()))]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

// digest/scope: the digest of a set of rows, or a start digest moved by row changes.
pub fn scopes(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let registry = load_probe_registry()?;

    let mut answers = Vec::new();
    for vector in file.vectors()? {
        let input = vector.input();
        let row_hash = |row: &Json| -> Result<Option<RowHash>, CorpusError> {
            if *row == Json::Null {
                return Ok(None);
            }
            received_row_hash(file, vector, &registry, row)
        };

        let digest = match input.get("rows") {
            Some(rows) => {
                let rows = rows.as_array();
                let rows = rows.ok_or_else(|| file.malformed(vector, "rows is not a list"))?;
                rows.iter().try_fold(Digest::ZERO, |digest, row| {
                    let hash = row_hash(row)?;
                    Ok::<Digest, CorpusError>(digest.apply(None, hash))
                })?
            }
            None => {
                let start = input.get("start").and_then(Json::as_str);
                let start = start.and_then(|start| Digest::parse(start).ok());
                let start = start.ok_or_else(|| file.malformed(vector, "start is not a digest"))?;
                let changes = input.get("changes").and_then(Json::as_array);
                let changes =
                    changes.ok_or_else(|| file.malformed(vector, "changes is not a list"))?;
                changes.iter().try_fold(start, |digest, change| {
                    let before = row_hash(change.get("before").unwrap_or(&Json::Null))?;
                    let after = row_hash(change.get("after").unwrap_or(&Json::Null))?;
                    Ok::<Digest, CorpusError>(digest.apply(before, after))
                })?
            }
        };

        let digest = Json::String(digest.to_string().into());
        let members = BTreeMap::from([(Box::from("digest"), digest)]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}
