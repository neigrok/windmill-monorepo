use std::sync::Arc;

use device_app::turn::{End, Turn};
use device_roadmap::acts::change_beside::BesideChange;
use device_roadmap::acts::change_links::LinkChange;
use device_roadmap::board::BoardRow;
use device_roadmap::errors::WordsError;
use device_roadmap::step::choices::{LinkedStep, Side, StepChoices};
use device_roadmap::step::draft::{DraftLine, LineTarget, Saving, StepDraft, Typed};
use device_roadmap::step::note_text::{Emphasis, NoteBlock, NoteRun};
use device_roadmap::step::page::StepPage;
use device_roadmap::step::workspace::{ItemId, OwnLink, Subtask};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{EdgeKey, Link};
use product_roadmap::typed_address::TypedAddress;
use product_roadmap::values::{Links, StepNoteText};

use crate::device::Device;
use crate::roadmap::{BoardStepOut, HeldRoadmap, NewStepIo, RoadmapAnswerOut, TypedStepIo};
use crate::turn::{FailureOut, TurnOut};

#[uniffi::export]
impl Device {
    // The step that was left half made here, or a new one with an id of its own. It takes the name that was looked for where it has none, and stands after the step whose menu asked for it.
    pub fn begin_step(
        &self,
        roadmap: Arc<HeldRoadmap>,
        name: String,
        after: Option<String>,
    ) -> BegunStepOut {
        let after = after.and_then(|after| StepId::new(&after).ok());
        let begun = self.0.begin_step(roadmap.held(), &name, after);
        let step = match begun.end() {
            End::Done(step) => Some(TypedStepIo::from(step)),
            End::Refused(_) | End::NotWritten | End::NotKnown => None,
        };

        BegunStepOut {
            step,
            turn: TurnOut::from(begun.turn()),
        }
    }

    // A step that is still to be made, as its page will show it, with the roadmap it is to open.
    pub fn new_step_page(&self, roadmap: Arc<HeldRoadmap>, step: NewStepIo) -> NewStepPageReadOut {
        let Some(step) = step.chosen() else {
            return NewStepPageReadOut {
                page: None,
                turn: TurnOut::from(&Turn::default()),
            };
        };
        let (page, turn) = self.0.new_step_page(roadmap.held(), &step);

        NewStepPageReadOut {
            page: page.as_ref().map(StepPageOut::from),
            turn: TurnOut::from(&turn),
        }
    }

    // Words typed on a step's page, kept until they are saved, however the app ends. An empty draft keeps none.
    pub fn keep_step_draft(
        &self,
        roadmap: Arc<HeldRoadmap>,
        step: String,
        draft: StepDraftIo,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.keep_draft", || {
            let step = StepId::new(&step).ok()?;

            Some(self.0.keep_draft(roadmap.held(), step, StepDraft::from(draft)))
        })
    }

    // What was typed of a step that is still to be made. What was set aside shows it once its roadmap is gone.
    pub fn keep_new_step(&self, roadmap: Arc<HeldRoadmap>, step: TypedStepIo) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.keep_new_step", || {
            Some(self.0.keep_new_step(roadmap.held(), step.typed()?))
        })
    }

    // Saves what was typed, or some of it, while what is `left` stays unsaved and kept. What is not written stays kept too.
    pub fn save_step(
        &self,
        roadmap: Arc<HeldRoadmap>,
        step: String,
        saved: StepDraftIo,
        left: StepDraftIo,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.save_step", || {
            let step = StepId::new(&step).ok()?;
            let saving = Saving::new(StepDraft::from(saved), StepDraft::from(left));

            Some(self.0.save_step(roadmap.held(), step, saving))
        })
    }

    pub fn rename_step(
        &self,
        roadmap: Arc<HeldRoadmap>,
        step: String,
        name: String,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.rename_step", || {
            Some(self.0.rename_step(roadmap.held(), StepId::new(&step).ok()?, &name))
        })
    }

    pub fn change_beside(
        &self,
        roadmap: Arc<HeldRoadmap>,
        step: String,
        change: BesideChangeIn,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.change_beside", || {
            Some(self.0.change_beside(roadmap.held(), StepId::new(&step).ok()?, change.change()))
        })
    }

    pub fn change_links(
        &self,
        roadmap: Arc<HeldRoadmap>,
        step: String,
        change: LinkChangeIn,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.change_links", || {
            let step = StepId::new(&step).ok()?;

            Some(self.0.change_links(roadmap.held(), step, LinkChange::from(change)))
        })
    }

    // Lets the step open another roadmap, or none where no id is given.
    pub fn point_step(
        &self,
        roadmap: Arc<HeldRoadmap>,
        step: String,
        opens: Option<String>,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.point_step", || {
            let step = StepId::new(&step).ok()?;
            let opens = opens.map(|opens| TreeId::new(&opens)).transpose().ok()?;

            Some(self.0.point_step(roadmap.held(), step, opens))
        })
    }

    // Lets one step follow another, or no more.
    pub fn link_steps(
        &self,
        roadmap: Arc<HeldRoadmap>,
        from: String,
        to: String,
        is_linked: bool,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.link_steps", || {
            let link = EdgeKey::new(StepId::new(&from).ok()?, StepId::new(&to).ok()?);

            Some(self.0.link_steps(roadmap.held(), link, is_linked))
        })
    }
}

