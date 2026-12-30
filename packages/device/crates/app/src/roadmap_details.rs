use device_kit::acts::Held;
use device_roadmap::acts::change_kind::ChangeKind;
use device_roadmap::acts::create_kind::CreateKind;
use device_roadmap::acts::delete_kind::DeleteKind;
use device_roadmap::acts::name_hue::NameHue;
use device_roadmap::acts::recolor_kind::{RecolorKind, Wearers};
use device_roadmap::acts::write_guide::WriteGuide;
use device_roadmap::errors::Refusal;
use device_roadmap::held_kind::KindWords;
use device_roadmap::open::OpenRoadmap;
use device_roadmap::step::draft::Typed;
use product_roadmap::errors::TextError;
use product_roadmap::ids::KindId;
use product_roadmap::records::Hue;

use crate::device::Device;
use crate::report::CallName;
use crate::turn::Answer;

// A kind's words as a person left its fields. What they did not touch is none.
#[derive(Clone, Debug, Default)]
pub struct TypedKind {
    name: Option<String>,
    description: Option<String>,
}

impl TypedKind {
    pub fn new(name: Option<String>, description: Option<String>) -> TypedKind {
        TypedKind { name, description }
    }

    fn words(self) -> Result<KindWords, Refusal> {
        let refused = |error: TextError| Refusal::Kind { place: 0, error };
        let mut words = KindWords::default();
        if let Some(name) = self.name {
            words = words.with_label(name.trim()).map_err(refused)?;
        }
        if let Some(description) = self.description {
            words = words.with_description(description.trim()).map_err(refused)?;
        }

        Ok(words)
    }
}

// What a person says of a roadmap beside its steps: its guide, and its kinds.
impl Device {
    pub fn write_guide(&self, open: &Held<OpenRoadmap>, typed: Typed) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.write_guide"),
            self.roadmap_plan(open),
            || Ok(WriteGuide::new(open.shown().tree(), typed)),
        )
    }

    pub fn create_kind(
        &self,
        open: &Held<OpenRoadmap>,
        hue: Hue,
        typed: TypedKind,
    ) -> Answer<Refusal, KindId> {
        self.roadmap.act(
            CallName::new("roadmap.create_kind"),
            self.roadmap_plan(open),
            || Ok(CreateKind::new(open.shown().tree(), hue, typed.words()?)),
        )
    }

    pub fn name_hue(
        &self,
        open: &Held<OpenRoadmap>,
        hue: Hue,
        typed: TypedKind,
    ) -> Answer<Refusal, KindId> {
        self.roadmap.act(
            CallName::new("roadmap.name_hue"),
            self.roadmap_plan(open),
            || Ok(NameHue::new(open.shown().tree(), hue, typed.words()?)),
        )
    }

    pub fn change_kind(
        &self,
        open: &Held<OpenRoadmap>,
        kind: KindId,
        typed: TypedKind,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.change_kind"),
            self.roadmap_plan(open),
            || Ok(ChangeKind::new(open.shown().tree(), kind, typed.words()?)),
        )
    }

    pub fn recolor_kind(
        &self,
        open: &Held<OpenRoadmap>,
        wearers: Wearers,
        hue: Hue,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.recolor_kind"),
            self.roadmap_plan(open),
            || Ok(RecolorKind::new(open.shown().tree(), wearers, hue)),
        )
    }

    pub fn delete_kind(&self, open: &Held<OpenRoadmap>, kind: KindId) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.delete_kind"),
            self.roadmap_plan(open),
            || Ok(DeleteKind::new(open.shown().tree(), kind)),
        )
    }
}
