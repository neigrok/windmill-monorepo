use std::sync::{Arc, Mutex, PoisonError};

use device_kit::acts::{Acted, Held, Outcome, Unwritten};
use device_kit::errors::{StoreError, WriteEnd};
use device_kit::store::DataPlace;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica::outcome::LocalRefusal;
use sync_replica_sqlite::function::WritePlan;

use crate::entry::Entry;
use crate::report::{CallName, Cause, Report};
use crate::turn::{Answer, Changed, End, Turn};

// What stands behind a door: a file of its own on this phone.
pub(crate) trait Opened: Sized {
    const OPENING: CallName;

    fn open(place: &DataPlace, presence: Presence) -> Result<Self, StoreError>;
}

// A product as the app calls it: a store of its own, what it shows, and the acts on that.
pub(crate) trait Product: Opened {
    type Shown;
    type Refused: Clone;
    type Unreadable: Clone;

    const CHANGED: Changed;
    // Which record is not readable, or why, would say something of it: that one is not is all that is told.
    const UNREADABLE: &'static str;

    // What it shows at a moment, or none where a stored record is nothing this build knows.
    fn read(&self, moment: &ClockReading) -> Result<Option<Held<Self::Shown>>, StoreError>;
}

// An act that a product takes, which names what it makes: whoever asked for it is answered with that.
pub(crate) trait Performs<A>: Product {
    type Made: Clone;

    #[expect(
        clippy::type_complexity,
        reason = "an alias would hide what an act ends with"
    )]
    fn perform(
        &self,
        plan: WritePlan,
        act: A,
    ) -> Result<Acted<Self::Refused, Self::Unreadable, Self::Made>, StoreError>;
}

// Why a call has no answer, and where what it wrote stands.
struct Unanswered {
    end: WriteEnd,
    turn: Turn,
}

impl Unanswered {
    fn failed(call: CallName, error: &StoreError) -> Unanswered {
        let end = error.write_end();
        if !error.is_reported() {
            return Unanswered {
                end,
                turn: Turn::default(),
            };
        }

        let report = Report::new(call, Cause::from(error));
        Unanswered {
            end,
            turn: Turn::default().with_report(report),
        }
    }

    fn panicked(report: Report) -> Unanswered {
        Unanswered {
            end: WriteEnd::NotWritten,
            turn: Turn::default().with_report(report),
        }
    }
}

// The way to one store. It is opened by the first call that comes, and where it does not open the next one tries again: so a store that is shut shuts no other.
pub(crate) struct Door<P> {
    entry: Entry,
    place: DataPlace,
    presence: Presence,
    // Locked while the store opens, and never through a call.
    product: Mutex<Option<Arc<P>>>,
}

impl<P: Opened> Door<P> {
    pub fn new(place: &DataPlace, presence: Presence) -> Door<P> {
        Door {
            entry: Entry::new(),
            place: place.clone(),
            presence,
            product: Mutex::new(None),
        }
    }

    // What is asked of it, or none where it did not answer.
    pub fn ask<A>(
        &self,
        call: CallName,
        question: impl FnOnce(&P) -> Result<A, StoreError>,
    ) -> (Option<A>, Turn) {
        match self.call(call, question) {
            Ok(answer) => (Some(answer), Turn::default()),
            Err(unanswered) => (None, unanswered.turn),
        }
    }

    fn call<A>(
        &self,
        call: CallName,
        work: impl FnOnce(&P) -> Result<A, StoreError>,
    ) -> Result<A, Unanswered> {
        let opened = self.entry.run(P::OPENING, || self.opened());
        let product = opened
            .map_err(Unanswered::panicked)?
            .map_err(|error| Unanswered::failed(P::OPENING, &error))?;

        let answered = self.entry.run(call, || work(&product));
        answered.map_err(Unanswered::panicked)?.map_err(|error| Unanswered::failed(call, &error))
    }

    // A lock left by an opening that panicked holds none, and this one opens.
    fn opened(&self) -> Result<Arc<P>, StoreError> {
        let mut product = self.product.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(product) = &*product {
            return Ok(product.clone());
        }

        let opened = Arc::new(P::open(&self.place, self.presence)?);
        *product = Some(opened.clone());
        Ok(opened)
    }
}

impl<P: Product> Door<P> {
    // What the store shows at a moment, or none where it could not be read.
    pub fn read(&self, call: CallName, moment: &ClockReading) -> (Option<Held<P::Shown>>, Turn) {
        self.look(call, |product| product.read(moment))
    }

    // One more of its readings, which too has none where a stored record is nothing this build knows.
    pub fn look<A>(
        &self,
        call: CallName,
        question: impl FnOnce(&P) -> Result<Option<A>, StoreError>,
    ) -> (Option<A>, Turn) {
        match self.ask(call, question) {
            (Some(Some(shown)), turn) => (Some(shown), turn),
            (Some(None), turn) => (None, turn.with_report(Door::<P>::unreadable(call))),
            (None, turn) => (None, turn),
        }
    }

