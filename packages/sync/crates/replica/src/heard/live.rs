use crate::clock::ClockReading;
use crate::instance::live::Live;
use crate::instance::value::Instance;
use crate::model::replica_meta::Binding;
use crate::outcome::{Next, Prepared};

// What became of the live socket, which its host opens and closes as it is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveWord {
    // It is open, under the binding its host read before it asked for it. The first after one that failed or ended has missed what changed between them.
    Opened {
        binding: Binding,
        missed: bool,
        moment: ClockReading,
    },
    // It did not open, or ended with nobody here closing it: the server may have changed anything since.
    Ended {
        moment: ClockReading,
    },
    // Its host closed it, as it was told.
    Closed {
        moment: ClockReading,
    },
}

impl LiveWord {
    pub(crate) fn prepare(&self, instance: Instance) -> Prepared {
        match self {
            Self::Opened {
                binding,
                missed,
                moment,
            } => {
                let live = Live::opened(binding.clone());
                let live = match instance.puller().binding() {
                    Some(followed) => live.bound(followed),
                    None => live,
                };
                let puller = instance.puller().clone();
                let puller = match missed {
                    true => puller.wanting_every(),
                    false => puller,
                };
                let instance = instance.with_live(live).with_puller(puller);
                let (instance, said) = instance.in_step(moment.mono());
                Prepared::new(instance, Next::new().with_said(said))
            }
            Self::Ended { moment } => {
                let puller = instance.puller().clone();
                let puller = match puller.is_asleep() {
                    true => puller,
                    false => puller.woken(moment.mono()),
                };
                let instance = Self::closed(instance, moment).with_puller(puller);
                Prepared::new(instance, Next::new())
            }
            Self::Closed { moment } => Prepared::new(Self::closed(instance, moment), Next::new()),
        }
    }

    fn closed(instance: Instance, moment: &ClockReading) -> Instance {
        let doubts = instance.doubts().clone();
        let doubts = doubts.followed(&Live::Closed.following(), moment.mono());
        instance.with_live(Live::Closed).with_doubts(doubts)
    }
}
