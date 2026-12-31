use std::error::Error;
use std::fmt;

use device_kit::acts::Undrafted;
use product_roadmap::errors::{
    AccountError, Capacity, FolderError, FolderRefusal, LinksError, RoadmapError, TextError,
};
use product_roadmap::ids::{FolderId, KindId, StepId, TreeId};
use product_roadmap::reads::leads_back::LeadsBack;
use product_roadmap::records::Hue;
use sync_replica::errors::FrameFault;
use sync_replica_sqlite::errors::TurnError;

// The rule a stored record breaks, so that no roadmap can be made of it. A step's id is made of its name, so it quotes none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    Id {
        type_name: &'static str,
    },
    Field {
        type_name: &'static str,
        field: &'static str,
    },
    Repeated,
}

impl fmt::Display for Unreadable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unreadable::Id { type_name } => {
                write!(
                    formatter,
                    "a stored {type_name} has an id no {type_name} takes"
                )
            }
            Unreadable::Field { type_name, field } => {
                write!(
                    formatter,
                    "a stored {type_name} holds a {field} it cannot have"
                )
            }
            Unreadable::Repeated => formatter.write_str("two stored records are one and the same"),
        }
    }
}

impl Error for Unreadable {}

impl From<RoadmapError> for Unreadable {
    fn from(error: RoadmapError) -> Unreadable {
        match error {
            RoadmapError::DuplicateStep(_)
            | RoadmapError::DuplicateEdge { .. }
            | RoadmapError::DuplicateKind(_)
            | RoadmapError::DuplicateMark(_)
            | RoadmapError::DuplicatePointer(_) => Unreadable::Repeated,
        }
    }
}

impl From<FolderError> for Unreadable {
    fn from(error: FolderError) -> Unreadable {
        match error {
            FolderError::DuplicateFolder(_) => Unreadable::Repeated,
        }
    }
}

impl From<AccountError> for Unreadable {
    fn from(error: AccountError) -> Unreadable {
        match error {
            AccountError::DuplicateTree(_)
            | AccountError::DuplicateRoadmap(_)
            | AccountError::RoadmapWithoutTree(_) => Unreadable::Repeated,
        }
    }
}

// Why a reading stopped: the store did not answer, or a record it holds cannot be read.
#[derive(Clone, Debug, PartialEq)]
pub enum ReadingError {
    Turn(TurnError),
    Unreadable(Unreadable),
}

impl ReadingError {
    // What a function of the store answers: a record that cannot be read is an answer, and a store that failed is none.
    pub fn answered<A>(read: Result<A, ReadingError>) -> Result<Result<A, Unreadable>, TurnError> {
        match read {
            Ok(answer) => Ok(Ok(answer)),
            Err(ReadingError::Unreadable(unreadable)) => Ok(Err(unreadable)),
            Err(ReadingError::Turn(error)) => Err(error),
        }
    }
}

impl From<TurnError> for ReadingError {
    fn from(error: TurnError) -> ReadingError {
        ReadingError::Turn(error)
    }
}

impl From<FrameFault> for ReadingError {
    fn from(fault: FrameFault) -> ReadingError {
        ReadingError::Turn(TurnError::from(fault))
    }
}

impl From<Unreadable> for ReadingError {
    fn from(unreadable: Unreadable) -> ReadingError {
        ReadingError::Unreadable(unreadable)
    }
}

// The part of what a person said of a step that breaks a bound of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WordsError {
    Label(TextError),
    Icon(TextError),
    Description(TextError),
    Links(LinksError),
    Note(TextError),
    Subtask(TextError),
    OwnLinkUrl(TextError),
    OwnLinkTitle(TextError),
    // What was typed for a link is no address of the web.
    NotAnAddress,
}

impl fmt::Display for WordsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WordsError::Label(error) => write!(formatter, "the step's label {error}"),
            WordsError::Icon(error) => write!(formatter, "the step's icon {error}"),
            WordsError::Description(error) => write!(formatter, "the step's description {error}"),
            WordsError::Links(error) => error.fmt(formatter),
            WordsError::Note(error) => write!(formatter, "the step's note {error}"),
            WordsError::Subtask(error) => write!(formatter, "the subtask {error}"),
            WordsError::OwnLinkUrl(error) => write!(formatter, "the link's address {error}"),
            WordsError::OwnLinkTitle(error) => write!(formatter, "the link's title {error}"),
            WordsError::NotAnAddress => formatter.write_str("the link has no address of the web"),
        }
    }
}

