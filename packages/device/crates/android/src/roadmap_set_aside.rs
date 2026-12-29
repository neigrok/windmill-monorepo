use std::sync::Arc;

use device_roadmap::set_aside::changes::{AsideChange, AsideGroup, Deed, Reason};

use crate::device::Device;
use crate::roadmap::{HeldRoadmaps, RoadmapAnswerOut};
use crate::turn::FailureOut;

// What a person wrote that none of their roadmaps holds.
#[uniffi::export]
impl HeldRoadmaps {
    pub fn set_aside(&self) -> Result<Vec<AsideGroupOut>, FailureOut> {
        FailureOut::or_read("roadmap.set_aside", || {
            let set_aside = self.held().shown().set_aside();
            set_aside.groups().iter().map(AsideGroupOut::from).collect()
        })
    }
}

#[uniffi::export]
impl Device {
    // Lets go of the changes named, as this list shows them.
    pub fn discard_set_aside(
        &self,
        roadmaps: Arc<HeldRoadmaps>,
        changes: Vec<String>,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.discard_set_aside", || {
            Some(self.0.discard_set_aside(roadmaps.held(), &changes))
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "AsideGroup")]
pub struct AsideGroupOut {
    // None of a roadmap that was not read since the app started. One without a name has an empty one.
    pub roadmap: Option<String>,
    pub reason: AsideReason,
    pub changes: Vec<AsideChangeOut>,
}

impl From<&AsideGroup> for AsideGroupOut {
    fn from(group: &AsideGroup) -> Self {
        AsideGroupOut {
            roadmap: group.roadmap().map(str::to_owned),
            reason: group.reason().into(),
            changes: group.changes().iter().map(AsideChangeOut::from).collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "AsideChange")]
pub struct AsideChangeOut {
    pub id: String,
    pub title: String,
    pub deed: AsideDeed,
    pub words: String,
}

impl From<&AsideChange> for AsideChangeOut {
    fn from(change: &AsideChange) -> Self {
        AsideChangeOut {
            id: change.id(),
            title: change.title().to_owned(),
            deed: change.deed().into(),
            words: change.words().to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum AsideReason {
    RoadmapDeleted,
    RoadmapFull,
    AccessEnded,
    NoteTooLong,
    StepDeleted,
}

impl From<Reason> for AsideReason {
    fn from(reason: Reason) -> Self {
        match reason {
            Reason::RoadmapDeleted => AsideReason::RoadmapDeleted,
            Reason::RoadmapFull => AsideReason::RoadmapFull,
            Reason::AccessEnded => AsideReason::AccessEnded,
            Reason::NoteTooLong => AsideReason::NoteTooLong,
            Reason::StepDeleted => AsideReason::StepDeleted,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum AsideDeed {
    NewStep,
    StepEdited,
    NewKind,
    KindEdited,
    RoadmapRenamed,
    GuideEdited,
    NewSubtask,
    SubtaskEdited,
    NewLink,
    LinkEdited,
    NoteEdited,
}

impl From<Deed> for AsideDeed {
    fn from(deed: Deed) -> Self {
        match deed {
            Deed::NewStep => AsideDeed::NewStep,
            Deed::StepEdited => AsideDeed::StepEdited,
            Deed::NewKind => AsideDeed::NewKind,
            Deed::KindEdited => AsideDeed::KindEdited,
            Deed::RoadmapRenamed => AsideDeed::RoadmapRenamed,
            Deed::GuideEdited => AsideDeed::GuideEdited,
            Deed::NewSubtask => AsideDeed::NewSubtask,
            Deed::SubtaskEdited => AsideDeed::SubtaskEdited,
            Deed::NewLink => AsideDeed::NewLink,
            Deed::LinkEdited => AsideDeed::LinkEdited,
            Deed::NoteEdited => AsideDeed::NoteEdited,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reason_and_each_deed_keeps_its_name() {
        let reasons = [
            Reason::RoadmapDeleted,
            Reason::RoadmapFull,
            Reason::AccessEnded,
            Reason::NoteTooLong,
            Reason::StepDeleted,
        ];
        assert_eq!(
            reasons.map(|reason| format!("{:?}", AsideReason::from(reason))),
            reasons.map(|reason| format!("{reason:?}"))
        );

        let deeds = [
            Deed::NewStep,
            Deed::StepEdited,
            Deed::NewKind,
            Deed::KindEdited,
            Deed::RoadmapRenamed,
            Deed::GuideEdited,
            Deed::NewSubtask,
            Deed::SubtaskEdited,
            Deed::NewLink,
            Deed::LinkEdited,
            Deed::NoteEdited,
        ];
        assert_eq!(
            deeds.map(|deed| format!("{:?}", AsideDeed::from(deed))),
            deeds.map(|deed| format!("{deed:?}"))
        );
    }
}
