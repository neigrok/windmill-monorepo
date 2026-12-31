use std::sync::Arc;

use device_app::entry::Entry;
use device_app::report::CallName;
use device_app::turn::{Answer, End, Turn};
use device_kit::acts::Held;
use device_kit::watch::{Observed, Watch};
use device_roadmap::acts::mark_step::StepMark;
use device_roadmap::board::{
    Board, BoardColumn, BoardOrder, BoardQuery, BoardRow, QueryPart, Unlocks,
};
use device_roadmap::chosen_steps::ChosenSteps;
use device_roadmap::errors::{Refusal, WordsError};
use device_roadmap::found_line::FoundLine;
use device_roadmap::list::{Listing, RoadmapList};
use device_roadmap::losses::{Openers, OwnedRoadmap, RoadmapLosses, StepLosses};
use device_roadmap::open::{Asked, LegendRow, NewStepLanding, OpenRoadmap};
use device_roadmap::opened_roadmap::OpenedRoadmap;
use device_roadmap::read_plan::{LandingStep, PastedSteps, PlanCounts, ReadPlan};
use device_roadmap::step::new_step::NewStep;
use device_roadmap::step::typed_step::TypedStep;
use product_roadmap::account::{Counts, OpeningStatus};
use product_roadmap::errors::{Capacity, LinksError, TextError};
use product_roadmap::folders::SentFolderName;
use product_roadmap::ids::{FolderId, KindId, StepId, TreeId};
use product_roadmap::reads::graph::StepState;
use product_roadmap::records::{Hue, Link};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::values::{
    GuideText, KindDescription, KindLabel, OwnLinkTitle, StepDescription, StepLabel, StepNoteText,
    SubtaskLabel, TreeTitle,
};

use crate::device::Device;
use crate::roadmap_openable::LeadsBackOut;
use crate::sync::AwaitsOut;
use crate::turn::{FailureOut, TurnOut};

// What a roadmap may hold, for a form to say before it is handed back. Texts are counted in code points.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct RoadmapLimits {
    pub name_length: u32,
    pub step_name_length: u32,
    pub description_length: u32,
    pub note_length: u32,
    pub subtask_length: u32,
    pub link_title_length: u32,
    pub guide_length: u32,
    pub kind_name_length: u32,
    pub kind_description_length: u32,
    pub folder_name_length: u32,
    pub steps: u32,
    // The most of a file that is read as a plan.
    pub plan_bytes: u32,
}

#[uniffi::export]
pub fn roadmap_limits() -> RoadmapLimits {
    RoadmapLimits {
        name_length: TreeTitle::MAX_CHARS as u32,
        step_name_length: StepLabel::MAX_CHARS as u32,
        description_length: StepDescription::MAX_CHARS as u32,
        note_length: StepNoteText::MAX_CHARS as u32,
        subtask_length: SubtaskLabel::MAX_CHARS as u32,
        link_title_length: OwnLinkTitle::MAX_CHARS as u32,
        guide_length: GuideText::MAX_CHARS as u32,
        kind_name_length: KindLabel::MAX_CHARS as u32,
        kind_description_length: KindDescription::MAX_CHARS as u32,
        folder_name_length: SentFolderName::MAX_CHARS as u32,
        steps: Roadmap::MAX_STEPS as u32,
        plan_bytes: ReadPlan::MAX_BYTES as u32,
    }
}

// A copied plan or a file read back, or an empty text for a roadmap that is only named. It takes time with its length, so it is not asked where frames are drawn.
#[uniffi::export]
pub fn read_plan(text: String) -> Result<Arc<HeldPlan>, FailureOut> {
    FailureOut::or_read("roadmap.read_plan", || {
        Arc::new(HeldPlan(ReadPlan::new(&text)))
    })
}

// An act is asked with what its screen was opened over.
#[uniffi::export]
impl Device {
    pub fn roadmaps(&self) -> RoadmapsReadOut {
        let (list, turn) = self.0.roadmaps();

        RoadmapsReadOut {
            roadmaps: list.map(|list| Arc::new(HeldRoadmaps::new(list))),
            turn: TurnOut::from(&turn),
        }
    }

    // The one of them that is shown before a person chooses: the last that was open, or else the last changed.
    pub fn first_roadmap(&self, roadmaps: Arc<HeldRoadmaps>) -> FirstRoadmapOut {
        let (first, turn) = self.0.first_roadmap(roadmaps.held());

        FirstRoadmapOut {
            id: first.map(TreeId::text),
            turn: TurnOut::from(&turn),
        }
    }

    pub fn keep_last_roadmap(&self, id: String) -> TurnOut {
        let turn = TreeId::new(&id).map(|tree| self.0.keep_last_roadmap(tree));

        TurnOut::from(&turn.unwrap_or_default())
    }

    // Those that were left on their Graph, where each opens again.
    pub fn roadmaps_on_graph(&self) -> RoadmapsOnGraphOut {
        let (trees, turn) = self.0.roadmaps_on_graph();

        RoadmapsOnGraphOut {
            ids: trees.into_iter().map(TreeId::text).collect(),
            turn: TurnOut::from(&turn),
        }
    }

    pub fn keep_roadmap_on_graph(&self, id: String, is_on_graph: bool) -> TurnOut {
        let turn = TreeId::new(&id).map(|tree| self.0.keep_roadmap_on_graph(tree, is_on_graph));

        TurnOut::from(&turn.unwrap_or_default())
    }

    pub fn open_roadmap(&self, id: String) -> RoadmapReadOut {
        match TreeId::new(&id) {
            Ok(tree) => RoadmapReadOut::from(self.0.open_roadmap(tree)),
            Err(_) => RoadmapReadOut::missing(),
        }
    }

    // Whether the list may be another by now. What it awaits is not asked: that changes with the network too.
    pub fn are_roadmaps_outdated(&self, roadmaps: Arc<HeldRoadmaps>) -> OutdatedReadOut {
        OutdatedReadOut::new(self.0.is_roadmap_outdated(&roadmaps.watch))
    }

    pub fn is_roadmap_outdated(&self, roadmap: Arc<HeldRoadmap>) -> OutdatedReadOut {
        OutdatedReadOut::new(self.0.is_roadmap_outdated(&roadmap.watch))
    }

    // What goes with some steps, to be told before their delete is asked.
    pub fn step_losses(&self, roadmap: Arc<HeldRoadmap>, steps: Vec<String>) -> StepLossesReadOut {
        let steps = steps.iter().filter_map(|step| StepId::new(step).ok()).collect();
        let (losses, turn) = self.0.step_losses(roadmap.held(), steps);

        StepLossesReadOut {
            losses: losses.as_ref().map(StepLossesOut::from),
            turn: TurnOut::from(&turn),
        }
    }

    // What goes with a roadmap: its own steps, and what opens it from elsewhere.
    pub fn roadmap_losses(&self, id: String) -> RoadmapLossesReadOut {
        let Ok(tree) = TreeId::new(&id) else {
            return RoadmapLossesReadOut {
                losses: None,
                turn: TurnOut::from(&Turn::default()),
            };
        };
        let (losses, turn) = self.0.roadmap_losses(tree);

        RoadmapLossesReadOut {
            losses: losses.as_ref().map(RoadmapLossesOut::from),
            turn: TurnOut::from(&turn),
        }
    }

