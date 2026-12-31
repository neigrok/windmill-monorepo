use std::sync::{Arc, Mutex, PoisonError};

use device_kit::acts::{Acted, Outcome, Unwritten};
use device_kit::errors::{StoreError, WriteEnd};
use device_kit::store::{DataPlace, ProductStore};
use device_kit::syncing::orders::{AskId, Heard, Order, Stepped};
use sync_core::limits::BACKOFF_CEILING;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica::outcome::LocalRefusal;
use sync_replica_sqlite::function::WritePlan;

use crate::entry::Entry;
use crate::report::{CallName, Cause, Report};
use crate::store_on_phone::Tried;
use crate::turn::{Answer, End, Lane, LaneOrder, Turn};

// What stands behind a door: a file of its own on this phone.
pub(crate) trait Opened: Sized {
    const OPENING: CallName;
    const SETTING_ASIDE: CallName;
    // The name its files lie under.
    const FILES: &'static str;

    fn open(place: &DataPlace, presence: Presence) -> Result<Self, StoreError>;
}

// A product as the app calls it: a store of its own, and the acts on what that shows.
pub(crate) trait Product: Opened {
    type Unreadable: Clone;

    const LANE: Lane;
    // Which record is not readable, or why, would say something of it: that one is not is all that is told.
    const UNREADABLE: &'static str;

    // Whether a call let go of what the store could not read, which is asked for anew.
    fn has_forgotten(&self) -> bool;
}

// A product whose store asks its service by itself, a step at a time.
pub(crate) trait Synced: Product {
    // The name those steps go by in a report.
    const SYNCING: CallName;

    fn store(&self) -> &ProductStore;
}

// An act that a product takes, which names what it makes and why it may be refused: whoever asked for it is answered with that.
pub(crate) trait Performs<A>: Product {
    type Made: Clone;
    type Refused: Clone;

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
pub(crate) struct Unanswered {
    end: WriteEnd,
    turn: Turn,
}

impl Unanswered {
    pub fn failed(call: CallName, error: &StoreError) -> Unanswered {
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

    pub fn turn(self) -> Turn {
        self.turn
    }

    fn panicked(report: Report) -> Unanswered {
        Unanswered {
            end: WriteEnd::NotWritten,
            turn: Turn::default().with_report(report),
        }
    }

    // What it is to whoever asked for an act. Where nobody knows what stands, all of the lane is asked again.
    fn ended<R, M>(self, lane: Lane) -> Answer<R, M> {
        match self.end {
            WriteEnd::NotWritten => Answer::new(End::NotWritten, self.turn),
            WriteEnd::NotKnown => {
                Answer::new(End::NotKnown, self.turn.followed_by(Turn::written(lane)))
            }
        }
    }
}

// What a door knows of a call: that it asks something of its product. It is the same for each of them, so the library holds one way through a door and not one for each call.
pub(crate) trait Asks<P> {
    fn ask(&mut self, product: &P) -> Result<(), StoreError>;
}

// A call's own work and what it answered: it is done once.
pub(crate) struct Question<W, A> {
    work: Option<W>,
    answer: Option<A>,
}

impl<W, A> Question<W, A> {
    pub fn new(work: W) -> Question<W, A> {
        Question {
            work: Some(work),
            answer: None,
        }
    }

