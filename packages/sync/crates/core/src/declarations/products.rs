use crate::declarations::domain::Domain;
use crate::declarations::names::{Name, Names};
use crate::declarations::pattern::Pattern;
use crate::declarations::reader::Members;
use crate::errors::{RegistryError, Violation};
use crate::id::{ProductId, ProductName};
use crate::json::Json;

// A product of the registry: the surfaces it ships on, its device rows and its own refusal codes.
#[derive(Clone, Debug, PartialEq)]
pub struct ProductDecl {
    id: ProductId,
    name: ProductName,
    surfaces: Box<[Surface]>,
    device: Box<[DeviceRow]>,
    codes: Box<[Box<str>]>,
}

// A device row: keys its pattern admits, kept on the device or synced, holding values of its domain.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceRow {
    name: Box<str>,
    key_pattern: Pattern,
    local_only: bool,
    value: Option<Domain>,
}

impl ProductDecl {
    // The engine's own codes, which no product's `codes` may declare again.
    const ENGINE_CODES: &[&str] = &[
        "not-found",
        "scope-dead",
        "forbidden",
        "invalid",
        "too-large",
        "clock-skew",
        "id-taken",
        "id-spent",
        "unknown-record",
        "record-dead",
        "parent-dead",
        "stale",
        "cap",
        "base-unknown",
        "out-of-turn",
        "request-conflict",
        "request-running",
        "internal",
        "target-merged",
    ];

    pub fn new(name: &str, document: &Json, names: &Names<'_>) -> Result<Self, RegistryError> {
        let members = Members::new(
            document,
            &format!("products.{name}"),
            &["surfaces", "device", "codes"],
        )?;
        let id = names.product_id(name, members.place())?;
        let Ok(product_name) = ProductName::new(name) else {
            return Err(RegistryError::new(
                members.place(),
                Name::Product.refusal(name),
            ));
        };

        let surface_names = members.names("surfaces", Name::Text, 0)?.unwrap_or_default();
        let surfaces = surface_names
            .iter()
            .map(|surface| Surface::new(surface, &members.within("surfaces")))
            .collect::<Result<Box<[Surface]>, _>>()?;

        let rows = members.declarations("device", Name::Member)?;
        let mut device = Vec::new();
        for (row, row_document) in rows.iter().flatten() {
            let place = format!("{}.{row}", members.within("device"));
            device.push(DeviceRow::new(row, row_document, &place)?);
        }

        let codes = members.names("codes", Name::Code, 0)?.unwrap_or_default();
        if let Some(engine_code) = codes.iter().find(|code| Self::ENGINE_CODES.contains(code)) {
            return Err(RegistryError::new(
                &members.within("codes"),
                Violation::EngineCode((*engine_code).into()),
            ));
        }

        Ok(Self {
            id,
            name: product_name,
            surfaces,
            device: device.into_boxed_slice(),
            codes: codes.into_iter().map(Box::from).collect(),
        })
    }

    pub fn id(&self) -> ProductId {
        self.id
    }

    pub fn name(&self) -> &ProductName {
        &self.name
    }

    pub fn codes(&self) -> &[Box<str>] {
        &self.codes
    }

    // The device row a key is one of: the first of the product's whose pattern takes it.
    pub fn device_row(&self, key: &str) -> Option<&DeviceRow> {
        self.device.iter().find(|row| row.key_pattern.matches(key))
    }

    // The device row the product declares under a name, which is the kind of the rows its pattern takes.
    pub fn device_kind(&self, name: &str) -> Option<&DeviceRow> {
        self.device.iter().find(|row| &*row.name == name)
    }
}

impl DeviceRow {
    pub fn new(name: &str, document: &Json, place: &str) -> Result<Self, RegistryError> {
        let members = Members::new(document, place, &["keyPattern", "localOnly", "value"])?;
        let Some(key_pattern) = members.pattern("keyPattern")? else {
            return Err(RegistryError::new(
                place,
                Violation::MissingMember("keyPattern".into()),
            ));
        };
        let local_only = members.boolean("localOnly")?.unwrap_or(false);
        let value = members
            .get("value")
            .map(|value| Domain::new(value, &members.within("value")))
            .transpose()?;

        Ok(Self {
            name: name.into(),
            key_pattern,
            local_only,
            value,
        })
    }

    // The row's kind: the name its product declares it under.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn key_pattern(&self) -> &Pattern {
        &self.key_pattern
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    Web,
    Ios,
    Android,
}

impl Surface {
    pub fn new(name: &str, place: &str) -> Result<Self, RegistryError> {
        match name {
            "web" => Ok(Self::Web),
            "ios" => Ok(Self::Ios),
            "android" => Ok(Self::Android),
            other => Err(RegistryError::new(
                place,
                Violation::NotOneOf(other.into(), "web, ios or android"),
            )),
        }
    }
}
