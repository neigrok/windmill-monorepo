use std::collections::BTreeSet;
use std::sync::Arc;

use device_roadmap::openable::{OpenableRoadmap, OpenableRoadmaps};
use product_roadmap::ids::TreeId;
use product_roadmap::reads::leads_back::LeadsBack;

use crate::device::Device;
use crate::roadmap::{HeldRoadmap, RoadmapCountsOut};
use crate::turn::{FailureOut, TurnOut};

#[uniffi::export]
impl Device {
    // The person's roadmaps as an outline, for a step of this one to open one of them.
    pub fn openable_roadmaps(&self, roadmap: Arc<HeldRoadmap>) -> OpenableReadOut {
        let (roadmaps, turn) = self.0.openable_roadmaps(roadmap.held());

        OpenableReadOut {
            roadmaps: roadmaps.map(|roadmaps| Arc::new(HeldOpenable(roadmaps))),
            turn: TurnOut::from(&turn),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "OpenableRead")]
pub struct OpenableReadOut {
    // None where the roadmaps could not be read.
    pub roadmaps: Option<Arc<HeldOpenable>>,
    pub turn: TurnOut,
}

// Every roadmap there is, each followed by those under it. It is frozen.
#[derive(uniffi::Object)]
pub struct HeldOpenable(OpenableRoadmaps);

#[uniffi::export]
impl HeldOpenable {
    // Those that no folded one hides, or where words are looked for, those that hold them, each under the ones above it.
    pub fn rows(
        &self,
        words: String,
        unfolded: Vec<String>,
    ) -> Result<Vec<OpenableRowOut>, FailureOut> {
        FailureOut::or_read("roadmap.openable_rows", || {
            let unfolded = unfolded.iter().filter_map(|tree| TreeId::new(tree).ok());
            let unfolded: BTreeSet<TreeId> = unfolded.collect();
            let rows = match words.trim() {
                "" => self.0.unfolded(&unfolded),
                words => self.0.found(words),
            };

            rows.into_iter().map(|row| self.shown(row)).collect()
        })
    }

    // One of them by its id, and none of a roadmap that is not the person's.
    pub fn row(&self, id: String) -> Result<Option<OpenableRowOut>, FailureOut> {
        FailureOut::or_read("roadmap.openable_row", || {
            let tree = TreeId::new(&id).ok()?;

            self.0.row(tree).map(|row| self.shown(row))
        })
    }

    // The roadmaps that one stands under, the top one first.
    pub fn above(&self, id: String) -> Result<Vec<String>, FailureOut> {
        FailureOut::or_read("roadmap.openable_above", || {
            let tree = TreeId::new(&id).ok();
            let row = tree.and_then(|tree| self.0.row(tree));

            row.map(|row| row.above().iter().map(|tree| tree.text()).collect()).unwrap_or_default()
        })
    }
}

impl HeldOpenable {
    fn shown(&self, row: &OpenableRoadmap) -> OpenableRowOut {
        OpenableRowOut {
            id: row.tree().text(),
            is_on_its_way: row.is_on_its_way(),
            title: row.title().map(str::to_owned),
            counts: row.counts().map(RoadmapCountsOut::from),
            depth: row.above().len() as u32,
            holds_others: self.0.holds_others(row.tree()),
            leads_back: row.leads_back().map(LeadsBackOut::from),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "OpenableRow")]
pub struct OpenableRowOut {
    pub id: String,
    pub is_on_its_way: bool,
    // No counts of one that is, and no title unless it is named as a step is.
    pub title: Option<String>,
    pub counts: Option<RoadmapCountsOut>,
    // How many roadmaps it stands under.
    pub depth: u32,
    pub holds_others: bool,
    // Why the step may not open it.
    pub leads_back: Option<LeadsBackOut>,
}

// How a roadmap leads back to the one it would be opened from.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "LeadsBack")]
pub enum LeadsBackOut {
    // It is that very one.
    This,
    // That one stands under it.
    Holds,
    // One of its steps opens that one, or a roadmap that leads there.
    Opens,
}

impl From<LeadsBack> for LeadsBackOut {
    fn from(leads_back: LeadsBack) -> Self {
        match leads_back {
            LeadsBack::This => LeadsBackOut::This,
            LeadsBack::Holds => LeadsBackOut::Holds,
            LeadsBack::Opens => LeadsBackOut::Opens,
        }
    }
}