impl Error for WordsError {}

// Why an act is not done, told before anything is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    // The roadmap never held the step, or does not draw it where the act needs it.
    Gone(StepId),
    Taken(StepId),
    TakenRoadmap(TreeId),
    OpensRoadmap(StepId),
    // The roadmap a step was to open is there no more.
    GoneRoadmap(TreeId),
    // It would lead back to the roadmap the step stands in.
    LeadsBack { tree: TreeId, reason: LeadsBack },
    // The steps chosen are all that a roadmap starts with, and it keeps one.
    KeepsStart,
    // It goes with the step that owns it, and never by itself.
    OwnedByStep(TreeId),
    Full(Capacity),
    // A link of the steps brought, by its place among them, closes a loop.
    Loop { link: usize },
    HueWorn { place: usize, hue: Hue },
    Title(TextError),
    Guide(TextError),
    // The roadmap never held the kind, or draws it no more.
    GoneKind(KindId),
    // Steps wear it, so it stays.
    KindWorn(KindId),
    // A kind or a step of those brought, by its place among them.
    Kind { place: usize, error: TextError },
    Step { place: usize, error: WordsError },
    // What was typed on a step's page.
    Words(WordsError),
    // The line that was typed over says something else since. Both stand, and the person chooses.
    Overtaken { now: String },
    // The step comes before the one it would follow, or is that one.
    ClosesLoop(StepId),
    FolderName(TextError),
    // The person has no such folder, or no more.
    GoneFolder(FolderId),
    // Another folder has the name, spelled as it says.
    TakenFolderName { holder_name: String },
    FullOfFolders,
}

// Why an act came to no decision.
#[derive(Clone, Debug, PartialEq)]
pub enum ActError {
    Turn(TurnError),
    Unreadable(Unreadable),
    Refused(Refusal),
}

impl ActError {
    // Why an act drafts nothing. A store that failed is no reason of the act's, and ends its turn.
    pub fn undrafted(self) -> Result<Undrafted<Refusal, Unreadable>, TurnError> {
        match self {
            ActError::Refused(refusal) => Ok(Undrafted::Refused(refusal)),
            ActError::Unreadable(unreadable) => Ok(Undrafted::Unreadable(unreadable)),
            ActError::Turn(error) => Err(error),
        }
    }
}

impl From<ReadingError> for ActError {
    fn from(error: ReadingError) -> ActError {
        match error {
            ReadingError::Turn(error) => ActError::Turn(error),
            ReadingError::Unreadable(unreadable) => ActError::Unreadable(unreadable),
        }
    }
}

impl From<TurnError> for ActError {
    fn from(error: TurnError) -> ActError {
        ActError::Turn(error)
    }
}

impl From<FrameFault> for ActError {
    fn from(fault: FrameFault) -> ActError {
        ActError::Turn(TurnError::from(fault))
    }
}

impl From<Unreadable> for ActError {
    fn from(unreadable: Unreadable) -> ActError {
        ActError::Unreadable(unreadable)
    }
}

impl From<FolderRefusal> for Refusal {
    fn from(refusal: FolderRefusal) -> Refusal {
        match refusal {
            FolderRefusal::NoSuchFolder(folder) => Refusal::GoneFolder(folder),
            FolderRefusal::NameTaken { holder_name, .. } => {
                Refusal::TakenFolderName { holder_name }
            }
            FolderRefusal::Capacity { .. } => Refusal::FullOfFolders,
            FolderRefusal::NotARoot { tree, .. } => Refusal::OwnedByStep(tree),
        }
    }
}

impl From<WordsError> for Refusal {
    fn from(error: WordsError) -> Refusal {
        Refusal::Words(error)
    }
}

impl From<Refusal> for ActError {
    fn from(refusal: Refusal) -> ActError {
        ActError::Refused(refusal)
    }
}
