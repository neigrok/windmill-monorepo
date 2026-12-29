use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Hue, Link};

// A step that is still to be made, with what was chosen of its places so far: its kind, the steps on both of its sides, the roadmap it opens and its links.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewStep {
    id: StepId,
    hue: Hue,
    requires: Vec<StepId>,
    opens: Vec<StepId>,
    roadmap: Option<TreeId>,
    links: Vec<Link>,
}

impl NewStep {
    // As on the iPhone, whose form begins with it.
    pub const HUE: Hue = Hue::Sky;

    pub fn new(id: StepId) -> NewStep {
        NewStep {
            id,
            hue: NewStep::HUE,
            requires: Vec::new(),
            opens: Vec::new(),
            roadmap: None,
            links: Vec::new(),
        }
    }

    pub fn with_hue(self, hue: Hue) -> NewStep {
        NewStep { hue, ..self }
    }

    pub fn with_requires(self, requires: Vec<StepId>) -> NewStep {
        NewStep { requires, ..self }
    }

    pub fn with_opens(self, opens: Vec<StepId>) -> NewStep {
        NewStep { opens, ..self }
    }

    pub fn with_roadmap(self, roadmap: Option<TreeId>) -> NewStep {
        NewStep { roadmap, ..self }
    }

    pub fn with_links(self, links: Vec<Link>) -> NewStep {
        NewStep { links, ..self }
    }

    pub fn id(&self) -> &StepId {
        &self.id
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }

    pub fn requires(&self) -> &[StepId] {
        &self.requires
    }

    pub fn opens(&self) -> &[StepId] {
        &self.opens
    }

    pub fn roadmap(&self) -> Option<TreeId> {
        self.roadmap
    }

    pub fn links(&self) -> &[Link] {
        &self.links
    }
}
