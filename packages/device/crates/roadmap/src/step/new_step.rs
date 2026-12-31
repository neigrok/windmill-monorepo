use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Hue, Life, Link};
use product_roadmap::roadmap::Roadmap;
use sync_core::json::{Json, ObjectBuilder};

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

    // Whether the person has chosen nothing of it. The steps before it are no choice of theirs: the menu of the first of them began it.
    pub fn is_blank(&self) -> bool {
        self.hue == NewStep::HUE
            && self.opens.is_empty()
            && self.roadmap.is_none()
            && self.links.is_empty()
    }

    // Beside the steps that stand, as the roadmap holds them now.
    pub fn standing_in(mut self, roadmap: &Roadmap) -> NewStep {
        let stands = |step: &StepId| roadmap.step(step).is_some_and(Life::present);
        self.requires.retain(stands);
        self.opens.retain(stands);
        self
    }

    // What of its row can be read: it is the phone's own, and nothing is refused for its sake.
    pub fn from_row(id: StepId, row: &Json) -> NewStep {
        let text = |member: &str| row.get(member).and_then(Json::as_str);
        let steps = |member: &str| {
            let steps = row.get(member).and_then(Json::as_array).unwrap_or_default().iter();
            steps.filter_map(|step| StepId::new(step.as_str()?).ok()).collect()
        };
        let hue = Hue::palette().into_iter().find(|hue| Some(hue.name()) == text("hue"));
        let links = row.get("links").and_then(Json::as_array).unwrap_or_default().iter();
        let links = links.filter_map(|link| {
            let text = |member: &str| Some(link.get(member)?.as_str()?.to_owned());
            Some(Link::new(text("url")?, text("label")?))
        });

        NewStep {
            id,
            hue: hue.unwrap_or(NewStep::HUE),
            requires: steps("requires"),
            opens: steps("opens"),
            roadmap: text("roadmap").and_then(|roadmap| TreeId::new(roadmap).ok()),
            links: links.collect(),
        }
    }

    pub fn row(&self) -> Json {
        let steps = |steps: &[StepId]| {
            let steps = steps.iter().map(|step| Json::String(step.as_str().into()));
            Json::Array(steps.collect())
        };
        let links = self.links.iter().map(|link| {
            ObjectBuilder::new().str("url", link.url()).str("label", link.label()).object()
        });

        let row = ObjectBuilder::new()
            .str("hue", self.hue.name())
            .json("requires", steps(&self.requires))
            .json("opens", steps(&self.opens))
            .json("links", Json::Array(links.collect()));
        match self.roadmap {
            Some(roadmap) => row.str("roadmap", &roadmap.text()).object(),
            None => row.object(),
        }
    }
}
