use sync_core::id::ScopeRef;

use crate::clock::ClockReading;
use crate::instance::puller::PullOut;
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
        let doubts = instance.doubts().clone();
        let (puller, doubts) = match self {
            Self::Wake { moment } => (puller.woken(moment.mono()), doubts),
            Self::Unanswered {
                moment,
                live,
                drawn,
            } => {
                let mono = moment.mono();
                let asked = puller.out().into_iter().flat_map(PullOut::asked);
                let asked: Vec<ScopeRef> = asked.map(|(scope, _)| scope.clone()).collect();
                let wait = puller.wait().backoff(mono, *live, *drawn);
                (
                    puller.unanswered().with_wait(wait),
                    doubts.pulled(&asked, mono, *drawn),
                )
            }
        };

        let instance = instance.with_puller(puller).with_doubts(doubts);
        Prepared::new(instance, Next::new())
    }
}
