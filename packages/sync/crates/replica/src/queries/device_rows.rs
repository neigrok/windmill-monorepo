use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{ProductName, ScopeRef};
use sync_core::json::Json;

use crate::errors::{BodyError, FrameFault, Stopped};
use crate::model::device_row::DeviceRow;
use crate::model::replica_meta::Replicas;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::body::Body;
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

    const NO_PRODUCT: FrameFault = FrameFault::shape("args.scope", "a scope its registry holds");
    const NO_KEYS: FrameFault = FrameFault::shape(
        "args.keys",
        "each a key a row of its product takes, each once",
    );
    const NO_KIND: FrameFault =
        FrameFault::shape("args.kind", "a kind of row its product declares");

    // The rows of the product a scope is one of, as a gesture's are, held to that product where the query is made: a key no row of it takes and a kind it does not declare name no row.
    pub fn new(
        registry: &Registry,
        scope: &ScopeRef,
        part: DeviceRowsPart,
    ) -> Result<Self, FrameFault> {
        let product = registry.scope_product(scope).ok_or(Self::NO_PRODUCT)?;

        match &part {
            DeviceRowsPart::Keys(keys)
                if keys.iter().any(|key| product.device_row(key).is_none()) =>
            {
                return Err(Self::NO_KEYS);
            }
            DeviceRowsPart::Kind(kind) if product.device_kind(kind).is_none() => {
                return Err(Self::NO_KIND);
            }
            DeviceRowsPart::Keys(_) | DeviceRowsPart::Kind(_) => {}
        }

        Ok(Self {
            product: product.name().clone(),
            part,
        })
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
        let scope = scope.ok_or(Self::NO_PRODUCT)?;

        let part = match (members.get("keys"), members.get("kind")) {
            (Some(keys), None) => {
                let mut named = BTreeSet::new();
                for key in keys.as_array().ok_or(Self::NO_KEYS)? {
                    let key = key.as_str().ok_or(Self::NO_KEYS)?;
                    if !named.insert(Box::from(key)) {
                        return Err(Self::NO_KEYS);
                    }
                }
                DeviceRowsPart::Keys(named)
            }
            (None, Some(kind)) => {
                let kind = kind.as_str().ok_or(Self::NO_KIND)?;
                DeviceRowsPart::Kind(kind.into())
            }
            (Some(_), Some(_)) | (None, None) => {
                return Err(shape(
                    "args",
                    "the keys of rows or their kind, and not both",
                ));
            }
        };

        Self::new(registry, &scope, part)
    }
}

impl TypedQuery for DeviceRowsQuery {
    type Answer = Vec<DeviceRow>;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        let keys = match &self.part {
            DeviceRowsPart::Keys(keys) => Some(keys.clone()),
            // A change names a row by its key alone, so any row of the product may be one of the kind.
            DeviceRowsPart::Kind(_) => None,
        };
        Basis::default().with(BasisPart::DeviceRows(self.product.as_str().into(), keys))
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // A store of no active replica holds no product's row.
        let Some(active) = replicas.active() else {
            return Ok(Vec::new());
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

        let rows = bodies.into_iter();
        let rows = rows.filter_map(|body| DeviceRow::legible(body, registry).transpose());
        let rows = rows.collect::<Result<Vec<DeviceRow>, BodyError>>()?;
        // A key names candidates: a row a walk met under a kind that its key is not of, as the registry now declares it, is none of that kind.
        let rows = rows.into_iter().filter(|row| self.part.holds(row));

        Ok(rows.collect())
    }
}
