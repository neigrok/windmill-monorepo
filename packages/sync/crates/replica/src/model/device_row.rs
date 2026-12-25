use sync_core::declarations::registry::Registry;
use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::errors::BodyError;
use crate::store::body::Body;
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Handle, Key, KeyPart, Table};

// A product's own row on the device, which only its product reads and writes: any JSON under a key of its choosing.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceRow {
    handle: Handle,
    product: Box<str>,
    key: Box<str>,
    value: Json,
}

impl DeviceRow {
    pub fn new(handle: Handle, product: &str, key: &str, value: Json) -> Self {
        Self {
            handle,
            product: product.into(),
            key: key.into(),
            value,
        }
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn product(&self) -> &str {
        &self.product
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn canonical(&self) -> Canonical {
        Canonical::new(&self.value)
    }
}

impl Entity for DeviceRow {
    fn keys(&self) -> Vec<Key> {
        let parts = [self.handle.as_str(), &self.product, &self.key].map(KeyPart::text);
        vec![Key::new(Table::DeviceRow, parts.to_vec())]
    }

    // Its key names it whole, and its body is its value: `read` holds the key to these three parts and no more.
    fn decode(bodies: &Bodies<'_>, _: &Registry) -> Result<Self, BodyError> {
        let body = bodies.whole();
        let key = body.key();
        let handle = key.handle()?;
        let product = key.text(1, "a product")?;
        let row_key = key.text(2, "a row's key")?;

        Ok(Self::new(handle, product, row_key, body.json()?))
    }
}

impl Stored for DeviceRow {
    fn stored(&self) -> Vec<StoredRecord> {
        let bodies = self.keys().into_iter().map(|key| Body::new(key, self.canonical()));
        bodies.map(|body| StoredRecord::new(body, Vec::new())).collect()
    }
}