    // An id for a roadmap that a person begins to make. Made twice under it, the second is refused as taken.
    pub fn mint_roadmap_id(&self, roadmaps: Arc<HeldRoadmaps>) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.mint_roadmap_id", || {
            Some(self.0.mint_roadmap_id(roadmaps.held()))
        })
    }

    // Of a plan that was read, under the name typed or its own, in a folder or in none.
    pub fn create_roadmap(
        &self,
        roadmaps: Arc<HeldRoadmaps>,
        id: String,
        plan: Arc<HeldPlan>,
        name: String,
        folder: Option<String>,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.create", || {
            let tree = TreeId::new(&id).ok()?;
            let folder = folder.map(|folder| FolderId::new(&folder)).transpose().ok()?;

            Some(self.0.create_roadmap(roadmaps.held(), tree, &plan.0, &name, folder))
        })
    }

    pub fn delete_roadmap(&self, roadmaps: Arc<HeldRoadmaps>, id: String) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.delete", || {
            let tree = TreeId::new(&id).ok()?;

            Some(self.0.delete_roadmap(roadmaps.held(), tree))
        })
    }

    pub fn rename_roadmap(&self, roadmap: Arc<HeldRoadmap>, name: String) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.rename", || {
            Some(self.0.rename_roadmap(roadmap.held(), &name))
        })
    }

    pub fn create_step(&self, roadmap: Arc<HeldRoadmap>, step: TypedStepIo) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.create_step", || {
            Some(self.0.create_step(roadmap.held(), step.typed()?))
        })
    }

    // The steps come out in the order they were read back.
    pub fn paste_steps(
        &self,
        roadmap: Arc<HeldRoadmap>,
        pasted: Arc<HeldPaste>,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.paste_steps", || {
            Some(self.0.paste_steps(roadmap.held(), &pasted.0))
        })
    }

    pub fn mark_step(
        &self,
        roadmap: Arc<HeldRoadmap>,
        step: String,
        mark: StepMarkIn,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.mark_step", || {
            let step = StepId::new(&step).ok()?;

            Some(self.0.mark_step(roadmap.held(), step, StepMark::from(mark)))
        })
    }

    // Below another of the steps drawn beside it, or above them all where none is named.
    pub fn move_step(
        &self,
        roadmap: Arc<HeldRoadmap>,
        step: String,
        below: Option<String>,
        siblings: Vec<String>,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.move_step", || {
            let step = StepId::new(&step).ok()?;
            let below = match below {
                Some(below) => Some(StepId::new(&below).ok()?),
                None => None,
            };

            Some(self.0.move_step(roadmap.held(), step, below, step_ids(&siblings)?))
        })
    }

    pub fn recolor_steps(
        &self,
        roadmap: Arc<HeldRoadmap>,
        steps: Vec<String>,
        hue: RoadmapHue,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.recolor_steps", || {
            Some(self.0.recolor_steps(roadmap.held(), step_ids(&steps)?, Hue::from(hue)))
        })
    }

    pub fn delete_steps(&self, roadmap: Arc<HeldRoadmap>, steps: Vec<String>) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.delete_steps", || {
            Some(self.0.delete_steps(roadmap.held(), step_ids(&steps)?))
        })
    }
}

fn step_ids(steps: &[String]) -> Option<Vec<StepId>> {
    steps.iter().map(|step| StepId::new(step).ok()).collect()
}

#[derive(uniffi::Record)]
#[uniffi(name = "RoadmapsRead")]
pub struct RoadmapsReadOut {
    // None where the roadmaps could not be read.
    pub roadmaps: Option<Arc<HeldRoadmaps>>,
    pub turn: TurnOut,
}

#[derive(uniffi::Record)]
#[uniffi(name = "FirstRoadmap")]
pub struct FirstRoadmapOut {
    // None where there is no roadmap.
    pub id: Option<String>,
    pub turn: TurnOut,
}

#[derive(uniffi::Record)]
#[uniffi(name = "RoadmapsOnGraph")]
pub struct RoadmapsOnGraphOut {
    pub ids: Vec<String>,
    pub turn: TurnOut,
}

#[derive(uniffi::Record)]
#[uniffi(name = "RoadmapRead")]
pub struct RoadmapReadOut {
    pub roadmap: AskedRoadmapOut,
    pub turn: TurnOut,
}

impl RoadmapReadOut {
    // For what is no roadmap's id.
    pub fn missing() -> RoadmapReadOut {
        RoadmapReadOut {
            roadmap: AskedRoadmapOut::Missing,
            turn: TurnOut::from(&Turn::default()),
        }
    }
}

impl From<(Option<Observed<Asked>>, Turn)> for RoadmapReadOut {
    fn from((asked, turn): (Option<Observed<Asked>>, Turn)) -> Self {
        RoadmapReadOut {
            roadmap: match asked.map(Observed::into_parts) {
                Some((Asked::Open(open), watch)) => AskedRoadmapOut::Open {
                    roadmap: Arc::new(HeldRoadmap { open: *open, watch }),
                },
                Some((Asked::Missing, _)) => AskedRoadmapOut::Missing,
                Some((Asked::OnItsWay(awaits), _)) => AskedRoadmapOut::OnItsWay {
                    awaits: AwaitsOut::from(awaits),
                },
                None => AskedRoadmapOut::NotRead,
            },
            turn: TurnOut::from(&turn),
        }
    }
}

// Whether what was read is to be read anew. Any doubt says that it is.
#[derive(uniffi::Record)]
#[uniffi(name = "OutdatedRead")]
pub struct OutdatedReadOut {
    pub is_outdated: bool,
    pub turn: TurnOut,
}

impl OutdatedReadOut {
    pub fn new((is_outdated, turn): (bool, Turn)) -> OutdatedReadOut {
        OutdatedReadOut {
            is_outdated,
            turn: TurnOut::from(&turn),
        }
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "AskedRoadmap")]
pub enum AskedRoadmapOut {
    Open { roadmap: Arc<HeldRoadmap> },
    // It was deleted, or never was.
    Missing,
    // Not all of it is here, or the phone has yet to hear of all there are.
    OnItsWay { awaits: AwaitsOut },
    // What the phone holds of it could not be read.
    NotRead,
}

// The person's own roadmaps as they stood at one moment, the last changed first. It never changes: after a change another one is read.
#[derive(uniffi::Object)]
pub struct HeldRoadmaps {
    list: Held<RoadmapList>,
    watch: Watch,
}

impl HeldRoadmaps {
    pub fn new(read: Observed<Held<RoadmapList>>) -> HeldRoadmaps {
        let (list, watch) = read.into_parts();

        HeldRoadmaps { list, watch }
    }

    pub fn held(&self) -> &Held<RoadmapList> {
        &self.list
    }
}

#[uniffi::export]
impl HeldRoadmaps {
    pub fn count(&self) -> Result<u32, FailureOut> {
        FailureOut::or_read("roadmap.count", || {
            self.held().shown().listings().len() as u32
        })
    }

    // What the rest of the list waits for. None where every roadmap is listed.
    pub fn awaits(&self) -> Result<Option<AwaitsOut>, FailureOut> {
        FailureOut::or_read("roadmap.awaits", || {
            self.held().shown().awaits().map(AwaitsOut::from)
        })
    }

    // Those whose title holds the words: all of them where there are none.
    pub fn listed(&self, words: String) -> Result<Vec<ListedRoadmapOut>, FailureOut> {
        FailureOut::or_read("roadmap.listed", || {
            self.held().shown().search(&words).into_iter().map(ListedRoadmapOut::from).collect()
        })
    }

