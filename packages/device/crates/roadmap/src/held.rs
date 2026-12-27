use product_roadmap::ids::TreeId;
use product_roadmap::records::Meta;
use product_roadmap::roadmap::Roadmap;
use product_roadmap::time::EpochMillis;

use crate::drawn::{DrawnRecord, Receipt};
use crate::errors::Unreadable;

// When the server last received anything of a roadmap, and the newest time the phone itself holds of it, which orders one no server has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoadmapDates {
    updated_at: Option<EpochMillis>,
    stamped_at: Option<EpochMillis>,
}

impl RoadmapDates {
    pub fn new(updated_at: Option<EpochMillis>, stamped_at: Option<EpochMillis>) -> RoadmapDates {
        RoadmapDates {
            updated_at,
            stamped_at,
        }
    }

    pub fn updated_at(self) -> Option<EpochMillis> {
        self.updated_at
    }

    pub fn stamped_at(self) -> Option<EpochMillis> {
        self.stamped_at
    }

    pub fn latest(self) -> Option<EpochMillis> {
        self.updated_at.or(self.stamped_at)
    }
}

// How much of a roadmap has come to the phone: all of it, by a pull that ended; or what it holds, of a roadmap made here or of another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    Whole,
    MadeHere,
    Partial,
}

// The records the phone holds of one roadmap: its own in the person's list, those of its steps, and those its owner set over them.
pub struct HeldRecords<'r> {
    pub listed: Option<DrawnRecord<'r>>,
    pub steps: Vec<DrawnRecord<'r>>,
    pub overlay: Vec<DrawnRecord<'r>>,
    pub arrival: Arrival,
}