    pub fn act<A>(
        &self,
        call: CallName,
        plan: WritePlan,
        asked: impl FnOnce() -> Result<A, P::Refused>,
    ) -> Answer<P::Refused, P::Made>
    where
        P: Performs<A>,
    {
        let answered = self.call(call, |product| match asked() {
            Ok(act) => product.perform(plan, act).map(Ok),
            Err(refused) => Ok(Err(refused)),
        });

        match answered {
            Ok(Ok(acted)) => Door::<P>::ended(call, &acted),
            Ok(Err(refused)) => Answer::new(End::Refused(refused), Turn::default()),
            Err(Unanswered { end, turn }) => match end {
                WriteEnd::NotWritten => Answer::new(End::NotWritten, turn),
                WriteEnd::NotKnown => Answer::new(End::NotKnown, turn.with_change(P::CHANGED)),
            },
        }
    }

    fn ended<M: Clone>(
        call: CallName,
        acted: &Acted<P::Refused, P::Unreadable, M>,
    ) -> Answer<P::Refused, M> {
        match acted.outcome() {
            Outcome::Done(made) if acted.has_written() => {
                Answer::new(End::Done(made), Turn::default().with_change(P::CHANGED))
            }
            Outcome::Done(made) => Answer::new(End::Done(made), Turn::default()),
            Outcome::Refused(refused) => Answer::new(End::Refused(refused), Turn::default()),
            Outcome::NotTaken(refusal) => {
                let turn = Turn::default().with_report(Door::<P>::not_taken(call, &refusal));
                Answer::new(End::NotWritten, turn)
            }
            Outcome::Unreadable(_) => {
                let report = Door::<P>::unreadable(call);
                Answer::new(End::NotWritten, Turn::default().with_report(report))
            }
        }
    }

    // Writes what acts left to write. Nobody asked for it, so only what went wrong is told.
    pub fn finish(
        &self,
        call: CallName,
        work: impl FnOnce(&P) -> Result<Vec<Unwritten<P::Unreadable>>, StoreError>,
    ) -> Turn {
        let unwritten = match self.call(call, work) {
            Ok(unwritten) => unwritten,
            Err(unanswered) => return unanswered.turn,
        };

        let turns = unwritten.iter().map(|unwritten| match unwritten {
            Unwritten::NotTaken(refusal) => {
                Turn::default().with_report(Door::<P>::not_taken(call, refusal))
            }
            Unwritten::Unreadable(_) => Turn::default().with_report(Door::<P>::unreadable(call)),
            Unwritten::Failed(error) => Unanswered::failed(call, error).turn,
        });
        turns.fold(Turn::default(), Turn::followed_by)
    }

    fn not_taken(call: CallName, refusal: &LocalRefusal) -> Report {
        let cause = Cause::Failure {
            word: refusal.code(),
            code: None,
        };
        Report::new(call, cause)
    }

    pub fn unreadable(call: CallName) -> Report {
        let cause = Cause::Failure {
            word: P::UNREADABLE,
            code: None,
        };
        Report::new(call, cause)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sync_replica_sqlite::errors::{CallError, FileFault};

    use super::*;

    // A product whose disk fails as it commits.
    struct FailingDisk;

    impl Opened for FailingDisk {
        const OPENING: CallName = CallName::new("gym.open");

        fn open(_: &DataPlace, _: Presence) -> Result<FailingDisk, StoreError> {
            Ok(FailingDisk)
        }
    }

    impl Product for FailingDisk {
        type Shown = ();
        type Refused = ();
        type Unreadable = ();

        const CHANGED: Changed = Changed::Gym;
        const UNREADABLE: &'static str = "gym.unreadable";

        fn read(&self, _: &ClockReading) -> Result<Option<Held<()>>, StoreError> {
            Ok(None)
        }
    }

    impl Performs<()> for FailingDisk {
        type Made = ();

        fn perform(&self, _: WritePlan, _: ()) -> Result<Acted<(), ()>, StoreError> {
            let fault = FileFault::Failed { code: 10 };
            Err(StoreError::Call(CallError::Unsettled(fault)))
        }
    }

    fn told(call: CallName, word: &'static str, code: Option<i32>) -> Turn {
        Turn::default().with_report(Report::new(call, Cause::Failure { word, code }))
    }

    #[test]
    fn a_write_whose_end_is_not_known_has_its_store_read_again() {
        let nowhere = Path::new("/nowhere");
        let door = Door::<FailingDisk>::new(&DataPlace::new(nowhere, nowhere), Presence::new(true));
        let moment = ClockReading::new(5000, 1000, "first boot");
        let plan = WritePlan::new(None, moment.clone());

        let call = CallName::new("gym.save_routine");
        let turn = told(call, "store.failed", Some(10)).with_change(Changed::Gym);
        assert_eq!(
            door.act(call, plan, || Ok(())),
            Answer::new(End::NotKnown, turn)
        );

        // Of what stays unwritten each reason is told, and one that two of them have is told once.
        let call = CallName::new("gym.finish");
        let cap = || LocalRefusal::Cap {
            type_name: "note".into(),
            cap: 10,
        };
        let unwritten = vec![
            Unwritten::NotTaken(cap()),
            Unwritten::Unreadable(()),
            Unwritten::NotTaken(cap()),
        ];
        let turn = told(call, "cap", None).followed_by(told(call, "gym.unreadable", None));
        assert_eq!(door.finish(call, |_| Ok(unwritten)), turn);

        // A record that cannot be read is told by the product's own word alone.
        let call = CallName::new("gym.picture");
        let unread = (None, told(call, "gym.unreadable", None));
        assert_eq!(door.read(call, &moment), unread);
    }
}
