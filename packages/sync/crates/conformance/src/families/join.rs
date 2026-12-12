use std::collections::BTreeMap;

use sync_core::delta::Delta;
use sync_core::join::{BornLattice, Joined, Lattice, LifeLattice, RankedLattice, RegisterLattice};
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::record::{Born, Life, Record, Register};
use sync_core::stamp::Stamp;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;
use crate::probe::load_probe_registry;

// The register families, one corpus file each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterFamily {
    Lww,
    Fww,
    Ranked,
}

// join/lww, join/fww and join/ranked: two registers, each null or `[value, stamp]`.
pub fn registers(
    file: &CorpusFile,
    family: RegisterFamily,
) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();
    for vector in file.vectors()? {
        let input = vector.input();
        let register = |member: &str| -> Result<Option<Register>, CorpusError> {
            let register = input.get(member).unwrap_or(&Json::Null);
            if *register == Json::Null {
                return Ok(None);
            }

            let Some([value, stamp]) = register.as_array() else {
                return Err(file.malformed(vector, "a register is not [value, stamp]"));
            };
            let stamp = Stamp::decode(stamp)
                .map_err(|_| file.malformed(vector, "a register's stamp is not a stamp"))?;
            Ok(Some(Register::new(value.clone(), stamp)))
        };

        let a = register("a")?;
        let b = register("b")?;

        let ranks: Option<BTreeMap<Box<str>, i64>> = match input.get("rank") {
            Some(ranks) => ranks.as_object().and_then(|ranks| {
                let ranked = ranks.members().iter().map(|(value, rank)| {
                    let rank = rank.as_number().and_then(Number::safe_integer)?;
                    Some((value.clone(), rank))
                });
                ranked.collect()
            }),
            None => Some(BTreeMap::new()),
        };
        let Some(ranks) = ranks else {
            return Err(file.malformed(vector, "rank is not a map of integer ranks"));
        };

        let lattice = match family {
            RegisterFamily::Lww => RegisterLattice::Lww,
            RegisterFamily::Fww => RegisterLattice::Fww,
            RegisterFamily::Ranked => RegisterLattice::Ranked(RankedLattice::new(&ranks)),
        };
        let joined = lattice.join(a.as_ref(), b.as_ref());

        let joined = joined.map_or(Json::Null, Register::to_json);
        let members = BTreeMap::from([(Box::from("join"), joined)]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

// join/life: two lives, each null or `[state, stamp]`.
pub fn lives(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();
    for vector in file.vectors()? {
        let input = vector.input();
        let life = |member: &str| -> Result<Option<Life>, CorpusError> {
            let life = input.get(member).unwrap_or(&Json::Null);
            if *life == Json::Null {
                return Ok(None);
            }

            let life = Life::decode(life).map_err(|_| file.malformed(vector, "not a life"))?;
            Ok(Some(life))
        };

        let a = life("a")?;
        let b = life("b")?;
        let joined = LifeLattice.join(a.as_ref(), b.as_ref());

        let joined = joined.map_or(Json::Null, Life::to_json);
        let members = BTreeMap::from([(Box::from("join"), joined)]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

// join/born: two borns, each null or a stamp.
pub fn borns(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();
    for vector in file.vectors()? {
        let input = vector.input();
        let born = |member: &str| -> Result<Option<Born>, CorpusError> {
            let born = input.get(member).unwrap_or(&Json::Null);
            if *born == Json::Null {
                return Ok(None);
            }

            let born = Born::decode(born).map_err(|_| file.malformed(vector, "not a stamp"))?;
            Ok(Some(born))
        };

        let a = born("a")?;
        let b = born("b")?;
        let joined = BornLattice.join(a.as_ref(), b.as_ref());

        let joined = joined.map_or(Json::Null, |born| born.to_json());
        let members = BTreeMap::from([(Box::from("join"), joined)]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

// join/record: a stored record of a probe type joined with a delta.
pub fn records(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let registry = load_probe_registry()?;

    let mut answers = Vec::new();
    for vector in file.vectors()? {
        let input = vector.input();
        let declared =
            input.get("type").and_then(Json::as_str).and_then(|name| registry.type_decl(name));
        let Some(declared) = declared else {
            return Err(file.malformed(vector, "type is not a type of the probe registry"));
        };

        let refused = |error| CorpusError::RefusedRecord {
            path: file.path().clone(),
            vector: vector.name().clone(),
            error,
        };
        let before = input.get("a").unwrap_or(&Json::Null);
        let before = Record::decode(declared, before).map_err(refused)?;
        let delta = input.get("b").unwrap_or(&Json::Null);
        let delta = Delta::decode(declared, delta).map_err(refused)?;

        let joined = Joined::new(&before, &delta).map_err(|error| CorpusError::RefusedJoin {
            path: file.path().clone(),
            vector: vector.name().clone(),
            error,
        })?;

        let after = joined.after().encode();
        let after =
            Json::parse(after.as_str().as_bytes()).map_err(|error| CorpusError::AnswerNotJson {
                path: file.path().clone(),
                vector: vector.name().clone(),
                error,
            })?;
        let members = BTreeMap::from([(Box::from("join"), after)]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}
