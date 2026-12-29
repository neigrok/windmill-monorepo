use std::time::Duration;

use crate::account::{AccountId, DisplayName};
use crate::agent_key::AgentKeyId;
use crate::ai_answer::AiAnswer;
use crate::clock::EpochMillis;
use crate::connection::ConnectionId;
use crate::session::SessionId;
use crate::sign_in::ForkSource;

// A service that keeps a product's records under an account of ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProductService {
    Roadmap,
    Gym,
    Journal,
}

impl ProductService {
    pub const ALL: [Self; 3] = [Self::Roadmap, Self::Gym, Self::Journal];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|service| service.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Roadmap => "roadmap",
            Self::Gym => "gym",
            Self::Journal => "journal",
        }
    }
}

// What a change here owes the product services, written with the change and told to them after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owing {
    AccountNamed {
        account: AccountId,
        name: DisplayName,
    },
    // Journal alone writes Echoes, so it alone is told.
    EchoesAnswered {
        account: AccountId,
        answer: AiAnswer,
        answered_at: EpochMillis,
    },
    // The account's records go everywhere, and whatever else was owed about it is owed no more.
    AccountEnded {
        account: AccountId,
    },
    SessionEnded {
        session: SessionId,
    },
    KeyEnded {
        key: AgentKeyId,
    },
    ConnectionEnded {
        connection: ConnectionId,
    },
    // The sign-in itself asks for the copy first, so the sweep leaves it alone until `held_until`.
    ForkFollowed {
        account: AccountId,
        source: ForkSource,
        held_until: EpochMillis,
    },
}

impl Owing {
    // A plant's 5 s and the slack after them.
    const HELD_BY_SIGN_IN: Duration = Duration::from_secs(15);

    pub fn fork_followed(account: AccountId, source: ForkSource, now: EpochMillis) -> Self {
        Self::ForkFollowed {
            account,
            source,
            held_until: now.after(Self::HELD_BY_SIGN_IN),
        }
    }
}
