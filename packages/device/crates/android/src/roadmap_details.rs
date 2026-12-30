use std::sync::Arc;

use device_app::roadmap_details::TypedKind;
use device_roadmap::acts::recolor_kind::Wearers;
use device_roadmap::details::{GuideAbove, RoadmapDetails};
use device_roadmap::export::ExportedRoadmap;
use device_roadmap::open::LegendRow;
use device_roadmap::step::draft::Typed;
use product_roadmap::ids::{FolderId, KindId};
use product_roadmap::records::Hue;

use crate::device::Device;
use crate::roadmap::{HeldRoadmap, RoadmapAnswerOut, RoadmapHue};
use crate::roadmap_folders::RoadmapFolderOut;
use crate::roadmap_step::TypedWordsIo;
use crate::turn::FailureOut;

#[uniffi::export]
impl Device {
    // An empty guide is none. What was written elsewhere since it was typed over is joined to it.
    pub fn write_guide(&self, roadmap: Arc<HeldRoadmap>, typed: TypedWordsIo) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.write_guide", || {
            Some(self.0.write_guide(roadmap.held(), Typed::from(typed)))
        })
    }

    // The steps that wear the hue already are of the new kind.
    pub fn create_kind(
        &self,
        roadmap: Arc<HeldRoadmap>,
        hue: RoadmapHue,
        words: TypedKindIn,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.create_kind", || {
            Some(self.0.create_kind(roadmap.held(), Hue::from(hue), TypedKind::from(words)))
        })
    }

    pub fn change_kind(
        &self,
        roadmap: Arc<HeldRoadmap>,
        kind: String,
        words: TypedKindIn,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.change_kind", || {
            let kind = KindId::new(&kind).ok()?;

            Some(self.0.change_kind(roadmap.held(), kind, TypedKind::from(words)))
        })
    }

    // Words for a hue that no kind had claimed as it was shown. They make a kind of it, or go to the one that has it by now.
    pub fn name_hue(
        &self,
        roadmap: Arc<HeldRoadmap>,
        hue: RoadmapHue,
        words: TypedKindIn,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.name_hue", || {
            Some(self.0.name_hue(roadmap.held(), Hue::from(hue), TypedKind::from(words)))
        })
    }

    // The kind with every step of it, or whatever wears a hue.
    pub fn recolor_kind(
        &self,
        roadmap: Arc<HeldRoadmap>,
        wearers: KindWearersIn,
        hue: RoadmapHue,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.recolor_kind", || {
            let wearers = match wearers {
                KindWearersIn::Kind { id } => Wearers::Kind(KindId::new(&id).ok()?),
                KindWearersIn::Hue { hue } => Wearers::Hue(Hue::from(hue)),
            };

            Some(self.0.recolor_kind(roadmap.held(), wearers, Hue::from(hue)))
        })
    }

    pub fn delete_kind(&self, roadmap: Arc<HeldRoadmap>, kind: String) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.delete_kind", || {
            let kind = KindId::new(&kind).ok()?;

            Some(self.0.delete_kind(roadmap.held(), kind))
        })
    }
}

#[uniffi::export]
impl HeldRoadmap {
    // None where the roadmap was not read.
    pub fn details(&self) -> Result<Option<RoadmapDetailsOut>, FailureOut> {
        FailureOut::or_read("roadmap.details", || {
            self.held().shown().details().as_ref().map(RoadmapDetailsOut::from)
        })
    }

    // The whole roadmap as a file, under the name it is shown by. It takes time with its steps, so it is not asked where frames are drawn.
    pub fn exported(&self, shown_name: String) -> Result<Option<RoadmapFileOut>, FailureOut> {
        FailureOut::or_read("roadmap.export", || {
            self.held().shown().exported(&shown_name).as_ref().map(RoadmapFileOut::from)
        })
    }
}

// A kind's words as its fields were left. What was not touched is none.
#[derive(uniffi::Record)]
#[uniffi(name = "TypedKind")]
pub struct TypedKindIn {
    pub name: Option<String>,
    pub description: Option<String>,
}

impl From<TypedKindIn> for TypedKind {
    fn from(words: TypedKindIn) -> Self {
        TypedKind::new(words.name, words.description)
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "KindWearers")]
pub enum KindWearersIn {
    Kind { id: String },
    Hue { hue: RoadmapHue },
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapDetails")]
pub struct RoadmapDetailsOut {
    // It is named as the step is that owns it, and goes with it.
    pub is_owned_by_step: bool,
    pub guide: String,
    // The nearest first.
    pub guides_above: Vec<GuideAboveOut>,
    pub kinds: Vec<RoadmapKindOut>,
    // What one more kind would wear, or none where there is no room for it.
    pub next_hue: Option<RoadmapHue>,
    // Those it can be moved to, by name. None of one that a step owns.
    pub folders: Vec<RoadmapFolderOut>,
    // The one it is in, or none.
    pub folder: Option<String>,
}

impl From<&RoadmapDetails> for RoadmapDetailsOut {
    fn from(details: &RoadmapDetails) -> Self {
        RoadmapDetailsOut {
            is_owned_by_step: details.is_owned_by_step(),
            guide: details.guide().to_owned(),
            guides_above: details.guides_above().iter().map(GuideAboveOut::from).collect(),
            kinds: details.kinds().iter().map(RoadmapKindOut::from).collect(),
            next_hue: details.next_hue().map(RoadmapHue::from),
            folders: details.folders().iter().map(RoadmapFolderOut::from).collect(),
            folder: details.folder().map(FolderId::text),
        }
    }
}

// The guide of a roadmap above, by that roadmap's name.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "GuideAbove")]
pub struct GuideAboveOut {
    pub title: String,
    pub text: String,
}

impl From<&GuideAbove> for GuideAboveOut {
    fn from(guide: &GuideAbove) -> Self {
        GuideAboveOut {
            title: guide.title().to_owned(),
            text: guide.text().to_owned(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapKind")]
pub struct RoadmapKindOut {
    // None of a hue that steps wear and no kind has claimed.
    pub id: Option<String>,
    pub hue: RoadmapHue,
    pub name: String,
    pub description: String,
    pub steps: u32,
    pub is_removable: bool,
}

impl From<&LegendRow> for RoadmapKindOut {
    fn from(row: &LegendRow) -> Self {
        RoadmapKindOut {
            id: row.kind().map(|kind| kind.as_str().to_owned()),
            hue: RoadmapHue::from(row.hue()),
            name: row.label().to_owned(),
            description: row.description().to_owned(),
            steps: row.steps() as u32,
            is_removable: row.is_removable(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapFile")]
pub struct RoadmapFileOut {
    pub name: String,
    pub text: String,
}

impl From<&ExportedRoadmap> for RoadmapFileOut {
    fn from(file: &ExportedRoadmap) -> Self {
        RoadmapFileOut {
            name: file.file_name().to_owned(),
            text: file.text().to_owned(),
        }
    }
}
