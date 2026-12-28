use crate::clock::ClockReading;
use crate::instance::request_wait::RequestWait;
use crate::instance::value::Instance;
use crate::outcome::{Next, Prepared};

// What calls the puller or lets it sleep, beside the answers of its server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PullerWord {
    // Anything may have changed on the server since the last pull: a person came to the front, the network is back, a credential was renewed, or another replica is the active one. Every scope is pulled.
    Wake {
        moment: ClockReading,
    },
    // A pull had no answer, or one that could not be read: its scopes are asked for again after a sleep drawn anew.
    Unanswered {
        moment: ClockReading,
        live: bool,
        drawn: [u8; RequestWait::DRAWS],
    },
}

impl PullerWord {
    pub(crate) fn prepare(&self, instance: Instance) -> Prepared {
        let puller = instance.puller().clone();
        let puller = match self {
            Self::Wake { moment } => puller.woken(moment.mono()),
            Self::Unanswered {
                moment,
                live,
                drawn,
            } => {
                let wait = puller.wait().backoff(moment.mono(), *live, *drawn);
                puller.unanswered().with_wait(wait)
            }
        };

        Prepared::new(instance.with_puller(puller), Next::new())
    }
}
