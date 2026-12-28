use product_roadmap::ids::{KindId, StepId};
use product_roadmap::records::{EdgeKey, Hue, Link, MarkStatus};
use sync_core::json::Json;

use crate::coach::input::CallInput;
use crate::coach::proposals::sent_change::{ChangeOp, SentChange};
use crate::coach::refusal::{CoachRefusal, RefusalCode};

// A step that a change adds, whole or as a part of one it splits.
#[derive(Clone)]
pub struct NewStep {
    id: StepId,
    label: String,
    description: String,
    links: Vec<Link>,
    kind: Option<KindId>,
}

impl NewStep {
    fn new(input: CallInput<'_>) -> Result<NewStep, CoachRefusal> {
        Ok(NewStep {
            id: Change::step(input, "nodeId")?,
            label: input.text("label")?.to_owned(),
            description: input.optional_text("description")?.unwrap_or_default().to_owned(),
            links: Change::links(input)?.unwrap_or_default(),
            kind: input.optional_text("kind")?.map(Change::kind).transpose()?,
        })
    }

    pub fn id(&self) -> &StepId {
        &self.id
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn links(&self) -> &[Link] {
        &self.links
    }

    pub fn kind(&self) -> Option<&KindId> {
        self.kind.as_ref()
    }
}

// One change of a proposal as its record keeps it, each new step and kind under its own id.
#[derive(Clone)]
pub enum Change {
    AddStep {
        step: NewStep,
        prerequisites: Vec<StepId>,
    },
    RemoveStep(StepId),
    Rename {
        step: StepId,
        label: String,
    },
    Describe {
        step: StepId,
        description: Option<String>,
        links: Option<Vec<Link>>,
    },
    SetKind {
        step: StepId,
        kind: KindId,
    },
    Connect(EdgeKey),
    Disconnect(EdgeKey),
    // The step removed folds into the one kept.
    Merge {
        kept: StepId,
        removed: StepId,
        label: Option<String>,
        description: Option<String>,
    },
    Split {
        step: StepId,
        parts: Vec<NewStep>,
    },
    SetProgress {
        step: StepId,
        status: MarkStatus,
    },
    AddKind {
        kind: KindId,
        label: String,
        hue: Hue,
        description: String,
    },
    RenameKind {
        kind: KindId,
        label: String,
    },
    RecolorKind {
        kind: KindId,
        hue: Hue,
    },
}

impl Change {
    // One that a record does not keep as one is refused, so nothing of a broken set is applied.
    pub fn new(record: &Json) -> Result<Change, CoachRefusal> {
        let input = CallInput::new(record);
        let op = SentChange::new(record).op().ok_or(CallInput::malformed())?;
        let step = || Change::step(input, "nodeId");
        let kind = || input.text("kind").and_then(Change::kind);
        let label = || input.text("label").map(str::to_owned);
        let link = || {
            Ok(EdgeKey::new(
                Change::step(input, "prerequisiteId")?,
                step()?,
            ))
        };

        Ok(match op {
            ChangeOp::AddStep => Change::AddStep {
                step: NewStep::new(input)?,
                prerequisites: input
                    .optional_ids("prerequisites")?
                    .unwrap_or_default()
                    .into_iter()
                    .map(Change::step_id)
                    .collect::<Result<Vec<StepId>, CoachRefusal>>()?,
            },
            ChangeOp::RemoveStep => Change::RemoveStep(step()?),
            ChangeOp::Rename => Change::Rename {
                step: step()?,
                label: label()?,
            },
            ChangeOp::Describe => Change::Describe {
                step: step()?,
                description: input.optional_text("description")?.map(str::to_owned),
                links: Change::links(input)?,
            },
            ChangeOp::SetKind => Change::SetKind {
                step: step()?,
                kind: kind()?,
            },
            ChangeOp::Connect => Change::Connect(link()?),
            ChangeOp::Disconnect => Change::Disconnect(link()?),
            ChangeOp::Merge => Change::Merge {
                kept: step()?,
                removed: Change::step(input, "removeId")?,
                label: input.optional_text("label")?.map(str::to_owned),
                description: input.optional_text("description")?.map(str::to_owned),
            },
            ChangeOp::Split => Change::Split {
                step: step()?,
                parts: input
                    .items("parts")?
                    .into_iter()
                    .map(NewStep::new)
                    .collect::<Result<Vec<NewStep>, CoachRefusal>>()?,
            },
            ChangeOp::SetProgress => {
                let named = input.text("status")?;
                let known = [MarkStatus::Unmarked, MarkStatus::Complete].into_iter();
                let status = known.into_iter().find(|status| status.name() == named);
                Change::SetProgress {
                    step: step()?,
                    status: status.ok_or(CallInput::malformed())?,
                }
            }
            ChangeOp::AddKind => Change::AddKind {
                kind: kind()?,
                label: label()?,
                hue: Change::hue(input)?,
                description: input.optional_text("description")?.unwrap_or_default().to_owned(),
            },
            ChangeOp::RenameKind => Change::RenameKind {
                kind: kind()?,
                label: label()?,
            },
            ChangeOp::RecolorKind => Change::RecolorKind {
                kind: kind()?,
                hue: Change::hue(input)?,
            },
        })
    }