#[uniffi::export]
impl HeldRoadmap {
    // A step with all that its page shows, or none where it is not there.
    pub fn step_page(&self, id: String) -> Result<Option<StepPageOut>, FailureOut> {
        FailureOut::or_read("roadmap.step_page", || {
            let step = StepId::new(&id).ok()?;

            self.held().shown().page(&step).as_ref().map(StepPageOut::from)
        })
    }

    // The steps that can be linked to one, those that hold the words. The leading ones stand first.
    pub fn choices(
        &self,
        step: LinkedStepIn,
        side: LinkedSideIn,
        words: String,
        leading: Vec<String>,
    ) -> Result<Option<Arc<HeldChoices>>, FailureOut> {
        FailureOut::or_read("roadmap.choices", || {
            let step = step.asked()?;
            let leading: Vec<StepId> =
                leading.iter().filter_map(|step| StepId::new(step).ok()).collect();
            let choices = self.held().shown().choices(&step, Side::from(side), &words)?;

            Some(Arc::new(HeldChoices(choices.with_leading(&leading))))
        })
    }
}

// A web address as it would be kept of what was typed.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "TypedAddress")]
pub struct TypedAddressOut {
    pub address: String,
    // The text was an address and nothing else, as one that was copied is.
    pub is_whole: bool,
}

// None of a text that is no address.
#[uniffi::export]
pub fn typed_address(text: String) -> Result<Option<TypedAddressOut>, FailureOut> {
    FailureOut::or_read("roadmap.typed_address", || {
        TypedAddress::new(&text).map(|address| TypedAddressOut {
            address: address.text().to_owned(),
            is_whole: TypedAddress::is_whole(&text),
        })
    })
}

#[derive(uniffi::Record)]
#[uniffi(name = "BegunStep")]
pub struct BegunStepOut {
    // None where the phone could not begin one.
    pub step: Option<TypedStepIo>,
    pub turn: TurnOut,
}

#[derive(uniffi::Record)]
#[uniffi(name = "NewStepPageRead")]
pub struct NewStepPageReadOut {
    // None where it could not be read.
    pub page: Option<StepPageOut>,
    pub turn: TurnOut,
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "StepPage")]
pub struct StepPageOut {
    pub step: BoardStepOut,
    pub description: String,
    // The links the step itself carries, for all who see it.
    pub links: Vec<StepLinkOut>,
    pub takes_links: bool,
    // The steps it follows: those it waits for lead.
    pub requires: Vec<BoardStepOut>,
    pub opens: Vec<BoardStepOut>,
    // How many steps its Reset locks again.
    pub relocks: u32,
    // How many steps wait again since the step goes by the roadmap it opens and not by the person's own Done mark. None where no such mark is set aside.
    pub set_aside: Option<u32>,
    // Of the person alone: empty where there is no note.
    pub note: String,
    // The same note as it reads, without its marks.
    pub note_blocks: Vec<NoteBlockOut>,
    pub subtasks: Vec<SubtaskOut>,
    pub own_links: Vec<OwnLinkOut>,
    // What was typed and not saved.
    pub draft: StepDraftIo,
}

