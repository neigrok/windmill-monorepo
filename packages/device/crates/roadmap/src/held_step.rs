use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Life, Step};

use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::Refusal;
use crate::landing::LandingNote;

// What the phone holds of a step: the step, deleted or not; that there was one, which somebody else deleted; or nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Holding {
    Drawn(Box<Step>),
    Spent,
    Unknown,
}

// One step of a roadmap as an act finds it, with the phone's note of that roadmap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldStep {
    tree: TreeId,
    id: StepId,
    holding: Holding,
    note: LandingNote,
}

impl HeldStep {
    pub fn new(
        tree: TreeId,
        id: StepId,
        drawn: Option<Step>,
        is_spent: bool,
        note: LandingNote,
    ) -> HeldStep {
        let holding = match (drawn, is_spent) {
            (Some(step), _) => Holding::Drawn(Box::new(step)),
            (None, true) => Holding::Spent,
            (None, false) => Holding::Unknown,
        };

        HeldStep {
            tree,
            id,
            holding,
            note,
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn id(&self) -> &StepId {
        &self.id
    }

    // Its values, a deleted step's too, where the phone holds them.
    pub fn step(&self) -> Option<&Step> {
        match &self.holding {
            Holding::Drawn(step) => Some(step),
            Holding::Spent | Holding::Unknown => None,
        }
    }

    pub fn is_present(&self) -> bool {
        self.step().is_some_and(Life::present)
    }

    // Whether somebody has deleted it, on this phone or elsewhere. One the phone never heard of may be on its way.
    pub fn is_deleted(&self) -> bool {
        match &self.holding {
            Holding::Drawn(step) => !step.present(),
            Holding::Spent => true,
            Holding::Unknown => false,
        }
    }

    // A step deleted anywhere is known still. One the phone never heard of is not there to act on.
    pub fn refuse_unknown(&self) -> Result<(), Refusal> {
        match self.holding {
            Holding::Drawn(_) | Holding::Spent => Ok(()),
            Holding::Unknown => Err(Refusal::Gone(self.id.clone())),
        }
    }

    // A change carries the step's life, so one that was deleted comes back with it, and the phone notes that it did.
    pub fn revival(&self) -> RecordWrite {
        DrawnRecord::revival(&self.id)
    }

    pub fn draft(self, revival: RecordWrite) -> (RoadmapScope, Draft) {
        let scope = RoadmapScope::Tree(self.tree);
        let draft = Draft::new().with(revival);
        if self.is_present() {
            return (scope, draft);
        }

        let note = self.note.with_revived(self.id);
        let draft = draft.with_device_row(&LandingNote::key(self.tree), Some(note.row()));
        (scope, draft)
    }
}
