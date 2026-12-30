use std::fmt;

use device_coach::call::AbilityRefusal;

use crate::errors::Refusal;

// Why a call of Coach's is refused, by the codes its profile has a sentence for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusalCode {
    InvalidInput,
    RoadmapUnavailable,
    UnknownRoadmap,
    RoadmapNotReady,
    NotOwner,
    OutOfScope,
    OverLimit,
    UnknownStep,
    ClosesCycle,
    TakesEveryStart,
    UnknownKind,
    AddressNotAllowed,
    OpensRoadmap,
    StepLocked,
    HueTaken,
    RoadmapChanged,
    NoChange,
    NotRead,
    NoDraft,
    OneProposal,
}

impl RefusalCode {
    pub fn all() -> [RefusalCode; 20] {
        [
            RefusalCode::InvalidInput,
            RefusalCode::RoadmapUnavailable,
            RefusalCode::UnknownRoadmap,
            RefusalCode::RoadmapNotReady,
            RefusalCode::NotOwner,
            RefusalCode::OutOfScope,
            RefusalCode::OverLimit,
            RefusalCode::UnknownStep,
            RefusalCode::ClosesCycle,
            RefusalCode::TakesEveryStart,
            RefusalCode::UnknownKind,
            RefusalCode::AddressNotAllowed,
            RefusalCode::OpensRoadmap,
            RefusalCode::StepLocked,
            RefusalCode::HueTaken,
            RefusalCode::RoadmapChanged,
            RefusalCode::NoChange,
            RefusalCode::NotRead,
            RefusalCode::NoDraft,
            RefusalCode::OneProposal,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            RefusalCode::InvalidInput => "invalid-input",
            RefusalCode::RoadmapUnavailable => "roadmap-unavailable",
            RefusalCode::UnknownRoadmap => "unknown-roadmap",
            RefusalCode::RoadmapNotReady => "roadmap-not-ready",
            RefusalCode::NotOwner => "not-owner",
            RefusalCode::OutOfScope => "out-of-scope",
            RefusalCode::OverLimit => "over-limit",
            RefusalCode::UnknownStep => "unknown-step",
            RefusalCode::ClosesCycle => "closes-cycle",
            RefusalCode::TakesEveryStart => "takes-every-start",
            RefusalCode::UnknownKind => "unknown-kind",
            RefusalCode::AddressNotAllowed => "address-not-allowed",
            RefusalCode::OpensRoadmap => "opens-roadmap",
            RefusalCode::StepLocked => "step-locked",
            RefusalCode::HueTaken => "hue-taken",
            RefusalCode::RoadmapChanged => "roadmap-changed",
            RefusalCode::NoChange => "no-change",
            RefusalCode::NotRead => "not-read",
            RefusalCode::NoDraft => "no-draft",
            RefusalCode::OneProposal => "one-proposal",
        }
    }
}

// The same rules stand behind each act a person does by hand, so what refuses one has a code here.
impl From<&Refusal> for RefusalCode {
    fn from(refusal: &Refusal) -> RefusalCode {
        match refusal {
            Refusal::Gone(_) => RefusalCode::UnknownStep,
            Refusal::OpensRoadmap(_) => RefusalCode::OpensRoadmap,
            Refusal::GoneRoadmap(_) => RefusalCode::UnknownRoadmap,
            Refusal::Full(_) => RefusalCode::OverLimit,
            Refusal::KeepsStart => RefusalCode::TakesEveryStart,
            Refusal::Loop { .. } | Refusal::ClosesLoop(_) => RefusalCode::ClosesCycle,
            Refusal::HueWorn { .. } => RefusalCode::HueTaken,
            Refusal::GoneKind(_) => RefusalCode::UnknownKind,
            Refusal::Taken(_) | Refusal::TakenRoadmap(_) | Refusal::Overtaken { .. } => {
                RefusalCode::RoadmapChanged
            }
            Refusal::LeadsBack { .. }
            | Refusal::OwnedByStep(_)
            | Refusal::KindWorn(_)
            | Refusal::Title(_)
            | Refusal::Guide(_)
            | Refusal::Kind { .. }
            | Refusal::Step { .. }
            | Refusal::Words(_)
            | Refusal::FolderName(_)
            | Refusal::GoneFolder(_)
            | Refusal::TakenFolderName { .. }
            | Refusal::FullOfFolders => RefusalCode::InvalidInput,
        }
    }
}

// A call refused, and what the rule that failed is about: a step, a kind or a roadmap, by the id the model gave. Of a set of changes, it is the one at a place.
#[derive(Clone, PartialEq, Eq)]
pub struct CoachRefusal {
    code: RefusalCode,
    about: Option<Box<str>>,
    at: Option<usize>,
}

impl CoachRefusal {
    pub fn new(code: RefusalCode) -> CoachRefusal {
        CoachRefusal {
            code,
            about: None,
            at: None,
        }
    }

    pub fn naming(code: RefusalCode, about: &str) -> CoachRefusal {
        CoachRefusal {
            code,
            about: Some(about.into()),
            at: None,
        }
    }

    pub fn with_place(self, at: usize) -> CoachRefusal {
        CoachRefusal {
            at: Some(at),
            ..self
        }
    }

    pub fn code(&self) -> RefusalCode {
        self.code
    }

    pub fn about(&self) -> Option<&str> {
        self.about.as_deref()
    }

    pub fn at(&self) -> Option<usize> {
        self.at
    }
}

impl From<&CoachRefusal> for AbilityRefusal {
    fn from(refusal: &CoachRefusal) -> AbilityRefusal {
        let told = AbilityRefusal::new(refusal.code().name());
        let told = match refusal.about() {
            Some(about) => told.with_about(about),
            None => told,
        };

        match refusal.at() {
            Some(at) => told.with_place(at),
            None => told,
        }
    }
}

// An id may be made of a step's name, so what prints a refusal learns the code alone.
impl fmt::Debug for CoachRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "CoachRefusal({})", self.code.name())
    }
}
