use std::sync::Arc;

use device_app::turn::Turn;
use device_roadmap::activity::{ActivityDay, DayName, MomentKind, StepMoment};
use product_roadmap::ids::StepId;

use crate::device::Device;
use crate::roadmap::{HeldRoadmap, RoadmapHue};
use crate::turn::TurnOut;

#[uniffi::export]
impl Device {
    // What happened in a roadmap, or to the one step that is named, by the calendar of the zone. It takes time with the steps, so a screen asks once for a roadmap it shows.
    pub fn roadmap_activity(
        &self,
        roadmap: Arc<HeldRoadmap>,
        step: Option<String>,
        zone: String,
    ) -> ActivityReadOut {
        // One that is no step's id is no step's here either.
        let Ok(step) = step.map(|step| StepId::new(&step)).transpose() else {
            return ActivityReadOut {
                days: Some(Vec::new()),
                turn: TurnOut::from(&Turn::default()),
            };
        };
        let (days, turn) = self.0.roadmap_activity(roadmap.held(), step.as_ref(), &zone);

        ActivityReadOut {
            days: days.map(|days| days.iter().map(ActivityDayOut::from).collect()),
            turn: TurnOut::from(&turn),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "ActivityRead")]
pub struct ActivityReadOut {
    // The latest first, and only those on which something happened. None where nobody can say what day it is.
    pub days: Option<Vec<ActivityDayOut>>,
    pub turn: TurnOut,
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ActivityDay")]
pub struct ActivityDayOut {
    pub name: ActivityDayName,
    // The latest first, and so is each of them. A row tells of one moment, or of the many steps that were added together.
    pub rows: Vec<Vec<StepMomentOut>>,
}

impl From<&ActivityDay> for ActivityDayOut {
    fn from(day: &ActivityDay) -> Self {
        let row = |moments: &Vec<StepMoment>| moments.iter().map(StepMomentOut::from).collect();

        ActivityDayOut {
            name: ActivityDayName::from(day.name()),
            rows: day.rows().iter().map(row).collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum ActivityDayName {
    Today,
    Yesterday,
    Earlier,
}

impl From<DayName> for ActivityDayName {
    fn from(name: DayName) -> Self {
        match name {
            DayName::Today => ActivityDayName::Today,
            DayName::Yesterday => ActivityDayName::Yesterday,
            DayName::Earlier => ActivityDayName::Earlier,
        }
    }
}

// A step as it was added, or as it was completed.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "StepMoment")]
pub struct StepMomentOut {
    pub step: String,
    pub name: String,
    pub hue: RoadmapHue,
    pub is_completion: bool,
    pub at_ms: u64,
}

impl From<&StepMoment> for StepMomentOut {
    fn from(moment: &StepMoment) -> Self {
        let row = moment.row();

        StepMomentOut {
            step: row.step().as_str().to_owned(),
            name: row.label().to_owned(),
            hue: RoadmapHue::from(row.hue()),
            is_completion: match moment.kind() {
                MomentKind::Added => false,
                MomentKind::Completed => true,
            },
            at_ms: moment.at().millis(),
        }
    }
}
