use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{ProductName, ScopeRef};
use sync_core::json::Json;

use crate::errors::{BodyError, FrameFault, Stopped};
use crate::model::device_row::DeviceRow;
use crate::model::replica_meta::Replicas;
use crate::outcome::Answer;
use crate::store::body::Body;
use crate::store::entity::Entity;
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::{Found, SliceReader};

// Which of a product's device rows a reading holds: those under the keys named, or those of one kind, which is the name the registry declares them under.
#[derive(Debug)]
pub enum DeviceRowsPart {
    Keys(BTreeSet<Box<str>>),
    Kind(Box<str>),
}

impl DeviceRowsPart {
    // Whether a row is one of them.
    pub fn holds(&self, row: &DeviceRow) -> bool {
        match self {
            Self::Keys(keys) => keys.contains(row.row_key()),
            Self::Kind(kind) => row.kind() == Some(&**kind),
        }
    }
}

// A product's own rows on the device, in the active replica. No row of another kind is loaded for a kind: a row may hold a photo.
#[derive(Debug)]
pub struct DeviceRowsQuery {
    product: ProductName,
    part: DeviceRowsPart,
}

impl DeviceRowsQuery {
    pub const NAME: &'static str = "deviceRows";

    pub fn new(product: ProductName, part: DeviceRowsPart) -> Self {
        Self { product, part }
    }

    // Its arguments: a scope, whose product's the rows are, as a gesture's are; and either the keys of the rows, each one a row of that product takes, or one kind that product declares.
    pub fn decode(registry: &Registry, args: &Json) -> Result<Self, FrameFault> {
        let shape = FrameFault::shape;
        let read = ["keys", "kind", "scope"];
        let members = args.as_object().filter(|members| members.holds_only(&read));
        let members =
            members.ok_or(shape("args", "a scope, and the keys of rows or their kind"))?;

        let scope = members.get("scope").and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
        let product = scope.as_ref().and_then(|scope| registry.scope_product(scope));
        let product = product.ok_or(shape("args.scope", "a scope its registry holds"))?;

        let part = match (members.get("keys"), members.get("kind")) {
            (Some(keys), None) => {
                let no_keys = shape(
                    "args.keys",
                    "each a key a row of its product takes, each once",
                );
                let mut named = BTreeSet::new();
                for key in keys.as_array().ok_or(no_keys.clone())? {
                    let key = key.as_str().filter(|key| product.device_row(key).is_some());
                    if !named.insert(Box::from(key.ok_or(no_keys.clone())?)) {
                        return Err(no_keys);
                    }
                }
                DeviceRowsPart::Keys(named)
            }
            (None, Some(kind)) => {
                let declared = kind.as_str().and_then(|kind| product.device_kind(kind));
                let kind =
                    declared.ok_or(shape("args.kind", "a kind of row its product declares"))?;
                DeviceRowsPart::Kind(kind.name().into())
            }
            (Some(_), Some(_)) | (None, None) => {
                return Err(shape(
                    "args",
                    "the keys of rows or their kind, and not both",
                ));
            }
        };

        Ok(Self::new(product.name().clone(), part))
    }

    pub(crate) fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // A store of no active replica holds no product's row.
        let Some(active) = replicas.active() else {
            return Ok(Answer::DeviceRows(Vec::new()));
        };
        let handle = active.handle();
        let product = self.product.as_str();

        let bodies: Vec<&Body> = match &self.part {
            // Every key is asked before any is read, so one load brings them all.
            DeviceRowsPart::Keys(keys) => {
                let keys = keys.iter().map(|key| DeviceRow::key(handle, product, key));
                let found: Vec<Found<'_>> = keys.map(|key| reader.find(&key)).collect();
                if found.contains(&Found::Lacking) {
                    return Err(Stopped::Lacking);
                }

                let held = found.into_iter().filter_map(|found| match found {
                    Found::Body(body) => Some(body),
                    Found::Absent | Found::Lacking => None,
                });
                held.collect()
            }
            DeviceRowsPart::Kind(kind) => {
                let of_kind = Selection::new(KeySet::device_rows(handle, product, kind));
                let Some(met) = reader.select(&of_kind) else {
                    return Err(Stopped::Lacking);
                };
                met.iter().collect()
            }
        };

        let rows = bodies.into_iter().map(|body| DeviceRow::read(body, &[], registry));
        let rows = rows.collect::<Result<Vec<DeviceRow>, BodyError>>()?;
        // A key names candidates: a row a walk met under a kind that its key is not of, as the registry now declares it, is none of that kind.
        let rows = rows.into_iter().filter(|row| self.part.holds(row));

        Ok(Answer::DeviceRows(rows.collect()))
    }
}
