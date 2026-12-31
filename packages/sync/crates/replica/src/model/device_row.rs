use sync_core::declarations::registry::Registry;
use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::errors::BodyError;
use crate::store::body::Body;
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Handle, Key, KeyPart, SearchKey, Table};

// A product's own row on the device, which only its product reads and writes: any JSON under a key of its choosing.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceRow {
    handle: Handle,
    product: Box<str>,
    row_key: Box<str>,
    // The kind the registry declares its key under; none of a product or a key it does not declare.
    kind: Option<Box<str>>,
    value: Json,
}

impl DeviceRow {
    // A row of a product under a key, of the kind that product's first pattern to take the key declares.
    pub fn new(
        handle: Handle,
        registry: &Registry,
        product: &str,
        row_key: &str,
        value: Json,
    ) -> Self {
        let declared = registry.product_id(product).map(|product| registry.product(product));
        let kind = declared.and_then(|product| product.device_row(row_key));

        Self {
            handle,
            product: product.into(),
            row_key: row_key.into(),
            kind: kind.map(|kind| kind.name().into()),
            value,
        }
    }

    // The row a body holds; none where its bytes are no value, which hides that row alone: it stays as it is stored until its product writes under its key. A fault of the key is no row of this build.
    pub fn legible(body: &Body, registry: &Registry) -> Result<Option<Self>, BodyError> {
        match Self::read(body, &[], registry) {
            Ok(row) => Ok(Some(row)),
            Err(error) if error.key_fault().is_some() => Err(error),
            Err(_) => Ok(None),
        }
    }

    // The key a store holds a row under: its replica, its product and the key its product chose, by which a row is deleted without being read.
    pub fn key(handle: &Handle, product: &str, row_key: &str) -> Key {
        let parts = [handle.as_str(), product, row_key].map(KeyPart::text);
        Key::new(Table::DeviceRow, &parts)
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

    // The row among another replica's, under the key its product chose.
    pub fn moved_to(self, handle: Handle) -> Self {
        Self { handle, ..self }
    }

    // The kind the registry declares its key under.
    pub fn kind(&self) -> Option<&str> {
        self.kind.as_deref()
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
    fn decode(bodies: &Bodies<'_>, registry: &Registry) -> Result<Self, BodyError> {
        let body = bodies.whole();
        let key = body.key();
        let handle = key.handle()?;
        let product = key.text(1, "a product")?;
        let row_key = key.text(2, "a row's key")?;

        Ok(Self::new(
            handle,
            registry,
            &product,
            &row_key,
            body.json()?,
        ))
    }
}

impl Stored for DeviceRow {
    // A row carries its kind, which finds the rows of that kind without the others: one the registry does not declare carries none.
    fn stored(&self) -> Vec<StoredRecord> {
        let key = Self::key(&self.handle, &self.product, &self.row_key);
        let body = Body::new(key, self.canonical());
        let kind = self.kind.iter().map(|kind| SearchKey::kind(&self.handle, &self.product, kind));

        vec![StoredRecord::new(body, kind.collect())]
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::ReplicaId;

    use super::*;

    #[test]
    fn a_row_carries_the_kind_its_products_first_pattern_declares_and_none_the_registry_does_not() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());

        let search_keys = |product: &str, row_key: &str| {
            let row = DeviceRow::new(handle.clone(), &registry, product, row_key, Json::Null);
            let stored = row.stored();
            stored[0].search_keys().to_vec()
        };

        assert_eq!(
            search_keys("probe", "picture:pictAAAA0001"),
            [SearchKey::kind(&handle, "probe", "picture")]
        );
        assert_eq!(
            search_keys("probe", "rack"),
            [SearchKey::kind(&handle, "probe", "rack")]
        );
        // A key no pattern of its product takes, a pattern taken in part, and a product the registry does not declare.
        assert_eq!(search_keys("probe", "draft"), []);
        assert_eq!(search_keys("probe", "rack:pictAAAA0001"), []);
        assert_eq!(search_keys("gym", "rack"), []);
    }
}
