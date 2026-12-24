use crate::selection::Dismissal;
use crate::standing::StandingEcho;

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
            Reaction::NotUseful => Some(self.echo.texts()),
            Reaction::Opened | Reaction::Useful => None,
        }
    }
}
