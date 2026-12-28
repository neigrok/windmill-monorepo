use crate::clock::ClockReading;
use crate::instance::presence::Presence;
use crate::instance::value::Instance;
use crate::outcome::{Next, Prepared};

// Whether a person is before the app, as its host sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresenceWord {
    // Somebody came to the front: what is unsent goes, and every scope is pulled.
    Front { moment: ClockReading },
    // The app is left. What it held is released and sent by the calls its host makes before this word.
    Behind,
}

impl PresenceWord {
    pub(crate) fn prepare(&self, instance: Instance) -> Prepared {
        match self {
            Self::Front { moment } => {
                let mono = moment.mono();
                let puller = instance.puller().clone().woken(mono);
                let sender = instance.sender().clone();
                let wait = sender.wait().kicked(mono);
                let sender = sender.with_wait(wait);

                let next = Next::new().with_ask(sender.ask());
                let instance = instance.with_presence(Presence::new(true));
                Prepared::new(instance.with_puller(puller).with_sender(sender), next)
            }
            Self::Behind => {
                let next = Next::new().with_ask(instance.sender().ask());
                Prepared::new(instance.with_presence(Presence::new(false)), next)
            }
        }
    }
}