impl From<&StepPage> for StepPageOut {
    fn from(page: &StepPage) -> Self {
        let row = page.row();
        let workspace = page.workspace();
        let blocks = NoteBlock::read(workspace.note());
        let linked =
            |rows: &[Arc<BoardRow>]| rows.iter().map(|row| BoardStepOut::new(row, None)).collect();

        StepPageOut {
            step: BoardStepOut::new(row, None),
            description: row.description().to_owned(),
            links: page.links().iter().map(StepLinkOut::from).collect(),
            takes_links: page.links().len() < Links::MAX_LINKS,
            requires: linked(page.requires()),
            opens: linked(page.opens()),
            relocks: page.relocks() as u32,
            set_aside: page.set_aside().map(|steps| steps as u32),
            note: workspace.note().to_owned(),
            note_blocks: blocks.iter().map(NoteBlockOut::from).collect(),
            subtasks: workspace.subtasks().iter().map(SubtaskOut::from).collect(),
            own_links: workspace.links().iter().map(OwnLinkOut::from).collect(),
            draft: StepDraftIo::from(page.draft()),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "StepLink")]
pub struct StepLinkOut {
    pub url: String,
    pub title: String,
    // What it goes by without a title: its host, where it has one.
    pub host: Option<String>,
    // The address to open, or none of one that is never opened.
    pub opens: Option<String>,
}

impl StepLinkOut {
    fn new(url: &str, title: &str) -> StepLinkOut {
        StepLinkOut {
            url: url.to_owned(),
            title: title.to_owned(),
            host: TypedAddress::host(url).map(str::to_owned),
            opens: Links::shown_url(url).map(str::to_owned),
        }
    }
}

impl From<&Link> for StepLinkOut {
    fn from(link: &Link) -> Self {
        StepLinkOut::new(link.url(), link.label())
    }
}

// Lines of a note that stand together: a paragraph, or a list of items.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "NoteBlock")]
pub struct NoteBlockOut {
    pub is_list: bool,
    pub lines: Vec<Vec<NoteRunOut>>,
}

impl From<&NoteBlock> for NoteBlockOut {
    fn from(block: &NoteBlock) -> Self {
        let lines = block.lines().iter();

        NoteBlockOut {
            is_list: block.is_list(),
            lines: lines.map(|line| line.runs().iter().map(NoteRunOut::from).collect()).collect(),
        }
    }
}

// Words of one line that are set in one way.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "NoteRun")]
pub struct NoteRunOut {
    pub text: String,
    pub emphasis: Option<EmphasisOut>,
    // The address to open, or none where the words open nothing.
    pub opens: Option<String>,
}

impl From<&NoteRun> for NoteRunOut {
    fn from(run: &NoteRun) -> Self {
        NoteRunOut {
            text: run.text().to_owned(),
            emphasis: run.emphasis().map(EmphasisOut::from),
            opens: run.opens().map(str::to_owned),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "Emphasis")]
pub enum EmphasisOut {
    Bold,
    Italic,
}

impl From<Emphasis> for EmphasisOut {
    fn from(emphasis: Emphasis) -> Self {
        match emphasis {
            Emphasis::Bold => EmphasisOut::Bold,
            Emphasis::Italic => EmphasisOut::Italic,
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Subtask")]
pub struct SubtaskOut {
    pub id: String,
    pub label: String,
    pub is_done: bool,
}

impl From<&Subtask> for SubtaskOut {
    fn from(subtask: &Subtask) -> Self {
        SubtaskOut {
            id: subtask.id().as_str().to_owned(),
            label: subtask.label().to_owned(),
            is_done: subtask.is_done(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "OwnLink")]
pub struct OwnLinkOut {
    pub id: String,
    pub link: StepLinkOut,
}

impl From<&OwnLink> for OwnLinkOut {
    fn from(link: &OwnLink) -> Self {
        OwnLinkOut {
            id: link.id().as_str().to_owned(),
            link: StepLinkOut::new(link.url(), link.title()),
        }
    }
}

// What a person typed, and what it was typed over.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "TypedWords")]
pub struct TypedWordsIo {
    pub text: String,
    pub over: String,
}

impl From<&Typed> for TypedWordsIo {
    fn from(typed: &Typed) -> Self {
        TypedWordsIo {
            text: typed.text().to_owned(),
            over: typed.over().to_owned(),
        }
    }
}

impl From<TypedWordsIo> for Typed {
    fn from(typed: TypedWordsIo) -> Self {
        Typed::new(typed.text, typed.over)
    }
}

// What the line being written on a step's card will be, or what it renames.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "LineTarget")]
pub enum LineTargetIo {
    NewSubtask,
    NewLink,
    Subtask { id: String },
    OwnLink { id: String },
}

impl From<&LineTarget> for LineTargetIo {
    fn from(target: &LineTarget) -> Self {
        match target {
            LineTarget::NewSubtask => LineTargetIo::NewSubtask,
            LineTarget::NewLink => LineTargetIo::NewLink,
            LineTarget::Subtask(id) => LineTargetIo::Subtask {
                id: id.as_str().to_owned(),
            },
            LineTarget::Link(id) => LineTargetIo::OwnLink {
                id: id.as_str().to_owned(),
            },
        }
    }
}

impl From<LineTargetIo> for LineTarget {
    fn from(target: LineTargetIo) -> Self {
        match target {
            LineTargetIo::NewSubtask => LineTarget::NewSubtask,
            LineTargetIo::NewLink => LineTarget::NewLink,
            LineTargetIo::Subtask { id } => LineTarget::Subtask(ItemId::new(&id)),
            LineTargetIo::OwnLink { id } => LineTarget::Link(ItemId::new(&id)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "DraftLine")]
pub struct DraftLineIo {
    pub target: LineTargetIo,
    pub words: TypedWordsIo,
}

impl From<&DraftLine> for DraftLineIo {
    fn from(line: &DraftLine) -> Self {
        DraftLineIo {
            target: LineTargetIo::from(line.target()),
            words: TypedWordsIo::from(line.words()),
        }
    }
}

impl From<DraftLineIo> for DraftLine {
    fn from(line: DraftLineIo) -> Self {
        DraftLine::new(LineTarget::from(line.target), Typed::from(line.words))
    }
}

// The parts of a step's page that were typed in and not saved, each none where it was left alone.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "StepPageDraft")]
pub struct StepDraftIo {
    pub name: Option<TypedWordsIo>,
    pub description: Option<TypedWordsIo>,
    pub note: Option<TypedWordsIo>,
    pub line: Option<DraftLineIo>,
    // Lines that were not saved while another one was being typed, the first one first.
    pub waiting: Vec<DraftLineIo>,
}

impl From<&StepDraft> for StepDraftIo {
    fn from(draft: &StepDraft) -> Self {
        StepDraftIo {
            name: draft.name().map(TypedWordsIo::from),
            description: draft.description().map(TypedWordsIo::from),
            note: draft.note().map(TypedWordsIo::from),
            line: draft.line().map(DraftLineIo::from),
            waiting: draft.waiting().iter().map(DraftLineIo::from).collect(),
        }
    }
}

impl From<StepDraftIo> for StepDraft {
    fn from(draft: StepDraftIo) -> Self {
        StepDraft::default()
            .with_name(draft.name.map(Typed::from))
            .with_description(draft.description.map(Typed::from))
            .with_note(draft.note.map(Typed::from))
            .with_line(draft.line.map(DraftLine::from))
            .with_waiting(draft.waiting.into_iter().map(DraftLine::from).collect())
    }
}

// What is done at once to one thing beside a step, with nothing typed for it on the page.
#[derive(uniffi::Enum)]
#[uniffi(name = "BesideChange")]
pub enum BesideChangeIn {
    DeleteNote,
    TickSubtask { id: String, is_done: bool },
    DeleteSubtask { id: String },
    DeleteLink { id: String },
}

impl BesideChangeIn {
    fn change(self) -> Result<BesideChange, WordsError> {
        match self {
            BesideChangeIn::DeleteNote => {
                let note = StepNoteText::new("").map_err(WordsError::Note)?;
                Ok(BesideChange::WriteNote(note))
            }
            BesideChangeIn::TickSubtask { id, is_done } => {
                Ok(BesideChange::TickSubtask(ItemId::new(&id), is_done))
            }
            BesideChangeIn::DeleteSubtask { id } => {
                Ok(BesideChange::DeleteSubtask(ItemId::new(&id)))
            }
            BesideChangeIn::DeleteLink { id } => Ok(BesideChange::DeleteLink(ItemId::new(&id))),
        }
    }
}

// The same to one of the links the step itself carries, which goes by its address and the title it was shown under.
#[derive(uniffi::Enum)]
#[uniffi(name = "LinkChange")]
pub enum LinkChangeIn {
    Add {
        url: String,
        title: String,
    },
    Retitle {
        url: String,
        title: String,
        new_title: String,
    },
    Drop {
        url: String,
        title: String,
    },
}

impl From<LinkChangeIn> for LinkChange {
    fn from(change: LinkChangeIn) -> Self {
        match change {
            LinkChangeIn::Add { url, title } => LinkChange::Add { url, title },
            LinkChangeIn::Retitle {
                url,
                title,
                new_title,
            } => LinkChange::Retitle {
                link: Link::new(url, title),
                title: new_title,
            },
            LinkChangeIn::Drop { url, title } => LinkChange::Drop(Link::new(url, title)),
        }
    }
}

// The step whose lists are chosen from.
#[derive(uniffi::Enum)]
#[uniffi(name = "LinkedStep")]
pub enum LinkedStepIn {
    Standing { step: String },
    New { step: NewStepIo },
}

impl LinkedStepIn {
    fn asked(self) -> Option<LinkedStep> {
        match self {
            LinkedStepIn::Standing { step } => StepId::new(&step).ok().map(LinkedStep::Standing),
            LinkedStepIn::New { step } => step.chosen().map(LinkedStep::New),
        }
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "LinkedSide")]
pub enum LinkedSideIn {
    Requires,
    Opens,
}

impl From<LinkedSideIn> for Side {
    fn from(side: LinkedSideIn) -> Self {
        match side {
            LinkedSideIn::Requires => Side::Requires,
            LinkedSideIn::Opens => Side::Opens,
        }
    }
}

// The steps that can be linked to one, frozen, and taken in windows.
#[derive(uniffi::Object)]
pub struct HeldChoices(StepChoices);

#[uniffi::export]
impl HeldChoices {
    pub fn shape(&self) -> Result<ChoicesShapeOut, FailureOut> {
        FailureOut::or_read("roadmap.choices_shape", || ChoicesShapeOut {
            count: self.0.rows().len() as u32,
            looping: self.0.looping().len() as u32,
        })
    }

    // What there is of the rows asked for.
    pub fn window(&self, first: u32, count: u32) -> Result<Vec<ChoiceStepOut>, FailureOut> {
        FailureOut::or_read("roadmap.choices_window", || {
            let rows = self.0.rows().iter().skip(first as usize).take(count as usize);

            rows.map(|row| ChoiceStepOut {
                step: BoardStepOut::new(row, None),
                is_linked: self.0.is_linked(row.step()),
            })
            .collect()
        })
    }

    // The same of those that would close a loop.
    pub fn looping(&self, first: u32, count: u32) -> Result<Vec<BoardStepOut>, FailureOut> {
        FailureOut::or_read("roadmap.choices_looping", || {
            let rows = self.0.looping().iter().skip(first as usize).take(count as usize);

            rows.map(|row| BoardStepOut::new(row, None)).collect()
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ChoicesShape")]
pub struct ChoicesShapeOut {
    pub count: u32,
    // Those that would close a loop, which are told of and never chosen.
    pub looping: u32,
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ChoiceStep")]
pub struct ChoiceStepOut {
    pub step: BoardStepOut,
    pub is_linked: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_comes_back_from_kotlin_as_it_went_whatever_its_line_is() {
        let words = |text: &str| Typed::new(text.to_owned(), "Original words".to_owned());
        let targets = [
            LineTarget::NewSubtask,
            LineTarget::NewLink,
            LineTarget::Subtask(ItemId::new("sub00001")),
            LineTarget::Link(ItemId::new("lnk00001")),
        ];

        for target in targets {
            let draft = StepDraft::default()
                .with_name(Some(words("Big task")))
                .with_description(Some(words("Its words")))
                .with_note(Some(words("A note")))
                .with_line(Some(DraftLine::new(target.clone(), words("Small task"))))
                .with_waiting(vec![DraftLine::new(target, words("Last task"))]);
            assert_eq!(StepDraft::from(StepDraftIo::from(&draft)), draft);
        }
    }

    #[test]
    fn a_link_opens_only_where_the_web_or_mail_does() {
        let link = |url: &str| StepLinkOut::new(url, "");
        let shown = |link: StepLinkOut| (link.host, link.opens);

        let web = shown(link("https://www.example.org/a"));
        let opens = Some("https://www.example.org/a".to_owned());
        assert_eq!(web, (Some("example.org".to_owned()), opens));
        assert_eq!(shown(link("javascript:alert(1)")), (None, None));
    }
}
