use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::errors::BodyError;
use crate::store::batch::{Stored, StoredRecord};
use crate::store::body::Body;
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

    pub fn decode(body: &Body) -> Result<Self, BodyError> {
        let key = body.key();
        let handle = key.handle()?;
        let product = key.text(1, "a product")?;
        let row_key = key.text(2, "a row's key")?;

        Ok(Self::new(handle, product, row_key, body.json()?))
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

impl Stored for DeviceRow {
    fn stored(&self) -> Vec<StoredRecord> {
        let parts = [self.handle.as_str(), &self.product, &self.key].map(KeyPart::text);
        let body = Body::new(Key::new(Table::DeviceRow, parts.to_vec()), self.canonical());
        vec![StoredRecord::new(body, Vec::new())]
    }
}
