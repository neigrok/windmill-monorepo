use product_roadmap::time::EpochMillis;
use serde_json::Value;
use sync_core::declarations::registry::Registry;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::record::Record;
use sync_replica::model::references::RecordName;

use crate::drawn::{DrawnRecord, Receipt};

// A record of a case, before it is drawn: its name, itself, and whether a write that waits changes it.
pub struct CaseRecord {
    name: RecordName,
    record: Record,
    receipt: Option<Receipt>,
    is_queued: bool,
}

impl CaseRecord {
    pub fn registry() -> Registry {
        let registry = include_str!("../../../../api-contract/roadmap/sync/roadmap.registry.json");
        Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap()
    }

    pub fn new(registry: &Registry, row: &Value, queued: &[Value]) -> CaseRecord {
        let type_name = row["t"].as_str().unwrap();
        let id = Json::parse(row["id"].to_string().as_bytes()).unwrap();
        // A case leaves out whether a text was joined of two, which none of its rules asks.
        let mut whole = row.clone();
        let texts = whole.get_mut("x").and_then(Value::as_object_mut);
        for text in texts.into_iter().flat_map(|texts| texts.values_mut()) {
            text["merged"] = Value::Bool(false);
        }
        let json = Json::parse(whole.to_string().as_bytes()).unwrap();
        let time = |member: &str| row[member].as_u64().map(EpochMillis::new);

        CaseRecord {
            name: RecordName::new(type_name, RecordId::new(&id).unwrap()),
            record: Record::decode(registry.type_decl(type_name).unwrap(), &json).unwrap(),
            receipt: time("rc").zip(time("ru")).map(|(rc, ru)| Receipt::new(rc, ru)),
            is_queued: queued.iter().any(|name| name["t"] == row["t"] && name["id"] == row["id"]),
        }
    }

    pub fn drawn(&self) -> DrawnRecord<'_> {
        DrawnRecord::new(&self.name, &self.record)
            .with_receipt(self.receipt)
            .with_queued(self.is_queued)
    }
}
