use sync_core::json::{Json, ObjectBuilder};
use sync_core::limits::SIGNOUT_FLUSH;

use crate::clock::ClockReading;
use crate::errors::BodyError;
use crate::store::body::Members;

// The engine instance that began a sign-out, by a name every instance of a shared store can tell alive from gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HolderName(Box<str>);

impl HolderName {
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// How far an open sign-out has come: its sender flushes until a deadline by the device's clock, or everything waits for the person's word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignOutPhase {
    Flush { deadline: u64 },
    Decision,
}

impl SignOutPhase {
    pub fn name(self) -> &'static str {
        match self {
            Self::Flush { .. } => "flush",
            Self::Decision => "decision",
        }
    }
}

// The sign-out one instance of a shared store began and nobody has ended, which every instance obeys: a row, so that one which missed a message or started later obeys it too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenSignOut {
    holder: HolderName,
    phase: SignOutPhase,
}

impl OpenSignOut {
    // A sign-out as it begins: its sender has the law's time to flush what it can, and offline nothing is flushed.
    pub fn new(holder: HolderName, online: bool, moment: &ClockReading) -> Self {
        let phase = match online {
            true => SignOutPhase::Flush {
                deadline: moment.wall().saturating_add(SIGNOUT_FLUSH.as_millis() as u64),
            },
            false => SignOutPhase::Decision,
        };
        Self { holder, phase }
    }

    // The sign-out as the store's own record holds it.
    pub fn read(members: &Members<'_>) -> Result<Self, BodyError> {
        let phase = match (members.text("phase")?, members.optional_count("deadline")?) {
            ("flush", Some(deadline)) => SignOutPhase::Flush { deadline },
            ("decision", None) => SignOutPhase::Decision,
            _ => return Err(members.not_a("phase", "flush with a deadline, or decision")),
        };

        Ok(Self {
            holder: HolderName::new(members.text("holder")?),
            phase,
        })
    }

    pub fn to_json(&self) -> Json {
        let open = ObjectBuilder::new()
            .str("holder", self.holder.as_str())
            .str("phase", self.phase.name());
        match self.phase {
            SignOutPhase::Flush { deadline } => open.count("deadline", deadline).object(),
            SignOutPhase::Decision => open.object(),
        }
    }

    pub fn holder(&self) -> &HolderName {
        &self.holder
    }

    pub fn phase(&self) -> SignOutPhase {
        self.phase
    }

    // Whether it holds the sender back: from its decision on, and from its flush's deadline on whether or not anybody ended the flush.
    pub fn holds_sender(&self, now: u64) -> bool {
        match self.phase {
            SignOutPhase::Flush { deadline } => now >= deadline,
            SignOutPhase::Decision => true,
        }
    }

    // The sign-out once its flush is over, which waits for the person's word.
    pub fn at_decision(self) -> Self {
        Self {
            phase: SignOutPhase::Decision,
            ..self
        }
    }
}
