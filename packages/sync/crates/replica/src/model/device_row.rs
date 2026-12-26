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
    row_key: Box<str>,
    value: Json,
}

impl DeviceRow {
    pub fn new(handle: Handle, product: &str, row_key: &str, value: Json) -> Self {
        Self {
            handle,
            product: product.into(),
            row_key: row_key.into(),
            value,
        }
    }

    // The key a store holds a row under: its replica, its product and the key its product chose, by which a row is deleted without being read.
    pub fn key(handle: &Handle, product: &str, row_key: &str) -> Key {
        let parts = [handle.as_str(), product, row_key].map(KeyPart::text);
        Key::new(Table::DeviceRow, parts.to_vec())
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn product(&self) -> &str {
        &self.product
    }

    pub fn row_key(&self) -> &str {
        &self.row_key
    }

    pub fn value(&self) -> &Json {
        &self.value
    }

    // How many containers its body nests, which is its value.
    pub fn depth(&self) -> usize {
        self.value.depth()
    }

    pub fn canonical(&self) -> Canonical {
        Canonical::new(&self.value)
    }
}

impl Entity for DeviceRow {
    fn keys(&self) -> Vec<Key> {
        vec![Self::key(&self.handle, &self.product, &self.row_key)]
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
