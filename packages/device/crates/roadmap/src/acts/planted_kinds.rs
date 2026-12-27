use std::collections::BTreeSet;

use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::errors::Capacity;
use product_roadmap::ids::{FracKey, KindId};
use product_roadmap::records::{Hue, Kind};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::values::{KindDescription, KindLabel};
use product_roadmap::written_plan::kinds::PlanKind;
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::drawn::DrawnRecord;
use crate::errors::{ActError, Refusal};

// Kinds brought to a roadmap after its own, no two of one hue.
pub struct PlantedKinds(Vec<RecordWrite>);

impl PlantedKinds {
    pub fn new(kinds: &[(PlanKind, KindId)], roadmap: &Roadmap) -> Result<PlantedKinds, ActError> {
        let held = roadmap.present_kinds();
        let room = roadmap.refuse_growth(Capacity::Kinds, held.len() + kinds.len());
        room.map_err(|_| Refusal::Full(Capacity::Kinds))?;

        let mut worn: BTreeSet<Hue> = held.into_iter().map(Kind::hue).collect();
        let mut last_ord = roadmap.last_kind_ord().cloned();
        let mut writes = Vec::with_capacity(kinds.len());
        for (place, (kind, id)) in kinds.iter().enumerate() {
            let hue = kind.hue();
            if !worn.insert(hue) {
                return Err(Refusal::HueWorn { place, hue }.into());
            }
            let broken = |error| Refusal::Kind { place, error };
            let label = KindLabel::new(kind.label()).map_err(broken)?;
            let description = KindDescription::new(kind.description()).map_err(broken)?;
            let ord = FracKey::after(last_ord.as_ref());

            let text = |text: &str| Json::String(text.into());
            let made = RecordWrite::create(DrawnRecord::KIND, RecordId::named(id.as_str()))
                .with_value("hue", text(hue.name()))
                .with_value("label", text(label.as_str()))
                .with_value("description", text(description.as_str()))
                .with_value("ord", text(ord.as_str()));
            writes.push(made);
            last_ord = Some(ord);
        }
        Ok(PlantedKinds(writes))
    }

    pub fn written(self, begun: Draft) -> Draft {
        self.0.into_iter().fold(begun, Draft::with)
    }
}