    pub fn op(&self) -> ChangeOp {
        match self {
            Change::AddStep { .. } => ChangeOp::AddStep,
            Change::RemoveStep(_) => ChangeOp::RemoveStep,
            Change::Rename { .. } => ChangeOp::Rename,
            Change::Describe { .. } => ChangeOp::Describe,
            Change::SetKind { .. } => ChangeOp::SetKind,
            Change::Connect(_) => ChangeOp::Connect,
            Change::Disconnect(_) => ChangeOp::Disconnect,
            Change::Merge { .. } => ChangeOp::Merge,
            Change::Split { .. } => ChangeOp::Split,
            Change::SetProgress { .. } => ChangeOp::SetProgress,
            Change::AddKind { .. } => ChangeOp::AddKind,
            Change::RenameKind { .. } => ChangeOp::RenameKind,
            Change::RecolorKind { .. } => ChangeOp::RecolorKind,
        }
    }

    // What a refusal of it names.
    pub fn subject(&self) -> &str {
        match self {
            Change::AddStep { step, .. } => step.id.as_str(),
            Change::Connect(link) | Change::Disconnect(link) => link.to().as_str(),
            Change::RemoveStep(step)
            | Change::Rename { step, .. }
            | Change::Describe { step, .. }
            | Change::SetKind { step, .. }
            | Change::Merge { kept: step, .. }
            | Change::Split { step, .. }
            | Change::SetProgress { step, .. } => step.as_str(),
            Change::AddKind { kind, .. }
            | Change::RenameKind { kind, .. }
            | Change::RecolorKind { kind, .. } => kind.as_str(),
        }
    }

    // The steps it is about, in the order of its fields. A new step's own id is what it gives, not a step it names.
    pub fn steps_named(&self) -> Vec<&StepId> {
        match self {
            Change::AddStep { prerequisites, .. } => prerequisites.iter().collect(),
            Change::RemoveStep(step)
            | Change::Rename { step, .. }
            | Change::Describe { step, .. }
            | Change::SetKind { step, .. }
            | Change::Split { step, .. }
            | Change::SetProgress { step, .. } => vec![step],
            Change::Connect(link) | Change::Disconnect(link) => vec![link.to(), link.from()],
            Change::Merge { kept, removed, .. } => vec![kept, removed],
            Change::AddKind { .. } | Change::RenameKind { .. } | Change::RecolorKind { .. } => {
                Vec::new()
            }
        }
    }

    pub fn kinds_named(&self) -> Vec<&KindId> {
        match self {
            Change::AddStep { step, .. } => step.kind().into_iter().collect(),
            Change::Split { parts, .. } => parts.iter().filter_map(NewStep::kind).collect(),
            Change::SetKind { kind, .. }
            | Change::RenameKind { kind, .. }
            | Change::RecolorKind { kind, .. } => vec![kind],
            Change::RemoveStep(_)
            | Change::Rename { .. }
            | Change::Describe { .. }
            | Change::Connect(_)
            | Change::Disconnect(_)
            | Change::Merge { .. }
            | Change::SetProgress { .. }
            | Change::AddKind { .. } => Vec::new(),
        }
    }

    pub fn new_steps(&self) -> Vec<&NewStep> {
        match self {
            Change::AddStep { step, .. } => vec![step],
            Change::Split { parts, .. } => parts.iter().collect(),
            Change::RemoveStep(_)
            | Change::Rename { .. }
            | Change::Describe { .. }
            | Change::SetKind { .. }
            | Change::Connect(_)
            | Change::Disconnect(_)
            | Change::Merge { .. }
            | Change::SetProgress { .. }
            | Change::AddKind { .. }
            | Change::RenameKind { .. }
            | Change::RecolorKind { .. } => Vec::new(),
        }
    }

    pub fn new_kind(&self) -> Option<&KindId> {
        match self {
            Change::AddKind { kind, .. } => Some(kind),
            Change::AddStep { .. }
            | Change::RemoveStep(_)
            | Change::Rename { .. }
            | Change::Describe { .. }
            | Change::SetKind { .. }
            | Change::Connect(_)
            | Change::Disconnect(_)
            | Change::Merge { .. }
            | Change::Split { .. }
            | Change::SetProgress { .. }
            | Change::RenameKind { .. }
            | Change::RecolorKind { .. } => None,
        }
    }

    // A text no step can go by names none.
    fn step_id(named: &str) -> Result<StepId, CoachRefusal> {
        StepId::new(named).map_err(|_| CoachRefusal::naming(RefusalCode::UnknownStep, named))
    }

    fn step(input: CallInput<'_>, field: &str) -> Result<StepId, CoachRefusal> {
        input.text(field).and_then(Change::step_id)
    }

    fn kind(named: &str) -> Result<KindId, CoachRefusal> {
        KindId::new(named).map_err(|_| CoachRefusal::naming(RefusalCode::UnknownKind, named))
    }

    fn hue(input: CallInput<'_>) -> Result<Hue, CoachRefusal> {
        let named = input.text("hue")?;
        let hue = Hue::palette().into_iter().find(|hue| hue.name() == named);

        hue.ok_or(CallInput::malformed())
    }

    // An address is kept without the white space around it.
    fn links(input: CallInput<'_>) -> Result<Option<Vec<Link>>, CoachRefusal> {
        let links = input.optional_links("links")?;
        let trimmed = links.map(|links| {
            let trimmed = links.into_iter().map(|link| {
                let url = link.url().trim().to_owned();
                link.with_url(url)
            });
            trimmed.collect()
        });

        Ok(trimmed)
    }
}