impl HeldRecords<'_> {
    // A roadmap is whole on a phone that holds records of it and that made it, or that has yet to hear of it from a server.
    pub fn is_read(&self) -> bool {
        let received = self.steps.iter().chain(&self.overlay).any(|held| held.receipt().is_some());

        match self.arrival {
            Arrival::Whole => true,
            Arrival::MadeHere => !self.steps.is_empty(),
            Arrival::Partial => !self.steps.is_empty() && !received,
        }
    }

    pub fn dates(&self) -> RoadmapDates {
        let held = || self.listed.iter().chain(&self.steps).chain(&self.overlay);
        let updated_at = held().filter_map(DrawnRecord::receipt).map(Receipt::last).max();
        let stamped_at = held().filter_map(DrawnRecord::stamped_at).max();

        RoadmapDates::new(updated_at, stamped_at)
    }

    pub fn roadmap(&self, tree: TreeId) -> Result<Roadmap, Unreadable> {
        let metas = HeldRecords::of_type(&self.steps, DrawnRecord::META);
        let steps = HeldRecords::of_type(&self.steps, DrawnRecord::STEP);
        let edges = HeldRecords::of_type(&self.steps, DrawnRecord::EDGE);
        let kinds = HeldRecords::of_type(&self.steps, DrawnRecord::KIND);
        let marks = HeldRecords::of_type(&self.overlay, DrawnRecord::MARK);
        let pointers = HeldRecords::of_type(&self.overlay, DrawnRecord::POINTER);

        let meta: Option<Meta> = metas.map(DrawnRecord::meta).next().transpose()?;
        let roadmap = Roadmap::new(
            tree,
            meta,
            steps.map(DrawnRecord::step).collect::<Result<_, _>>()?,
            edges.map(DrawnRecord::edge).collect::<Result<_, _>>()?,
            kinds.map(DrawnRecord::kind).collect::<Result<_, _>>()?,
            marks.map(DrawnRecord::mark).collect::<Result<_, _>>()?,
            pointers.filter_map(|held| held.pointer().transpose()).collect::<Result<_, _>>()?,
        )?;

        Ok(roadmap)
    }

    fn of_type<'h, 'r>(
        records: &'h [DrawnRecord<'r>],
        type_name: &'static str,
    ) -> impl Iterator<Item = &'h DrawnRecord<'r>> {
        records.iter().filter(move |held| held.type_name() == type_name)
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::records::{Life, Parent};
    use product_roadmap::time::RecordStamp;
    use serde_json::{Value, json};
    use sync_core::declarations::registry::Registry;
    use sync_core::id::RecordId;
    use sync_core::json::Json;
    use sync_core::record::Record;
    use sync_replica::model::references::RecordName;

    use super::*;

    // A record of a case, before it is drawn: its name, itself, and whether a write that waits changes it.
    struct CaseRecord {
        name: RecordName,
        record: Record,
        receipt: Option<Receipt>,
        is_queued: bool,
    }

    impl CaseRecord {
        fn new(registry: &Registry, row: &Value, queued: &[Value]) -> CaseRecord {
            let type_name = row["t"].as_str().unwrap();
            let id = Json::parse(row["id"].to_string().as_bytes()).unwrap();
            let json = Json::parse(row.to_string().as_bytes()).unwrap();
            let time = |member: &str| row[member].as_u64().map(EpochMillis::new);

            CaseRecord {
                name: RecordName::new(type_name, RecordId::new(&id).unwrap()),
                record: Record::decode(registry.type_decl(type_name).unwrap(), &json).unwrap(),
                receipt: time("rc").zip(time("ru")).map(|(rc, ru)| Receipt::new(rc, ru)),
                is_queued: queued
                    .iter()
                    .any(|name| name["t"] == row["t"] && name["id"] == row["id"]),
            }
        }

        fn drawn(&self) -> DrawnRecord<'_> {
            DrawnRecord::new(&self.name, &self.record)
                .with_receipt(self.receipt)
                .with_queued(self.is_queued)
        }
    }

    fn stamp(stamp: &RecordStamp) -> Option<String> {
        stamp.minted().map(|_| stamp.text())
    }

    fn millis(at: Option<EpochMillis>) -> Option<u64> {
        at.map(EpochMillis::millis)
    }

    fn place(parent: Option<&Parent>) -> Value {
        parent.map_or(
            Value::Null,
            |parent| json!({ "tree": parent.tree().text(), "step": parent.step().as_str() }),
        )
    }

    fn answer(held: &HeldRecords<'_>, id: TreeId) -> Value {
        let roadmap = held.roadmap(id).unwrap();
        let listed = held.listed.map(|listed| listed.tree().unwrap());
        let parent = match &listed {
            Some(listed) => listed.parent(),
            None => roadmap.meta().and_then(Meta::parent),
        };

        let meta = roadmap.meta().map(|meta| {
            json!({
                "title": meta.title(),
                "guide": meta.guide(),
                "guideInherited": meta.guide_inherited(),
                "root": meta.root().unwrap_or(id).text(),
                "depth": meta.depth(),
                "visibility": meta.visibility().name(),
                "reach": meta.reach().name(),
                "forkedFrom": meta.forked_from().map(TreeId::text),
            })
        });
        let nodes = roadmap.steps().iter().map(|step| json!({
            "id": step.id().as_str(),
            "present": step.present(),
            "born": stamp(step.born()),
            "rc": millis(step.recorded_at()),
            "label": step.label(),
            "icon": step.icon(),
            "color": step.color().name(),
            "ord": step.ord().map_or("", |ord| ord.as_str()),
            "status": step.status().map_or("none", |status| status.name()),
            "description": step.description(),
            "links": step.links().iter().map(|link| json!({ "url": link.url(), "label": link.label() })).collect::<Vec<Value>>(),
            "branch": step.branch().map(|branch| branch.tree().text()),
            "branchStamp": step.branch().and_then(|branch| stamp(branch.set_at())),
        }));
        let edges = roadmap.edges().iter().map(|edge| {
            json!({
                "from": edge.from().as_str(), "to": edge.to().as_str(), "present": edge.present(),
            })
        });
        let kinds = roadmap.kinds().iter().map(|kind| {
            json!({
                "id": kind.id().as_str(),
                "present": kind.present(),
                "born": stamp(kind.born()),
                "hue": kind.hue().name(),
                "label": kind.label(),
                "description": kind.description(),
                "ord": kind.ord().map_or("", |ord| ord.as_str()),
            })
        });
        let marks = roadmap.marks().into_iter().map(|mark| {
            json!({
                "node": mark.step().as_str(),
                "status": mark.status().name(),
                "outOfOrder": mark.out_of_order(),
                "stamp": stamp(mark.stamp()),
                "recordedAt": millis(mark.recorded_at()),
                "deviceAt": millis(mark.device_at()),
            })
        });
        let pointers = roadmap.pointers().into_iter().map(|pointer| {
            json!({
                "node": pointer.step().as_str(),
                "present": pointer.present(),
                "opens": pointer.opens().text(),
                "setAt": stamp(pointer.set_at()),
            })
        });

        json!({
            "id": id.text(),
            "present": listed.as_ref().is_none_or(Life::present),
            "read": if held.is_read() { "loaded" } else { "unread" },
            "own": listed.is_some(),
            "updatedAt": millis(held.dates().updated_at()),
            "stampedAt": millis(held.dates().stamped_at()),
            "parent": place(parent),
            "meta": meta,
            "nodes": nodes.collect::<Vec<Value>>(),
            "edges": edges.collect::<Vec<Value>>(),
            "kinds": kinds.collect::<Vec<Value>>(),
            "marks": marks.collect::<Vec<Value>>(),
            "pointers": pointers.collect::<Vec<Value>>(),
        })
    }

    #[test]
    fn a_roadmap_is_read_from_its_records_as_the_shared_cases_say() {
        let registry = include_str!("../../../../api-contract/roadmap/sync/roadmap.registry.json");
        let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
        let cases = include_str!("../../../../api-contract/roadmap/domain/replica.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

        let mut answered = 0;
        for case in cases.iter().filter(|case| case["input"]["operation"] == "roadmap") {
            answered += 1;
            let input = &case["input"];
            let queued = input["overlay"]["queued"].as_array().cloned().unwrap_or_default();
            let records = |rows: &Value| -> Vec<CaseRecord> {
                let rows = rows.as_array().into_iter().flatten();
                rows.map(|row| CaseRecord::new(&registry, row, &queued)).collect()
            };
            let listed = Value::from_iter(Some(input["listed"].clone()).filter(Value::is_object));
            let listed = records(&listed);
            let steps = records(&input["tree"]);
            let overlay = records(&input["overlay"]["drawn"]);

            let arrival = match (&input["read"], &input["made"]) {
                (Value::Bool(true), _) => Arrival::Whole,
                (_, Value::Bool(true)) => Arrival::MadeHere,
                (_, _) => Arrival::Partial,
            };
            let held = HeldRecords {
                listed: listed.first().map(CaseRecord::drawn),
                steps: steps.iter().map(CaseRecord::drawn).collect(),
                overlay: overlay.iter().map(CaseRecord::drawn).collect(),
                arrival,
            };

            // The phone keeps no last receipt of a single step, which only the roadmap's own date is made of.
            let mut expected = case["expect"].clone();
            for node in expected["nodes"].as_array_mut().unwrap() {
                node.as_object_mut().unwrap().remove("ru");
            }
            // Marks and pointers are kept by their step, and the cases list them as they came.
            let by_step = |rows: &mut Value| {
                rows.as_array_mut().unwrap().sort_by_key(|row| row["node"].to_string());
            };
            by_step(&mut expected["marks"]);
            by_step(&mut expected["pointers"]);

            let id = TreeId::new(input["id"].as_str().unwrap()).unwrap();
            assert_eq!(answer(&held, id), expected, "{}", case["name"]);
        }
        assert_eq!(answered, 10);
    }
}
