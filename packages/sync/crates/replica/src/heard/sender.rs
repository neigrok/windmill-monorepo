use crate::clock::ClockReading;
use crate::instance::request_wait::RequestWait;
use crate::instance::value::Instance;
use crate::outcome::{Next, Prepared};

// What wakes the sender or lets it sleep, beside the answers of its server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SenderWord {
    // There may be something to send, or the server may be there again: a commit, a release, an undo, the network back, the app in front, a credential renewed. The server is asked now, no earlier than it allowed.
    Kick {
        moment: ClockReading,
    },
    // A push or a hello had no answer, or one that could not be read: it is asked again after a sleep drawn anew, which is shorter while a live channel is open.
    Unanswered {
        moment: ClockReading,
        live: bool,
        drawn: [u8; RequestWait::DRAWS],
    },
}

impl SenderWord {
    pub(crate) fn prepare(&self, instance: Instance) -> Prepared {
        let sender = instance.sender().clone();
        let sender = match self {
            Self::Kick { moment } => {
                let wait = sender.wait().kicked(moment.mono());
                sender.with_wait(wait)
            }
            Self::Unanswered {
                moment,
                live,
                drawn,
            } => {
                let wait = sender.wait().backoff(moment.mono(), *live, *drawn);
                sender.with_out(None).with_wait(wait)
            }
        };

        let next = Next::new().with_ask(sender.ask());
        Prepared::new(instance.with_sender(sender), next)
    }
}
