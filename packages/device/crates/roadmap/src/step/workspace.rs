use std::collections::BTreeMap;

use product_roadmap::ids::StepId;
use sync_core::id::RecordId;

use crate::drawn::DrawnRecord;
use crate::errors::Unreadable;
use crate::losses::Beside;

// The id of a subtask, or of a link of a person's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemId(Box<str>);

impl ItemId {
    pub fn new(id: &str) -> ItemId {
        ItemId(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn record(&self) -> RecordId {
        RecordId::named(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subtask {
    id: ItemId,
    label: String,
    is_done: bool,
}

impl Subtask {
    pub fn new(id: ItemId, label: String, is_done: bool) -> Subtask {
        Subtask { id, label, is_done }
    }

    pub fn id(&self) -> &ItemId {
        &self.id
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn is_done(&self) -> bool {
        self.is_done
    }
}

// A link that a person keeps beside a step, apart from those the step itself carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnLink {
    id: ItemId,
    url: String,
    title: String,
}

impl OwnLink {
    pub fn new(id: ItemId, url: String, title: String) -> OwnLink {
        OwnLink { id, url, title }
    }

    pub fn id(&self) -> &ItemId {
        &self.id
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn title(&self) -> &str {
        &self.title
    }
}

// What a person keeps beside one step, in the order they made it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Workspace {
    note: String,
    subtasks: Vec<Subtask>,
    links: Vec<OwnLink>,
}

impl Workspace {
    // Empty where there is none.
    pub fn note(&self) -> &str {
        &self.note
    }

    pub fn subtasks(&self) -> &[Subtask] {
        &self.subtasks
    }

    pub fn links(&self) -> &[OwnLink] {
        &self.links
    }

    pub fn subtask(&self, id: &ItemId) -> Option<&Subtask> {
        self.subtasks.iter().find(|subtask| subtask.id() == id)
    }

    pub fn link(&self, id: &ItemId) -> Option<&OwnLink> {
        self.links.iter().find(|link| link.id() == id)
    }
}

// What a person keeps beside every step of one roadmap. All subtasks stand in one list and all links in another, which keep each step's own in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Workspaces {
    by_step: BTreeMap<StepId, Workspace>,
    last_subtask: Option<ItemId>,
    last_link: Option<ItemId>,
}

impl Workspaces {
    // As many as the server takes of one roadmap.
    pub const MAX_SUBTASKS: usize = 20000;
    const NONE: &Workspace = &Workspace {
        note: String::new(),
        subtasks: Vec::new(),
        links: Vec::new(),
    };

    pub fn new(overlay: &[DrawnRecord<'_>]) -> Result<Workspaces, Unreadable> {
        let mut workspaces = Workspaces::default();

        for (step, subtask) in Workspaces::listed(overlay, DrawnRecord::SUBTASK)? {
            let subtask = subtask.subtask()?;
            workspaces.last_subtask = Some(subtask.id().clone());
            workspaces.by_step.entry(step).or_default().subtasks.push(subtask);
        }
        for (step, link) in Workspaces::listed(overlay, DrawnRecord::OWN_LINK)? {
            let link = link.own_link()?;
            workspaces.last_link = Some(link.id().clone());
            workspaces.by_step.entry(step).or_default().links.push(link);
        }
        for drawn in overlay.iter().filter(|held| held.type_name() == DrawnRecord::NOTE) {
            if let Some(step) = drawn.beside(DrawnRecord::NOTE)? {
                workspaces.by_step.entry(step).or_default().note = drawn.note().to_owned();
            }
        }

        Ok(workspaces)
    }

    pub fn step(&self, step: &StepId) -> &Workspace {
        self.by_step.get(step).unwrap_or(Workspaces::NONE)
    }

    pub fn beside(&self, steps: &[StepId]) -> Beside {
        let kept = steps.iter().map(|step| self.step(step));

        kept.fold(Beside::default(), |beside, kept| Beside {
            notes: beside.notes + usize::from(!kept.note.is_empty()),
            subtasks: beside.subtasks + kept.subtasks.len(),
            links: beside.links + kept.links.len(),
        })
    }

    pub fn subtask(&self, id: &ItemId) -> Option<&Subtask> {
        self.by_step.values().find_map(|workspace| workspace.subtask(id))
    }

    pub fn link(&self, id: &ItemId) -> Option<&OwnLink> {
        self.by_step.values().find_map(|workspace| workspace.link(id))
    }

    // Every one of the roadmap, those of deleted steps too.
    pub fn subtasks(&self) -> usize {
        self.by_step.values().map(|workspace| workspace.subtasks.len()).sum()
    }

    // The bottom of each list, under which the next one goes.
    pub fn last_subtask(&self) -> Option<&ItemId> {
        self.last_subtask.as_ref()
    }

    pub fn last_link(&self) -> Option<&ItemId> {
        self.last_link.as_ref()
    }

    // Those of one list that are there, in its order, each with its step.
    fn listed<'v>(
        overlay: &[DrawnRecord<'v>],
        type_name: &'static str,
    ) -> Result<Vec<(StepId, DrawnRecord<'v>)>, Unreadable> {
        let mut listed = Vec::new();
        for drawn in overlay.iter().filter(|held| held.type_name() == type_name) {
            if let Some(step) = drawn.beside(type_name)? {
                let ord = drawn.ord(type_name)?.unwrap_or_default();
                listed.push((ord, drawn.id(type_name)?, step, *drawn));
            }
        }
        order::sort_by(&mut listed, |one, other| {
            (one.0, &one.1).cmp(&(other.0, &other.1))
        });

        Ok(listed.into_iter().map(|(_, _, step, drawn)| (step, drawn)).collect())
    }
}