    pub fn into_answer(self) -> A {
        match self.answer {
            Some(answer) => answer,
            None => unreachable!("a call that ended well has done its work"),
        }
    }
}

impl<P, A, W: FnOnce(&P) -> Result<A, StoreError>> Asks<P> for Question<W, A> {
    fn ask(&mut self, product: &P) -> Result<(), StoreError> {
        if let Some(work) = self.work.take() {
            self.answer = Some(work(product)?);
        }
        Ok(())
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

    // What stands behind it, for a call that takes several doors, or what is told where it does not open.
    pub fn held_open(&self) -> Result<Arc<P>, Turn> {
        let opened = self.entry.run(P::OPENING, || self.opened()).map_err(Unanswered::panicked);
        let opened = opened
            .and_then(|opened| opened.map_err(|error| Unanswered::failed(P::OPENING, &error)));

        opened.map_err(|unanswered| unanswered.turn)
    }

    // Asked where a person tries once more. A broken file is told apart only here, so nobody is offered a way out at the first look.
    pub fn try_again(&self) -> (Tried, Turn) {
        match self.entry.run(P::OPENING, || self.opened()) {
            Ok(Ok(_)) => (Tried::Opens, Turn::default()),
            Ok(Err(error)) => {
                let tried = match error.is_of_damage() {
                    true => Tried::Damaged,
                    false => Tried::Shut,
                };
                (tried, Unanswered::failed(P::OPENING, &error).turn)
            }
            Err(report) => (Tried::Shut, Turn::default().with_report(report)),
        }
    }

    // Moves a broken file away, by a person's word, and opens a new one in its place. One that opens after all stays, and so does one that is shut for another reason. Nobody opens it meanwhile, and an opening that failed holds nothing open.
    pub fn set_aside(&self) -> (Tried, Turn) {
        let moved = self.entry.run(P::SETTING_ASIDE, || {
            let mut product = self.product.lock().unwrap_or_else(PoisonError::into_inner);
            if product.is_some() {
                return Ok(None);
            }

            let broken = match P::open(&self.place, self.presence) {
                Ok(opened) => {
                    *product = Some(Arc::new(opened));
                    return Ok(None);
                }
                Err(error) if error.is_of_damage() => error,
                Err(error) => return Err(error),
            };

            self.place.set_aside(P::FILES)?;
            *product = Some(Arc::new(P::open(&self.place, self.presence)?));
            Ok(Some(broken))
        });

        match moved {
            Ok(Ok(broken)) => {
                let told = broken.map(|error| Unanswered::failed(P::SETTING_ASIDE, &error).turn);
                (Tried::Opens, told.unwrap_or_default())
            }
            Ok(Err(error)) => {
                let told = Unanswered::failed(P::SETTING_ASIDE, &error).turn;
                (Tried::Shut, told)
            }
            Err(report) => (Tried::Shut, Turn::default().with_report(report)),
        }
    }

    fn call<A>(
        &self,
        call: CallName,
        work: impl FnOnce(&P) -> Result<A, StoreError>,
    ) -> Result<A, Unanswered> {
        let mut question = Question::new(work);
        self.pass(call, &mut question)?;

        Ok(question.into_answer())
    }

    fn pass(&self, call: CallName, question: &mut dyn Asks<P>) -> Result<(), Unanswered> {
        // Where it does not open, nothing of the call was begun.
        let product = self.held_open().map_err(|turn| Unanswered {
            end: WriteEnd::NotWritten,
            turn,
        })?;

        let answered = self.entry.run(call, || question.ask(&product));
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
    // What the store shows, or none where it could not be read or holds a record that is nothing this build knows.
    pub fn read<A>(
        &self,
        call: CallName,
        question: impl FnOnce(&P) -> Result<Option<A>, StoreError>,
    ) -> (Option<A>, Turn) {
        let (shown, turn) = match self.ask(call, question) {
            (Some(Some(shown)), turn) => (Some(shown), turn),
            (Some(None), turn) => (None, turn.with_report(Door::<P>::unreadable(call))),
            (None, turn) => (None, turn),
        };
        (shown, turn.followed_by(self.asks_anew()))
    }

    // A step to follow, where the call before it let go of what it could not read.
    fn asks_anew(&self) -> Turn {
        let product = self.product.lock().unwrap_or_else(PoisonError::into_inner).clone();

        match product.is_some_and(|product| product.has_forgotten()) {
            true => Turn::default().with_more(P::LANE),
            false => Turn::default(),
        }
    }

    pub fn act<A>(
        &self,
        call: CallName,
        plan: WritePlan,
        asked: impl FnOnce() -> Result<A, <P as Performs<A>>::Refused>,
    ) -> Answer<<P as Performs<A>>::Refused, P::Made>
    where
        P: Performs<A>,
    {
        let answered = self.call(call, |product| {
            let performed = asked().map(|act| product.perform(plan, act));

            Door::<P>::told(call, performed)
        });

        self.ended(answered)
    }

    // What came of an act, or why it was not begun. What each call holds of its own is the act alone, so this stands in the library once for all that answer alike.
    #[expect(
        clippy::type_complexity,
        reason = "an alias would hide what an act ends with"
    )]
    fn told<R: Clone, M: Clone>(
        call: CallName,
        performed: Result<Result<Acted<R, P::Unreadable, M>, StoreError>, R>,
    ) -> Result<Answer<R, M>, StoreError> {
        let acted = match performed {
            Ok(acted) => acted?,
            Err(refused) => return Ok(Answer::new(End::Refused(refused), Turn::default())),
        };

        Ok(match acted.outcome() {
            Outcome::Done(made) if acted.has_written() => {
                Answer::new(End::Done(made), Turn::written(P::LANE))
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
        })
    }

    fn ended<R, M>(&self, answered: Result<Answer<R, M>, Unanswered>) -> Answer<R, M> {
        let answer = answered.unwrap_or_else(|unanswered| unanswered.ended(P::LANE));

        answer.followed_by(self.asks_anew())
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

impl<P: Synced> Door<P> {
    // An answer may be anything. One that stops its reading is none.
    pub fn receive(
        &self,
        ask: AskId,
        status: u16,
        body: Vec<u8>,
        sent_at: ClockReading,
        came_at: ClockReading,
    ) -> (Heard, Turn) {
        let read = |product: &P| Ok(product.store().receive(ask, status, body, sent_at, came_at));
        match self.ask(P::SYNCING, read) {
            (Some(heard), turn) => (heard, turn),
            (None, turn) => (Heard::NoAnswer(ask), turn),
        }
    }

    // One step the store takes by itself, after what it is told where anything is. One that did not answer is asked again after the longest wait between two tries, and before that by whatever is heard of or written next.
    pub fn step(&self, heard: Option<Heard>, app_version: &str, moment: &ClockReading) -> Turn {
        let stepped = self.call(P::SYNCING, |product| {
            if let Some(heard) = heard {
                product.store().hear(heard);
            }
            product.store().step(app_version, moment)
        });

        match stepped {
            Ok(stepped) => Door::<P>::stepped(&stepped),
            Err(unanswered) => {
                let order = LaneOrder::new(P::LANE, Order::WakeAfter(BACKOFF_CEILING));
                unanswered.turn.with_order(order)
            }
        }
    }

    // A step to follow, where something that nobody asked for wrote the store.
    pub fn follow_up(&self) -> Turn {
        match self.ask(P::SYNCING, |product| Ok(product.store().is_kicked())) {
            (Some(true), turn) => turn.with_more(P::LANE),
            (Some(false) | None, turn) => turn,
        }
    }

    fn stepped(stepped: &Stepped) -> Turn {
        let mut turn = Turn::default();
        if stepped.has_changed() {
            turn = turn.with_change(P::LANE);
        }
        if stepped.has_more() {
            turn = turn.with_more(P::LANE);
        }
        for order in stepped.orders() {
            turn = turn.with_order(LaneOrder::new(P::LANE, order.clone()));
        }

        let told = stepped.told().iter().filter_map(Cause::told);
        let told = told.map(|cause| Turn::default().with_report(Report::new(P::SYNCING, cause)));
        let failed = stepped.failures().iter();
        let failed = failed.map(|error| Unanswered::failed(P::SYNCING, error).turn);
        told.chain(failed).fold(turn, Turn::followed_by)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::{env, fs, process};

    use device_journal::acts::PageAct;
    use device_journal::edit::PageEdit;
    use device_journal::journal::Journal;
    use device_kit::store::Drafting;
    use product_journal::day::Day;
    use product_journal::errors::Violation;
    use product_journal::page::Page;
    use sync_replica::outcome::Telemetry;
    use sync_replica_sqlite::errors::{CallError, FileFault, TurnError};
    use sync_replica_sqlite::function::{Drafted, WritingDesk, WritingFunction};

    use super::*;

    // A product whose disk fails as it commits.
    struct FailingDisk;

    impl Opened for FailingDisk {
        const OPENING: CallName = CallName::new("gym.open");
        const SETTING_ASIDE: CallName = CallName::new("gym.set_aside");
        const FILES: &'static str = "gym";

        fn open(_: &DataPlace, _: Presence) -> Result<FailingDisk, StoreError> {
            Ok(FailingDisk)
        }
    }

    impl Product for FailingDisk {
        type Unreadable = ();

        const LANE: Lane = Lane::Gym;
        const UNREADABLE: &'static str = "gym.unreadable";

        fn has_forgotten(&self) -> bool {
            false
        }
    }

    impl Performs<()> for FailingDisk {
        type Made = ();
        type Refused = ();

        fn perform(&self, _: WritePlan, _: ()) -> Result<Acted<(), ()>, StoreError> {
            let fault = FileFault::Failed { code: 10 };
            Err(StoreError::Call(CallError::Unsettled(fault)))
        }
    }

    impl Synced for FailingDisk {
        const SYNCING: CallName = CallName::new("gym.sync");

        fn store(&self) -> &ProductStore {
            panic!("its disk fails");
        }
    }

    // A journal that opens, and the first time the end of the commit it opens with is not known.
    struct OpensLate(Journal);

    impl Opened for OpensLate {
        const OPENING: CallName = CallName::new("journal.open");
        const SETTING_ASIDE: CallName = CallName::new("journal.set_aside");
        const FILES: &'static str = "journal";

        fn open(place: &DataPlace, presence: Presence) -> Result<OpensLate, StoreError> {
            let journal = Journal::new(place, presence)?;

            let met = place.store("journal").with_extension("met");
            if met.exists() {
                return Ok(OpensLate(journal));
            }
            fs::write(met, "").unwrap();
            let fault = FileFault::Unsettled { code: 1034 };
            Err(StoreError::Start(CallError::Unsettled(fault)))
        }
    }

    impl Product for OpensLate {
        type Unreadable = Violation;

        const LANE: Lane = Lane::Journal;
        const UNREADABLE: &'static str = "journal.unreadable";

        fn has_forgotten(&self) -> bool {
            self.0.store().has_forgotten()
        }
    }

    impl Performs<PageAct> for OpensLate {
        type Made = ();
        type Refused = Violation;

        fn perform(
            &self,
            plan: WritePlan,
            act: PageAct,
        ) -> Result<Acted<Violation, Violation>, StoreError> {
            self.0.act(plan, act)
        }
    }

    // A page saved, whose answer panics as it is told.
    struct TornAct(PageAct);

    struct TornAnswer;

    impl Clone for TornAnswer {
        fn clone(&self) -> TornAnswer {
            panic!("Big task")
        }
    }

    impl Drafting for TornAct {
        fn draft(&mut self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
            let (_, drafted) = self.0.clone().run(desk)?.parted();

            Ok(drafted)
        }
    }

    impl Performs<TornAct> for Journal {
        type Made = TornAnswer;
        type Refused = Violation;

        fn perform(
            &self,
            plan: WritePlan,
            mut act: TornAct,
        ) -> Result<Acted<Violation, Violation, TornAnswer>, StoreError> {
            let written = self.store().write_through(&plan, &mut act)?;

            Ok(Acted::new(written.with_answer(Ok(TornAnswer))))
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
        let plan = WritePlan::new(None, moment);

        let call = CallName::new("gym.save_routine");
        let turn = told(call, "store.failed", Some(10)).followed_by(Turn::written(Lane::Gym));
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
        assert_eq!(door.read(call, |_| Ok(None::<()>)), unread);
    }

    #[test]
    fn an_act_whose_store_opens_with_no_known_end_is_not_written_and_made_again_is_written_once() {
        let root = env::temp_dir().join(format!("app_opens_late_{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        let place = DataPlace::new(&root, &root);
        let journal = Journal::new(&place, Presence::new(true)).unwrap();
        let room = journal.room().unwrap().into_parts().0.unwrap();
        drop(journal);

        let door = Door::<OpensLate>::new(&place, Presence::new(true));
        let call = CallName::new("journal.save_page");
        let day = Day::new("2026-10-04").unwrap();
        let moment = ClockReading::new(5000, 1000, "first boot");
        let save = || {
            let plan = WritePlan::new(room.binding().cloned(), moment.clone());
            door.act(call, plan, || {
                let typed = room.shown().page(day).with_body("Big task".to_owned())?;
                Ok(PageAct::Save(PageEdit::new(typed, Page::empty(day))))
            })
        };
        let shown = || {
            let (shown, turn) = door.ask(call, |journal| journal.0.room());
            assert_eq!(turn, Turn::default());
            shown.unwrap().into_parts().0.unwrap().shown().page(day)
        };

        let late = told(CallName::new("journal.open"), "store.unsettled", Some(1034));
        assert_eq!(save(), Answer::new(End::NotWritten, late));
        assert_eq!(shown(), Page::empty(day));

        let written = Turn::written(Lane::Journal);
        assert_eq!(save(), Answer::new(End::Done(()), written));
        assert_eq!(save(), Answer::new(End::Done(()), Turn::default()));
        assert_eq!(shown().document().body(), "Big task");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_act_whose_answer_panics_as_it_is_told_stands_and_the_next_one_is_made() {
        let root = env::temp_dir().join(format!("app_torn_answer_{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        let door = Door::<Journal>::new(&DataPlace::new(&root, &root), Presence::new(true));
        let call = CallName::new("journal.save_page");
        let day = Day::new("2026-10-04").unwrap();
        let room = || {
            let (room, turn) = door.ask(call, |journal| journal.room());
            assert_eq!(turn, Turn::default());
            room.unwrap().into_parts().0.unwrap()
        };
        let plan = || {
            let moment = ClockReading::new(5000, 1000, "first boot");
            WritePlan::new(room().binding().cloned(), moment)
        };
        let save = |body: &str| {
            let base = room().shown().page(day);
            PageAct::Save(PageEdit::new(
                base.with_body(body.to_owned()).unwrap(),
                base,
            ))
        };

        let torn = door.act(call, plan(), || Ok(TornAct(save("Big task"))));
        assert!(matches!(torn.end(), End::NotWritten));
        let [report] = torn.turn().reports() else {
            panic!("it is reported once");
        };
        assert!(matches!(report.cause(), Cause::Panic(Some(_))));
        assert!(!format!("{report:?}").contains("Big task"));
        assert_eq!(room().shown().page(day).document().body(), "Big task");

        let next = door.act(call, plan(), || Ok(save("Small task")));
        assert_eq!(
            next,
            Answer::new(End::Done(()), Turn::written(Lane::Journal))
        );
        assert_eq!(room().shown().page(day).document().body(), "Small task");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_came_of_a_step_is_told_whole_and_in_words_that_say_nothing_of_a_person() {
        let fault = FileFault::Failed { code: 10 };
        let settled = Telemetry::InverseSettled {
            applied: 1,
            skipped: 0,
        };
        let stepped = Stepped::default()
            .with_change()
            .with_more()
            .with_order(Order::Rest)
            .with_told(&[
                Telemetry::PushMalformed,
                settled,
                Telemetry::OrphanOriginGone,
            ])
            .with_failure(StoreError::Call(CallError::Unsettled(fault)));

        let call = CallName::new("gym.sync");
        let word = |word| Turn::default().with_report(Report::new(call, Cause::word(word)));
        let turn = Turn::written(Lane::Gym)
            .followed_by(Turn::default().with_order(LaneOrder::new(Lane::Gym, Order::Rest)))
            .followed_by(word("sync.push_malformed"))
            .followed_by(word("sync.orphan_origin_gone"))
            .followed_by(told(call, "store.failed", Some(10)));
        assert_eq!(Door::<FailingDisk>::stepped(&stepped), turn);
    }

    #[test]
    fn a_store_whose_step_fails_is_asked_again_after_the_longest_wait() {
        let nowhere = Path::new("/nowhere");
        let door = Door::<FailingDisk>::new(&DataPlace::new(nowhere, nowhere), Presence::new(true));
        let moment = ClockReading::new(5000, 1000, "first boot");

        let turn = door.step(None, "1.0.0", &moment);
        let waits = LaneOrder::new(Lane::Gym, Order::WakeAfter(BACKOFF_CEILING));
        assert_eq!(turn.orders(), [waits]);
        assert_eq!(turn.reports().len(), 1);
    }
}