    // The listed one that a roadmap of the person's own stands in, itself where it is listed. None of any other.
    pub fn root(&self, id: String) -> Result<Option<String>, FailureOut> {
        FailureOut::or_read("roadmap.root", || {
            let root = TreeId::new(&id).ok().and_then(|tree| self.held().shown().root(tree));

            root.map(TreeId::text)
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ListedRoadmap")]
pub struct ListedRoadmapOut {
    pub id: String,
    pub is_on_its_way: bool,
    // None of these of one that is.
    pub title: Option<String>,
    pub counts: Option<RoadmapCountsOut>,
    pub hue: Option<RoadmapHue>,
    // Epoch milliseconds.
    pub updated_at: Option<u64>,
    // One of `folders`, or none.
    pub folder: Option<String>,
}

impl From<&Listing> for ListedRoadmapOut {
    fn from(listing: &Listing) -> Self {
        ListedRoadmapOut {
            id: listing.tree().text(),
            is_on_its_way: listing.is_on_its_way(),
            title: listing.title().map(str::to_owned),
            counts: listing.counts().map(RoadmapCountsOut::from),
            hue: listing.hue().map(RoadmapHue::from),
            updated_at: listing.updated_at().map(|at| at.millis()),
            folder: listing.folder().map(FolderId::text),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapCounts")]
pub struct RoadmapCountsOut {
    pub done: u32,
    pub total: u32,
}

impl From<Counts> for RoadmapCountsOut {
    fn from(counts: Counts) -> Self {
        RoadmapCountsOut {
            done: counts.done() as u32,
            total: counts.total() as u32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum RoadmapHue {
    Terracotta,
    Olive,
    Gold,
    Brick,
    Sky,
    Plum,
}

impl From<Hue> for RoadmapHue {
    fn from(hue: Hue) -> Self {
        match hue {
            Hue::Terracotta => RoadmapHue::Terracotta,
            Hue::Olive => RoadmapHue::Olive,
            Hue::Gold => RoadmapHue::Gold,
            Hue::Brick => RoadmapHue::Brick,
            Hue::Sky => RoadmapHue::Sky,
            Hue::Plum => RoadmapHue::Plum,
        }
    }
}

impl From<RoadmapHue> for Hue {
    fn from(hue: RoadmapHue) -> Self {
        match hue {
            RoadmapHue::Terracotta => Hue::Terracotta,
            RoadmapHue::Olive => Hue::Olive,
            RoadmapHue::Gold => Hue::Gold,
            RoadmapHue::Brick => Hue::Brick,
            RoadmapHue::Sky => Hue::Sky,
            RoadmapHue::Plum => Hue::Plum,
        }
    }
}

// One roadmap as it stood at one moment. Its steps stay here, and a screen takes those it draws. It never changes: after a change another one is read.
#[derive(uniffi::Object)]
pub struct HeldRoadmap {
    open: Held<OpenRoadmap>,
    watch: Watch,
}

impl HeldRoadmap {
    pub fn held(&self) -> &Held<OpenRoadmap> {
        &self.open
    }
}

#[uniffi::export]
impl HeldRoadmap {
    pub fn head(&self) -> Result<RoadmapHeadOut, FailureOut> {
        FailureOut::or_read("roadmap.head", || RoadmapHeadOut::from(self.held().shown()))
    }

    // The kinds a step may be given: those that have a name, and then each hue that is left.
    pub fn kinds(&self) -> Result<Vec<StepKindOut>, FailureOut> {
        FailureOut::or_read("roadmap.kinds", || {
            self.held().shown().kinds().iter().map(StepKindOut::from).collect()
        })
    }

    // The kinds that Find offers, which are none where the steps wear one hue.
    pub fn filters(&self) -> Result<Vec<StepKindOut>, FailureOut> {
        FailureOut::or_read("roadmap.filters", || {
            self.held().shown().filters().iter().map(StepKindOut::from).collect()
        })
    }

    // None of a step that is not there.
    pub fn step(&self, id: String) -> Result<Option<BoardStepOut>, FailureOut> {
        FailureOut::or_read("roadmap.step", || {
            let step = StepId::new(&id).ok()?;

            self.held().shown().row(&step).map(|row| BoardStepOut::new(row, None))
        })
    }

    // The steps that wait for this one alone, which its completing unlocks.
    pub fn unlocks(&self, step: String) -> Result<Vec<String>, FailureOut> {
        FailureOut::or_read("roadmap.unlocks", || {
            let step = StepId::new(&step).ok();
            let row = step.and_then(|step| self.held().shown().row(&step));
            let steps = row.and_then(|row| row.unlocks()).map(Unlocks::steps);

            steps.unwrap_or_default().iter().map(|step| step.as_str().to_owned()).collect()
        })
    }

    // The steps that were not there yet at an earlier moment.
    pub fn steps_since(&self, earlier: Arc<HeldRoadmap>) -> Result<Vec<String>, FailureOut> {
        FailureOut::or_read("roadmap.steps_since", || {
            let steps = self.held().shown().steps_since(earlier.held().shown()).into_iter();

            steps.map(|step| step.as_str().to_owned()).collect()
        })
    }

    // Every step by its name, in the roadmap's order, for a text that speaks of them.
    pub fn names(&self) -> Result<Vec<NamedStepOut>, FailureOut> {
        FailureOut::or_read("roadmap.names", || {
            self.held().shown().rows().iter().map(|row| NamedStepOut::from(row.as_ref())).collect()
        })
    }

    pub fn board(&self, query: BoardQueryIn) -> Result<Arc<HeldBoard>, FailureOut> {
        FailureOut::or_read("roadmap.query", || {
            Arc::new(HeldBoard(self.held().shown().board(&query.query())))
        })
    }

    // Where a new step will stand that follows these.
    pub fn landing(&self, follows: Vec<String>) -> Result<NewStepLandingOut, FailureOut> {
        FailureOut::or_read("roadmap.landing", || {
            let follows: Vec<StepId> =
                follows.iter().filter_map(|step| StepId::new(step).ok()).collect();

            NewStepLandingOut::from(self.held().shown().landing(&follows))
        })
    }

    // A copied text read into this roadmap, or none where it holds no step.
    pub fn read_pasted(&self, text: String) -> Result<Option<Arc<HeldPaste>>, FailureOut> {
        FailureOut::or_read("roadmap.read_pasted", || {
            self.held().shown().pasted(&text).map(|pasted| Arc::new(HeldPaste(pasted)))
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "NamedStep")]
pub struct NamedStepOut {
    pub id: String,
    pub name: String,
}

impl From<&BoardRow> for NamedStepOut {
    fn from(row: &BoardRow) -> Self {
        NamedStepOut {
            id: row.step().as_str().to_owned(),
            name: row.label().to_owned(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapHead")]
pub struct RoadmapHeadOut {
    pub id: String,
    pub title: String,
    pub counts: RoadmapCountsOut,
    // Whether there is room for one more step.
    pub takes_steps: bool,
    // Whether a step of another roadmap owns it, so that it is copied with that one alone.
    pub is_subtree: bool,
}

impl From<&OpenRoadmap> for RoadmapHeadOut {
    fn from(open: &OpenRoadmap) -> Self {
        RoadmapHeadOut {
            id: open.tree().text(),
            title: open.title().to_owned(),
            counts: RoadmapCountsOut::from(open.counts()),
            takes_steps: open.takes_steps(),
            is_subtree: open.is_subtree(),
        }
    }
}

// A kind with how many steps wear its hue. A hue that no kind has claimed has no name.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "StepKind")]
pub struct StepKindOut {
    pub hue: RoadmapHue,
    pub name: String,
    pub description: String,
    pub steps: u32,
}

impl From<&LegendRow> for StepKindOut {
    fn from(row: &LegendRow) -> Self {
        StepKindOut {
            hue: RoadmapHue::from(row.hue()),
            name: row.label().to_owned(),
            description: row.description().to_owned(),
            steps: row.steps() as u32,
        }
    }
}

// Where a step stands, by the name its column has.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum BoardColumnName {
    UpNext,
    Locked,
    Done,
}

impl From<StepState> for BoardColumnName {
    fn from(state: StepState) -> Self {
        match state {
            StepState::Available => BoardColumnName::UpNext,
            StepState::Locked => BoardColumnName::Locked,
            StepState::Complete => BoardColumnName::Done,
        }
    }
}

impl From<BoardColumnName> for StepState {
    fn from(name: BoardColumnName) -> Self {
        match name {
            BoardColumnName::UpNext => StepState::Available,
            BoardColumnName::Locked => StepState::Locked,
            BoardColumnName::Done => StepState::Complete,
        }
    }
}

// Where a step that is still to be made will stand.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "NewStepLanding")]
pub struct NewStepLandingOut {
    pub column: BoardColumnName,
    // The names of the steps it will wait for.
    pub waits: Vec<String>,
}

impl From<NewStepLanding> for NewStepLandingOut {
    fn from(landing: NewStepLanding) -> Self {
        NewStepLandingOut {
            column: BoardColumnName::from(landing.state()),
            waits: landing.waits().to_vec(),
        }
    }
}

// A step as a row of the Board shows it.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "BoardStep")]
pub struct BoardStepOut {
    pub id: String,
    pub name: String,
    pub hue: RoadmapHue,
    pub column: BoardColumnName,
    // What Find holds, where the description says it and the name does not.
    pub found: Option<FoundLineOut>,
    pub unlocks: Option<StepUnlocksOut>,
    pub opens: Option<OpenedRoadmapOut>,
    // How many steps stand before a locked one, however far back.
    pub steps_to_go: Option<u32>,
    // Epoch milliseconds, of a step that is done and whose time is known.
    pub completed_at: Option<u64>,
    // Whether a person may complete or reset it. One that opens a roadmap is as done as that one.
    pub takes_mark: bool,
    // It is all that the roadmap starts with, so its delete is refused.
    pub is_kept: bool,
}

impl BoardStepOut {
    pub(crate) fn new(row: &BoardRow, found: Option<&FoundLine>) -> BoardStepOut {
        BoardStepOut {
            id: row.step().as_str().to_owned(),
            name: row.label().to_owned(),
            hue: RoadmapHue::from(row.hue()),
            column: BoardColumnName::from(row.state()),
            found: found.map(FoundLineOut::from),
            unlocks: row.unlocks().map(StepUnlocksOut::from),
            opens: row.opens().map(OpenedRoadmapOut::from),
            steps_to_go: row.needs().map(|needs| needs.to_go() as u32),
            completed_at: row.completed_at().map(|at| at.millis()),
            takes_mark: row.takes_mark(),
            is_kept: row.is_kept(),
        }
    }
}

// One line of a description, which begins shortly before the words that were looked for.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "FoundLine")]
pub struct FoundLineOut {
    pub before: String,
    pub found: String,
    pub after: String,
}

impl From<&FoundLine> for FoundLineOut {
    fn from(line: &FoundLine) -> Self {
        FoundLineOut {
            before: line.before().to_owned(),
            found: line.found().to_owned(),
            after: line.after().to_owned(),
        }
    }
}

// The first of the steps that wait for one alone, and how many more there are.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "StepUnlocks")]
pub struct StepUnlocksOut {
    pub first_name: String,
    pub others: u32,
}

impl From<&Unlocks> for StepUnlocksOut {
    fn from(unlocks: &Unlocks) -> Self {
        StepUnlocksOut {
            first_name: unlocks.first_label().to_owned(),
            others: unlocks.extra() as u32,
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "OpenedRoadmap")]
pub struct OpenedRoadmapOut {
    pub id: String,
    // None of one that the step owns, which is named as the step is, and of one the phone has not read.
    pub title: Option<String>,
    // It was made under the step, stands in its roadmap and goes with it.
    pub is_owned: bool,
    // The title of the roadmap it stands in, where it belongs to a step elsewhere.
    pub home: Option<String>,
    // Another of the person's roadmaps goes by the same title.
    pub has_namesake: bool,
    pub state: OpenedRoadmapState,
    pub counts: Option<RoadmapCountsOut>,
}

impl From<&OpenedRoadmap> for OpenedRoadmapOut {
    fn from(opened: &OpenedRoadmap) -> Self {
        let state = match opened.status() {
            OpeningStatus::Loaded if opened.loops_back() => OpenedRoadmapState::LoopsBack,
            OpeningStatus::Loaded => OpenedRoadmapState::Here,
            // One that a read elsewhere counts, which is as much as a reader is told of it.
            OpeningStatus::Unread | OpeningStatus::Unknown if opened.counts().is_some() => {
                OpenedRoadmapState::Here
            }
            OpeningStatus::Unread => OpenedRoadmapState::OnItsWay,
            OpeningStatus::Unknown => OpenedRoadmapState::NotKnown,
            OpeningStatus::Dangling => OpenedRoadmapState::Gone,
        };

        OpenedRoadmapOut {
            id: opened.tree().text(),
            title: opened.title().map(str::to_owned),
            is_owned: opened.is_owned(),
            home: opened.home().map(str::to_owned),
            has_namesake: opened.has_namesake(),
            state,
            counts: opened.counts().map(RoadmapCountsOut::from),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum OpenedRoadmapState {
    Here,
    // It leads back to the roadmap the step stands in, so neither is ever done.
    LoopsBack,
    OnItsWay,
    // The phone has heard of all there are, and this is none of them.
    NotKnown,
    Gone,
}

// How Up next and Locked are ordered. Done is always the last completed first.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "BoardOrder")]
pub enum BoardOrderIn {
    Nearest,
    Newest,
    Oldest,
}

// What a Board is asked: an order, and what narrows it.
#[derive(uniffi::Record)]
#[uniffi(name = "BoardQuery")]
pub struct BoardQueryIn {
    pub order: BoardOrderIn,
    // Every kind where none is named.
    pub hues: Vec<RoadmapHue>,
    // What Find holds.
    pub words: String,
    // The step around which a branch is shown.
    pub branch: Option<String>,
    pub is_done_expanded: bool,
    // A step to be shown, of which the Board says what alone hides it.
    pub revealed: Option<String>,
}

impl BoardQueryIn {
    fn query(self) -> BoardQuery {
        let order = match self.order {
            BoardOrderIn::Nearest => BoardOrder::Nearest,
            BoardOrderIn::Newest => BoardOrder::Newest,
            BoardOrderIn::Oldest => BoardOrder::Oldest,
        };

        BoardQuery::new(order)
            .with_kinds(self.hues.into_iter().map(Hue::from).collect())
            .with_words(&self.words)
            .with_branch(self.branch.and_then(|step| StepId::new(&step).ok()))
            .with_done_expanded(self.is_done_expanded)
            .with_revealed(self.revealed.and_then(|step| StepId::new(&step).ok()))
    }
}

// A part of a query that can hide a step, and that is cleared to show it.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "QueryPart")]
pub enum QueryPartOut {
    Kinds,
    Words,
    Branch,
}

impl From<&QueryPart> for QueryPartOut {
    fn from(part: &QueryPart) -> Self {
        match part {
            QueryPart::Kinds => QueryPartOut::Kinds,
            QueryPart::Search => QueryPartOut::Words,
            QueryPart::Branch => QueryPartOut::Branch,
        }
    }
}

// A roadmap's Board as one query sees it. It never changes, so its rows are taken in windows as they come into view.
#[derive(uniffi::Object)]
pub struct HeldBoard(Board);

#[uniffi::export]
impl HeldBoard {
    pub fn shape(&self) -> Result<BoardShapeOut, FailureOut> {
        FailureOut::or_read("roadmap.shape", || BoardShapeOut::from(&self.0))
    }

    // What there is of the rows asked for.
    pub fn window(
        &self,
        column: BoardColumnName,
        first: u32,
        count: u32,
    ) -> Result<Vec<BoardStepOut>, FailureOut> {
        FailureOut::or_read("roadmap.window", || {
            let column = self.0.column(StepState::from(column));
            let rows = column.window(first as usize, count as usize).iter();

            rows.map(|row| BoardStepOut::new(row, self.0.found(row).as_ref())).collect()
        })
    }

    // The steps ticked, or all that this Board shows but for those.
    pub fn chosen(
        &self,
        steps: Vec<String>,
        is_all_but: bool,
    ) -> Result<Arc<HeldChoice>, FailureOut> {
        FailureOut::or_read("roadmap.chosen", || {
            let ticked = steps.iter().filter_map(|step| StepId::new(step).ok()).collect();

            Arc::new(HeldChoice(self.0.chosen(&ticked, is_all_but)))
        })
    }

    // Where a step stands, folded away or not, or none where the query hides it.
    pub fn place(&self, step: String) -> Result<Option<BoardPlaceOut>, FailureOut> {
        FailureOut::or_read("roadmap.place", || {
            let step = StepId::new(&step).ok()?;
            let (state, index) = self.0.place(&step)?;

            Some(BoardPlaceOut {
                column: BoardColumnName::from(state),
                index: index as u32,
            })
        })
    }
}

// The steps of a Board that a person has chosen. They stay here until something is done to them.
#[derive(uniffi::Object)]
pub struct HeldChoice(ChosenSteps);

#[uniffi::export]
impl HeldChoice {
    pub fn shape(&self) -> Result<ChoiceShapeOut, FailureOut> {
        FailureOut::or_read("roadmap.choice_shape", || ChoiceShapeOut::from(&self.0))
    }

    // Their ids, for an act or for what would go with them.
    pub fn steps(&self) -> Result<Vec<String>, FailureOut> {
        FailureOut::or_read("roadmap.choice_steps", || {
            self.0.steps().iter().map(|step| step.as_str().to_owned()).collect()
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ChoiceShape")]
pub struct ChoiceShapeOut {
    pub count: u32,
    pub is_everything: bool,
    // Each hue that one of them wears, once.
    pub hues: Vec<RoadmapHue>,
}

impl From<&ChosenSteps> for ChoiceShapeOut {
    fn from(chosen: &ChosenSteps) -> Self {
        ChoiceShapeOut {
            count: chosen.steps().len() as u32,
            is_everything: chosen.is_everything(),
            hues: chosen.hues().iter().copied().map(RoadmapHue::from).collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "BoardPlace")]
pub struct BoardPlaceOut {
    pub column: BoardColumnName,
    pub index: u32,
}

// All that a Board says beside its rows.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "BoardShape")]
pub struct BoardShapeOut {
    // Of the whole roadmap, whatever the query keeps.
    pub overall: RoadmapCountsOut,
    pub up_next: ColumnShapeOut,
    pub locked: ColumnShapeOut,
    pub done: ColumnShapeOut,
    // None where the step it was asked around is not there.
    pub branch: Option<String>,
    // What an empty Board offers to clear.
    pub recovery: Vec<QueryPartOut>,
    // None where the step to be shown is not there.
    pub revealing: Option<Vec<QueryPartOut>>,
}

impl From<&Board> for BoardShapeOut {
    fn from(board: &Board) -> Self {
        let revealing = board.revealing();

        BoardShapeOut {
            overall: RoadmapCountsOut::from(board.overall()),
            up_next: ColumnShapeOut::from(board.column(StepState::Available)),
            locked: ColumnShapeOut::from(board.column(StepState::Locked)),
            done: ColumnShapeOut::from(board.column(StepState::Complete)),
            branch: board.branch().map(|step| step.as_str().to_owned()),
            recovery: board.recovery().iter().map(QueryPartOut::from).collect(),
            revealing: revealing.map(|parts| parts.iter().map(QueryPartOut::from).collect()),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ColumnShape")]
pub struct ColumnShapeOut {
    pub count: u32,
    // How many of them stand on the Board: all, or the first few while it is folded.
    pub shown: u32,
    pub is_folded: bool,
}

impl From<&BoardColumn> for ColumnShapeOut {
    fn from(column: &BoardColumn) -> Self {
        ColumnShapeOut {
            count: column.count() as u32,
            shown: column.shown() as u32,
            is_folded: column.is_folded(),
        }
    }
}

// How much a text was read as. A note is a line that nothing else fitted.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "PlanCounts")]
pub struct PlanCountsOut {
    pub steps: u32,
    pub branches: u32,
    pub done: u32,
    pub notes: u32,
}

impl From<PlanCounts> for PlanCountsOut {
    fn from(counts: PlanCounts) -> Self {
        PlanCountsOut {
            steps: counts.steps as u32,
            branches: counts.branches as u32,
            done: counts.done as u32,
            notes: counts.notes as u32,
        }
    }
}

// A step that is read and not yet written, and the column it will land in.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "LandingStep")]
pub struct LandingStepOut {
    pub name: String,
    pub hue: RoadmapHue,
    pub column: BoardColumnName,
}

impl From<&LandingStep> for LandingStepOut {
    fn from(step: &LandingStep) -> Self {
        LandingStepOut {
            name: step.label().to_owned(),
            hue: RoadmapHue::from(step.hue()),
            column: BoardColumnName::from(step.state()),
        }
    }
}

// A plan read back before a roadmap is made of it.
#[derive(uniffi::Object)]
pub struct HeldPlan(ReadPlan);

#[uniffi::export]
impl HeldPlan {
    // Empty where the plan has no name of its own.
    pub fn title(&self) -> Result<String, FailureOut> {
        FailureOut::or_read("roadmap.plan_title", || self.0.title().to_owned())
    }

    pub fn counts(&self) -> Result<PlanCountsOut, FailureOut> {
        FailureOut::or_read("roadmap.plan_counts", || {
            PlanCountsOut::from(self.0.counts())
        })
    }

    // Whether a roadmap can be made under the name typed so far, or under the plan's own where none is.
    pub fn is_named(&self, name: String) -> Result<bool, FailureOut> {
        FailureOut::or_read("roadmap.plan_is_named", || self.0.is_named(&name))
    }

    // What there is of the steps asked for, under the name typed so far, which the very first one may take.
    pub fn window(
        &self,
        name: String,
        first: u32,
        count: u32,
    ) -> Result<Vec<LandingStepOut>, FailureOut> {
        FailureOut::or_read("roadmap.plan_steps", || {
            let steps = self.0.window(&name, first as usize, count as usize);

            steps.iter().map(LandingStepOut::from).collect()
        })
    }
}

// Copied steps read into a roadmap that stands, before they are added.
#[derive(uniffi::Object)]
pub struct HeldPaste(PastedSteps);

#[uniffi::export]
impl HeldPaste {
    pub fn counts(&self) -> Result<PlanCountsOut, FailureOut> {
        FailureOut::or_read("roadmap.paste_counts", || {
            PlanCountsOut::from(self.0.counts())
        })
    }

    // What there is of the steps asked for.
    pub fn window(&self, first: u32, count: u32) -> Result<Vec<LandingStepOut>, FailureOut> {
        FailureOut::or_read("roadmap.paste_steps", || {
            let steps = self.0.landing().iter().skip(first as usize).take(count as usize);

            steps.map(LandingStepOut::from).collect()
        })
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "StepLossesRead")]
pub struct StepLossesReadOut {
    // None where they could not be read.
    pub losses: Option<StepLossesOut>,
    pub turn: TurnOut,
}

// What goes with the steps that are to be deleted, for the question to say.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "StepLosses")]
pub struct StepLossesOut {
    // Those of the steps chosen that still stand.
    pub steps: u32,
    // They are all that the roadmap starts with, so their delete is refused.
    pub keeps_start: bool,
    // The roadmaps they own, which go with them.
    pub owned: Vec<OwnedRoadmapOut>,
    pub notes: u32,
    pub subtasks: u32,
    pub links: u32,
    // None while a roadmap that may hold one is still on its way.
    pub openers: Option<OpenersOut>,
    // Something typed on one of their pages was never saved.
    pub loses_words: bool,
}

impl From<&StepLosses> for StepLossesOut {
    fn from(losses: &StepLosses) -> Self {
        let beside = losses.beside();

        StepLossesOut {
            steps: losses.steps() as u32,
            keeps_start: losses.keeps_start(),
            owned: losses.owned().iter().map(OwnedRoadmapOut::from).collect(),
            notes: beside.notes as u32,
            subtasks: beside.subtasks as u32,
            links: beside.links as u32,
            openers: losses.openers().map(OpenersOut::from),
            loses_words: losses.loses_words(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "OwnedRoadmap")]
pub struct OwnedRoadmapOut {
    pub title: Option<String>,
    // None of one still on its way.
    pub steps: Option<u32>,
}

impl From<&OwnedRoadmap> for OwnedRoadmapOut {
    fn from(owned: &OwnedRoadmap) -> Self {
        OwnedRoadmapOut {
            title: owned.title().map(str::to_owned),
            steps: owned.steps().map(|steps| steps as u32),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "RoadmapLossesRead")]
pub struct RoadmapLossesReadOut {
    // None where they could not be read.
    pub losses: Option<RoadmapLossesOut>,
    pub turn: TurnOut,
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapLosses")]
pub struct RoadmapLossesOut {
    // None while a roadmap that may hold one is still on its way.
    pub openers: Option<OpenersOut>,
    // Something typed on a step's page of it was never saved.
    pub loses_words: bool,
}

impl From<&RoadmapLosses> for RoadmapLossesOut {
    fn from(losses: &RoadmapLosses) -> Self {
        RoadmapLossesOut {
            openers: losses.openers().map(OpenersOut::from),
            loses_words: losses.loses_words(),
        }
    }
}

// The steps elsewhere that open a roadmap which goes. They go too, as soon as the service hears of it.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapOpeners")]
pub struct OpenersOut {
    pub steps: u32,
    // The titles of the roadmaps that hold them, as they are listed, and none of a hidden one.
    pub roadmaps: Vec<Option<String>>,
    // One of them opens a roadmap under the one that goes, and not that one.
    pub opens_under: bool,
}

impl From<&Openers> for OpenersOut {
    fn from(openers: &Openers) -> Self {
        OpenersOut {
            steps: openers.steps() as u32,
            roadmaps: openers.roadmaps().to_vec(),
            opens_under: openers.opens_under(),
        }
    }
}

// A step as a person left its form.
#[derive(uniffi::Record)]
#[uniffi(name = "TypedStep")]
pub struct TypedStepIo {
    pub step: NewStepIo,
    pub name: String,
    pub description: String,
    // What is written in the list of its links and is none of them yet.
    pub line: String,
}

impl TypedStepIo {
    pub(crate) fn typed(self) -> Option<TypedStep> {
        let typed = TypedStep::new(self.step.chosen()?, self.name, self.description);

        Some(typed.with_line(self.line))
    }
}

impl From<&TypedStep> for TypedStepIo {
    fn from(typed: &TypedStep) -> Self {
        TypedStepIo {
            step: NewStepIo::from(typed.step()),
            name: typed.name().to_owned(),
            description: typed.description().to_owned(),
            line: typed.line().to_owned(),
        }
    }
}

// A step that is still to be made, with what was chosen of its places so far.
#[derive(uniffi::Record)]
#[uniffi(name = "NewStep")]
pub struct NewStepIo {
    // One that was minted for it.
    pub id: String,
    // None where the person chose no kind.
    pub hue: Option<RoadmapHue>,
    pub requires: Vec<String>,
    pub opens: Vec<String>,
    // The roadmap it opens.
    pub roadmap: Option<String>,
    pub links: Vec<NewLinkIo>,
}

impl NewStepIo {
    pub(crate) fn chosen(self) -> Option<NewStep> {
        let roadmap = self.roadmap.map(|roadmap| TreeId::new(&roadmap)).transpose().ok()?;
        let links = self.links.into_iter().map(|link| Link::new(link.url, link.title));

        let step = NewStep::new(StepId::new(&self.id).ok()?)
            .with_hue(self.hue.map_or(NewStep::HUE, Hue::from))
            .with_requires(step_ids(&self.requires)?)
            .with_opens(step_ids(&self.opens)?)
            .with_roadmap(roadmap)
            .with_links(links.collect());
        Some(step)
    }
}

impl From<&NewStep> for NewStepIo {
    fn from(step: &NewStep) -> Self {
        let ids = |steps: &[StepId]| steps.iter().map(|step| step.as_str().to_owned()).collect();
        let links = step.links().iter().map(|link| NewLinkIo {
            url: link.url().to_owned(),
            title: link.label().to_owned(),
        });

        NewStepIo {
            id: step.id().as_str().to_owned(),
            hue: Some(RoadmapHue::from(step.hue())),
            requires: ids(step.requires()),
            opens: ids(step.opens()),
            roadmap: step.roadmap().map(|roadmap| roadmap.text()),
            links: links.collect(),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "NewLink")]
pub struct NewLinkIo {
    pub url: String,
    pub title: String,
}

#[derive(uniffi::Enum)]
#[uniffi(name = "StepMark")]
pub enum StepMarkIn {
    Complete,
    // Done before what it follows, by the person's word.
    CompleteOutOfOrder,
    Reset,
}

impl From<StepMarkIn> for StepMark {
    fn from(mark: StepMarkIn) -> Self {
        match mark {
            StepMarkIn::Complete => StepMark::Complete {
                out_of_order: false,
            },
            StepMarkIn::CompleteOutOfOrder => StepMark::Complete { out_of_order: true },
            StepMarkIn::Reset => StepMark::Reset,
        }
    }
}

// What an act made, by the ids it gave.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "RoadmapMade")]
pub enum MadeOut {
    Nothing,
    Roadmap { id: String },
    Steps { ids: Vec<String> },
    Kind { id: String },
    Folder { id: String },
}

impl From<&()> for MadeOut {
    fn from(_: &()) -> Self {
        MadeOut::Nothing
    }
}

impl From<&TreeId> for MadeOut {
    fn from(tree: &TreeId) -> Self {
        MadeOut::Roadmap { id: tree.text() }
    }
}

impl From<&StepId> for MadeOut {
    fn from(step: &StepId) -> Self {
        MadeOut::Steps {
            ids: vec![step.as_str().to_owned()],
        }
    }
}

impl From<&KindId> for MadeOut {
    fn from(kind: &KindId) -> Self {
        MadeOut::Kind {
            id: kind.as_str().to_owned(),
        }
    }
}

impl From<&FolderId> for MadeOut {
    fn from(folder: &FolderId) -> Self {
        MadeOut::Folder { id: folder.text() }
    }
}

impl From<&Vec<StepId>> for MadeOut {
    fn from(steps: &Vec<StepId>) -> Self {
        MadeOut::Steps {
            ids: steps.iter().map(|step| step.as_str().to_owned()).collect(),
        }
    }
}

// What is wrong with a text.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "TextFault")]
pub enum TextFaultOut {
    Blank,
    TooLong,
    // It holds a character that is no text.
    NoText,
}

impl From<&TextError> for TextFaultOut {
    fn from(error: &TextError) -> Self {
        match error {
            TextError::Blank => TextFaultOut::Blank,
            TextError::TooLong { .. } => TextFaultOut::TooLong,
            TextError::Nul => TextFaultOut::NoText,
        }
    }
}

// What a roadmap holds no more of.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "RoadmapPart")]
pub enum RoadmapPartOut {
    Steps,
    Links,
    Kinds,
}

impl From<Capacity> for RoadmapPartOut {
    fn from(capacity: Capacity) -> Self {
        match capacity {
            Capacity::Steps => RoadmapPartOut::Steps,
            Capacity::Edges => RoadmapPartOut::Links,
            Capacity::Kinds => RoadmapPartOut::Kinds,
        }
    }
}

// Why an act was not done, for the screen to say. A place counts from none among the steps or the kinds brought at once.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "RoadmapRefusal")]
pub enum RoadmapRefusalOut {
    StepGone {
        step: String,
    },
    // What was made under the id before stands, or was deleted since.
    StepTaken {
        step: String,
    },
    RoadmapTaken {
        id: String,
    },
    // It is as done as the roadmap it opens, and takes no mark.
    OpensRoadmap {
        step: String,
    },
    // The steps are all that the roadmap starts with, and it keeps one.
    KeepsStart,
    // It goes with the step that owns it.
    OwnedByStep,
    Full {
        part: RoadmapPartOut,
    },
    Loop,
    HueWorn {
        hue: RoadmapHue,
    },
    Name {
        fault: TextFaultOut,
    },
    Guide {
        fault: TextFaultOut,
    },
    KindGone {
        kind: String,
    },
    // Steps wear it, so it stays.
    KindWorn {
        kind: String,
    },
    KindText {
        place: u32,
        fault: TextFaultOut,
    },
    StepName {
        place: u32,
        fault: TextFaultOut,
    },
    StepDescription {
        place: u32,
        fault: TextFaultOut,
    },
    StepIcon {
        place: u32,
        fault: TextFaultOut,
    },
    StepLinks {
        place: u32,
    },
    // What was typed on a step's page.
    PageText {
        part: PagePartOut,
        fault: TextFaultOut,
    },
    // There is no room for one more link.
    LinksFull,
    // What was typed for a link is no address of the web.
    NoAddress,
    // The line typed over says something else since, which is what stands now.
    Overtaken {
        now: String,
    },
    // The step comes before the one it would follow.
    ClosesLoop {
        step: String,
    },
    // The roadmap that a step was to open was deleted, or never was.
    RoadmapGone {
        id: String,
    },
    // It leads back to the roadmap the step stands in.
    LeadsBack {
        id: String,
        reason: LeadsBackOut,
    },
    FolderName {
        fault: TextFaultOut,
    },
    // It was deleted elsewhere.
    FolderGone {
        id: String,
    },
    // Another folder has the name, spelled as it says.
    FolderNameTaken {
        holder: String,
    },
    FoldersFull,
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "StepPagePart")]
pub enum PagePartOut {
    Name,
    Icon,
    Description,
    Note,
    Subtask,
    LinkAddress,
    LinkTitle,
}

impl RoadmapRefusalOut {
    fn on_page(error: &WordsError) -> RoadmapRefusalOut {
        let (part, error) = match error {
            WordsError::Label(error) => (PagePartOut::Name, error),
            WordsError::Icon(error) => (PagePartOut::Icon, error),
            WordsError::Description(error) => (PagePartOut::Description, error),
            WordsError::Note(error) => (PagePartOut::Note, error),
            WordsError::Subtask(error) => (PagePartOut::Subtask, error),
            WordsError::OwnLinkUrl(error) | WordsError::Links(LinksError::Url { error, .. }) => {
                (PagePartOut::LinkAddress, error)
            }
            WordsError::OwnLinkTitle(error)
            | WordsError::Links(LinksError::Label { error, .. }) => (PagePartOut::LinkTitle, error),
            WordsError::Links(LinksError::TooMany { .. }) => return RoadmapRefusalOut::LinksFull,
            WordsError::Links(LinksError::NotShown { .. } | LinksError::Repeated { .. })
            | WordsError::NotAnAddress => return RoadmapRefusalOut::NoAddress,
        };

        RoadmapRefusalOut::PageText {
            part,
            fault: TextFaultOut::from(error),
        }
    }
}

impl From<&Refusal> for RoadmapRefusalOut {
    fn from(refusal: &Refusal) -> Self {
        match refusal {
            Refusal::Gone(step) => RoadmapRefusalOut::StepGone {
                step: step.as_str().to_owned(),
            },
            Refusal::Taken(step) => RoadmapRefusalOut::StepTaken {
                step: step.as_str().to_owned(),
            },
            Refusal::TakenRoadmap(tree) => RoadmapRefusalOut::RoadmapTaken { id: tree.text() },
            Refusal::OpensRoadmap(step) => RoadmapRefusalOut::OpensRoadmap {
                step: step.as_str().to_owned(),
            },
            Refusal::KeepsStart => RoadmapRefusalOut::KeepsStart,
            Refusal::OwnedByStep(_) => RoadmapRefusalOut::OwnedByStep,
            Refusal::Full(capacity) => RoadmapRefusalOut::Full {
                part: RoadmapPartOut::from(*capacity),
            },
            Refusal::Loop { .. } => RoadmapRefusalOut::Loop,
            Refusal::HueWorn { hue, .. } => RoadmapRefusalOut::HueWorn {
                hue: RoadmapHue::from(*hue),
            },
            Refusal::Title(error) => RoadmapRefusalOut::Name {
                fault: TextFaultOut::from(error),
            },
            Refusal::Guide(error) => RoadmapRefusalOut::Guide {
                fault: TextFaultOut::from(error),
            },
            Refusal::GoneKind(kind) => RoadmapRefusalOut::KindGone {
                kind: kind.as_str().to_owned(),
            },
            Refusal::KindWorn(kind) => RoadmapRefusalOut::KindWorn {
                kind: kind.as_str().to_owned(),
            },
            Refusal::Kind { place, error } => RoadmapRefusalOut::KindText {
                place: *place as u32,
                fault: TextFaultOut::from(error),
            },
            Refusal::Words(error) => RoadmapRefusalOut::on_page(error),
            Refusal::Overtaken { now } => RoadmapRefusalOut::Overtaken { now: now.clone() },
            Refusal::ClosesLoop(step) => RoadmapRefusalOut::ClosesLoop {
                step: step.as_str().to_owned(),
            },
            Refusal::GoneRoadmap(tree) => RoadmapRefusalOut::RoadmapGone { id: tree.text() },
            Refusal::LeadsBack { tree, reason } => RoadmapRefusalOut::LeadsBack {
                id: tree.text(),
                reason: LeadsBackOut::from(*reason),
            },
            Refusal::FolderName(error) => RoadmapRefusalOut::FolderName {
                fault: TextFaultOut::from(error),
            },
            Refusal::GoneFolder(folder) => RoadmapRefusalOut::FolderGone { id: folder.text() },
            Refusal::TakenFolderName { holder_name } => RoadmapRefusalOut::FolderNameTaken {
                holder: holder_name.clone(),
            },
            Refusal::FullOfFolders => RoadmapRefusalOut::FoldersFull,
            Refusal::Step { place, error } => {
                let place = *place as u32;
                match error {
                    WordsError::Label(error) => RoadmapRefusalOut::StepName {
                        place,
                        fault: TextFaultOut::from(error),
                    },
                    WordsError::Description(error) => RoadmapRefusalOut::StepDescription {
                        place,
                        fault: TextFaultOut::from(error),
                    },
                    WordsError::Icon(error) => RoadmapRefusalOut::StepIcon {
                        place,
                        fault: TextFaultOut::from(error),
                    },
                    WordsError::Links(_)
                    | WordsError::Note(_)
                    | WordsError::Subtask(_)
                    | WordsError::OwnLinkUrl(_)
                    | WordsError::OwnLinkTitle(_)
                    | WordsError::NotAnAddress => RoadmapRefusalOut::StepLinks { place },
                }
            }
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "RoadmapEnd")]
pub enum RoadmapEndOut {
    Done { made: MadeOut },
    Refused { refusal: RoadmapRefusalOut },
    NotWritten,
    // Whether it was written shows once the roadmaps are read again.
    NotKnown,
}

#[derive(uniffi::Record)]
#[uniffi(name = "RoadmapAnswer")]
pub struct RoadmapAnswerOut {
    pub end: RoadmapEndOut,
    pub turn: TurnOut,
}

impl RoadmapAnswerOut {
    // The app hands back ids it was given, so one that cannot be is a mistake of its own.
    pub fn or_mistaken<M>(
        call: &'static str,
        act: impl FnOnce() -> Option<Answer<Refusal, M>>,
    ) -> RoadmapAnswerOut
    where
        for<'m> MadeOut: From<&'m M>,
    {
        let answered = Entry::new().run(CallName::new(call), || {
            act().map(|answer| RoadmapAnswerOut::from(&answer))
        });
        let turn = match answered {
            Ok(Some(answer)) => return answer,
            Ok(None) => Turn::default(),
            Err(report) => Turn::default().with_report(report),
        };

        RoadmapAnswerOut {
            end: RoadmapEndOut::NotWritten,
            turn: TurnOut::from(&turn),
        }
    }
}

impl<M> From<&Answer<Refusal, M>> for RoadmapAnswerOut
where
    for<'m> MadeOut: From<&'m M>,
{
    fn from(answer: &Answer<Refusal, M>) -> Self {
        let end = match answer.end() {
            End::Done(made) => RoadmapEndOut::Done {
                made: MadeOut::from(made),
            },
            End::Refused(refusal) => RoadmapEndOut::Refused {
                refusal: RoadmapRefusalOut::from(refusal),
            },
            End::NotWritten => RoadmapEndOut::NotWritten,
            End::NotKnown => RoadmapEndOut::NotKnown,
        };

        RoadmapAnswerOut {
            end,
            turn: TurnOut::from(answer.turn()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;
    use std::{env, fs, process};

    use device_roadmap::step::draft::StepDraft;

    use super::*;
    use crate::device::DeviceStartIn;
    use crate::roadmap_step::{LinkedSideIn, LinkedStepIn, StepDraftIo, TypedWordsIo};

    #[test]
    fn every_hue_and_every_column_comes_back_from_kotlin_as_it_went() {
        for hue in Hue::palette() {
            assert_eq!(Hue::from(RoadmapHue::from(hue)), hue);
        }

        for state in [StepState::Available, StepState::Locked, StepState::Complete] {
            assert_eq!(StepState::from(BoardColumnName::from(state)), state);
        }
    }

    #[test]
    fn the_limits_are_the_last_values_that_are_taken() {
        let limits = roadmap_limits();
        let text = |length: u32| "a".repeat(length as usize);

        assert!(TreeTitle::new(&text(limits.name_length)).is_ok());
        assert!(TreeTitle::new(&text(limits.name_length + 1)).is_err());
        assert!(StepLabel::new(&text(limits.step_name_length)).is_ok());
        assert!(StepLabel::new(&text(limits.step_name_length + 1)).is_err());
        assert!(StepDescription::new(&text(limits.description_length)).is_ok());
        assert!(StepDescription::new(&text(limits.description_length + 1)).is_err());
        assert!(SentFolderName::new(&text(limits.folder_name_length)).is_ok());
        assert!(SentFolderName::new(&text(limits.folder_name_length + 1)).is_err());
    }

    #[test]
    fn a_text_refused_says_of_which_step_it_is_and_what_is_wrong_with_it() {
        let refused =
            |error: WordsError| RoadmapRefusalOut::from(&Refusal::Step { place: 2, error });

        let too_long = TextError::TooLong {
            chars: 201,
            max_chars: 200,
        };
        let expected = RoadmapRefusalOut::StepName {
            place: 2,
            fault: TextFaultOut::TooLong,
        };
        assert_eq!(refused(WordsError::Label(too_long)), expected);

        let expected = RoadmapRefusalOut::StepDescription {
            place: 2,
            fault: TextFaultOut::NoText,
        };
        assert_eq!(refused(WordsError::Description(TextError::Nul)), expected);
    }

    #[test]
    #[ignore = "it measures, and only a release build tells anything"]
    fn the_time_the_calls_of_a_board_take_is_told() {
        let root = env::temp_dir().join(format!("android_roadmap_{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        let folder = root.to_str().unwrap().to_owned();
        let device = Device::new(DeviceStartIn {
            backed_up: folder.clone(),
            left_out: folder,
            is_present: true,
            boot: "first boot".to_owned(),
            app_version: "1.0.0".to_owned(),
            zone_tables: "/usr/share/zoneinfo".to_owned(),
        });
        let list = || device.roadmaps().roadmaps.unwrap();
        let plant = |steps: usize| {
            let lines = (1..steps).map(|step| match step % 4 {
                1 => format!("- Task {step}\n"),
                _ => format!("  - Task {step}\n"),
            });
            let lines: String = lines.collect();
            let started = Instant::now();
            let plan = read_plan(format!("# Roadmap of {steps}\n\n{lines}")).unwrap();
            let read = started.elapsed();
            let RoadmapEndOut::Done {
                made: MadeOut::Roadmap { id },
            } = device.mint_roadmap_id(list()).end
            else {
                panic!("no id was minted");
            };
            let answer = device.create_roadmap(list(), id, plan, String::new(), None);
            println!(
                "a plan of {steps} read in {read:?}, made in {:?}",
                started.elapsed()
            );
            match answer.end {
                RoadmapEndOut::Done {
                    made: MadeOut::Roadmap { id },
                } => id,
                RoadmapEndOut::Done { .. }
                | RoadmapEndOut::Refused { .. }
                | RoadmapEndOut::NotWritten
                | RoadmapEndOut::NotKnown => panic!("no roadmap was made"),
            }
        };
        let big = plant(5000);
        for other in 1..20 {
            plant(100 + other);
        }

        let open = || {
            let started = Instant::now();
            let read = device.open_roadmap(big.clone());
            println!("opened in {:?}", started.elapsed());
            match read.roadmap {
                AskedRoadmapOut::Open { roadmap } => roadmap,
                AskedRoadmapOut::Missing
                | AskedRoadmapOut::OnItsWay { .. }
                | AskedRoadmapOut::NotRead => {
                    panic!("it is not open")
                }
            }
        };
        let query = |words: &str| BoardQueryIn {
            order: BoardOrderIn::Nearest,
            hues: Vec::new(),
            words: words.to_owned(),
            branch: None,
            is_done_expanded: false,
            revealed: None,
        };
        let mark = |roadmap: &Arc<HeldRoadmap>| {
            let board = roadmap.board(query("")).unwrap();
            let next = board.window(BoardColumnName::UpNext, 0, 1).unwrap().remove(0);
            device.mark_step(roadmap.clone(), next.id, StepMarkIn::Complete);
        };
        let roadmap = open();
        let started = Instant::now();
        let mut graph = device.roadmap_graph(roadmap, None).graph.unwrap();
        println!("the Graph seated in {:?}", started.elapsed());
        let started = Instant::now();
        let seats = graph.picture().unwrap().seats().unwrap();
        println!(
            "{} bytes of seats in {:?}",
            seats.seats.len(),
            started.elapsed()
        );
        for _ in 0..3 {
            println!("- after a mark");
            mark(&open());
            let roadmap = open();

            let started = Instant::now();
            graph = device.roadmap_graph(roadmap.clone(), Some(graph)).graph.unwrap();
            println!("the Graph in the same seats in {:?}", started.elapsed());
            let started = Instant::now();
            let board = roadmap.board(query("")).unwrap();
            println!("the Board in {:?}", started.elapsed());
            let started = Instant::now();
            let rows = board.window(BoardColumnName::Locked, 2000, 50).unwrap();
            println!("a window of {} in {:?}", rows.len(), started.elapsed());
            let started = Instant::now();
            roadmap.board(query("task 49")).unwrap();
            println!("found in {:?}", started.elapsed());

            println!("- after a mark and then the list");
            mark(&roadmap);
            let started = Instant::now();
            assert_eq!(list().count().unwrap(), 20);
            println!("the list in {:?}", started.elapsed());
            let started = Instant::now();
            list();
            println!("the list again in {:?}", started.elapsed());
            let roadmap = open();
            let started = Instant::now();
            device.openable_roadmaps(roadmap.clone()).roadmaps.unwrap();
            println!("what a step may open in {:?}", started.elapsed());
            let started = Instant::now();
            let zone = "Europe/Berlin".to_owned();
            device.roadmap_activity(roadmap.clone(), None, zone).days.unwrap();
            println!("what happened in {:?}", started.elapsed());
            let started = Instant::now();
            device.step_losses(roadmap, vec![rows[0].id.clone()]);
            println!("what goes with a step in {:?}", started.elapsed());

            println!("- on a step's page");
            let roadmap = open();
            let started = Instant::now();
            let page = roadmap.step_page(rows[0].id.clone()).unwrap().unwrap();
            println!("the page in {:?}", started.elapsed());
            let started = Instant::now();
            let words = String::new();
            let step = page.step.id.clone();
            let big = LinkedStepIn::Standing { step };
            let choices = roadmap.choices(big, LinkedSideIn::Requires, words, vec![]);
            choices.unwrap().unwrap().window(0, 50).unwrap();
            println!("the steps it may follow in {:?}", started.elapsed());
            let typed = |text: &str, over: &str| {
                let (text, over) = (text.to_owned(), over.to_owned());
                Some(TypedWordsIo { text, over })
            };
            let draft = StepDraftIo {
                name: typed("Renamed task", &page.step.name),
                description: typed("Its words", &page.description),
                note: typed("A note", &page.note),
                line: None,
                waiting: Vec::new(),
            };
            let started = Instant::now();
            device.keep_step_draft(roadmap.clone(), page.step.id.clone(), draft.clone());
            println!("a draft kept in {:?}", started.elapsed());
            let started = Instant::now();
            device.save_step(
                roadmap,
                page.step.id,
                draft,
                StepDraftIo::from(&StepDraft::default()),
            );
            println!("a step saved in {:?}", started.elapsed());
            open();
            println!("and to the new rows in {:?}", started.elapsed());
        }
        fs::remove_dir_all(&root).unwrap();
    }
}
