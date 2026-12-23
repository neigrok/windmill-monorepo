use pages::day::Day;

use crate::ids::EchoId;
use crate::selection::Dismissal;
use crate::versions::CuratorVersion;

// An echo as it is stored. Its two texts are told by the pair of hashes a dismissal of it would keep.
#[derive(Clone, Debug, PartialEq)]
pub struct StandingEcho {
    id: EchoId,
    match_day: Day,
    texts: Dismissal,
    cosine: f32,
    relation: f32,
    curator: CuratorVersion,
}

impl StandingEcho {
    pub fn new(
        id: EchoId,
        match_day: Day,
        texts: Dismissal,
        cosine: f32,
        relation: f32,
        curator: CuratorVersion,
    ) -> StandingEcho {
        StandingEcho {
            id,
            match_day,
            texts,
            cosine,
            relation,
            curator,
        }
    }

    pub fn id(&self) -> EchoId {
        self.id
    }

    pub fn match_day(&self) -> Day {
        self.match_day
    }

    pub fn cosine(&self) -> f32 {
        self.cosine
    }

    pub fn relation(&self) -> f32 {
        self.relation
    }

    pub fn curator(&self) -> &CuratorVersion {
        &self.curator
    }
}

// What the reader did with an echo: walked back to its older page, called it useful, or waved it away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reaction {
    Opened,
    Useful,
    NotUseful,
}

// One reaction to one echo, beside what the echo was worth when it was given.
#[derive(Clone, Debug, PartialEq)]
pub struct EchoSignal {
    echo: StandingEcho,
    reaction: Reaction,
}

impl EchoSignal {
    pub fn new(echo: StandingEcho, reaction: Reaction) -> EchoSignal {
        EchoSignal { echo, reaction }
    }

    pub fn echo(&self) -> &StandingEcho {
        &self.echo
    }

    pub fn reaction(&self) -> Reaction {
        self.reaction
    }

    // An echo waved away is never proposed again, whatever ids its two texts come to have.
    pub fn dismissal(&self) -> Option<Dismissal> {
        match self.reaction {
            Reaction::NotUseful => Some(self.echo.texts),
            Reaction::Opened | Reaction::Useful => None,
        }
    }
}
