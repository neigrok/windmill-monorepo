use std::cell::RefCell;
use std::mem;
use std::sync::PoisonError;

use device_account::ai_answers::AiFeature;
use device_account::event_queue::EventSource;
use device_account::phone_stores::SignedIn;
use device_ai::consent::AiConsent;
use device_ai::ids::CallIds;
use device_ai::passes::PassSeat;
use device_coach::turn::Connection;
use device_journal::acts::PageAct;
use device_journal::talk::spoken_save::SpokenSave;
use device_kit::day::EpochMillis;
use device_kit::syncing::awaits::Awaits;
use product_journal::day::Day;
use sync_core::id::AccountId;
use sync_replica::clock::ClockReading;
use sync_replica::model::replica_meta::Binding;
use sync_replica_sqlite::function::WritePlan;

use crate::ai_call::{DrawnCallIds, PhoneConsent};
use crate::device::Device;
use crate::report::{CallName, Cause, Report};
use crate::talk::desk::TalkDesk;
use crate::talk::orders::{TalkHeard, TalkTold};
use crate::talk::phone::{PageRead, TalkPhone};
use crate::turn::{End, Lane, Turn};

// The phone itself, for one call of Talk's. What its stores tell on the way is kept for whoever made the call.
pub struct PhoneAtTalk<'d> {
    device: &'d Device,
    turn: RefCell<Turn>,
}

impl<'d> PhoneAtTalk<'d> {
    pub fn new(device: &'d Device) -> PhoneAtTalk<'d> {
        PhoneAtTalk {
            device,
            turn: RefCell::new(Turn::default()),
        }
    }

    pub fn into_turn(self) -> Turn {
        self.turn.into_inner()
    }

    fn heed<A>(&self, (answer, told): (A, Turn)) -> A {
        let turn = mem::take(&mut *self.turn.borrow_mut());
        *self.turn.borrow_mut() = turn.followed_by(told);

        answer
    }
}

impl TalkPhone for PhoneAtTalk<'_> {
    fn now(&self) -> ClockReading {
        self.device.moment()
    }

    fn calls(&self) -> Box<dyn CallIds> {
        Box::new(DrawnCallIds)
    }

    fn is_connected(&self) -> bool {
        self.device.connection.is_connected()
    }

    // Not `Device::signed_in`, which waits for a change of account, and that waits for Talk to end.
    fn signed_in(&self) -> SignedIn {
        let call = CallName::new("talk.signed_in");
        let told = self.device.read_stores(call, |stores| stores.signed_in());

        self.heed(told).unwrap_or(SignedIn::Nobody)
    }

    fn is_turned_on(&self, account: &AccountId) -> bool {
        let seat = PassSeat::Account(account.clone());

        PhoneConsent::new(&self.device.phone, seat, AiFeature::Talk).is_turned_on()
    }

    fn was_let_in(&self, account: &AccountId) -> bool {
        let call = CallName::new("talk.was_let_in");
        let told = self.device.phone.ask(call, |phone| phone.is_let_in_to_talk(account));

        self.heed(told).unwrap_or_default()
    }

    fn keep_let_in(&self, account: &AccountId, is_let_in: bool) {
        let call = CallName::new("talk.keep_let_in");
        let let_in = is_let_in.then_some(account);
        let told = self.device.phone.ask(call, |phone| phone.keep_let_in_to_talk(let_in));

        self.heed(told);
    }

    // A journal that cannot be read now says nothing of the network.
    fn awaits_pages(&self) -> Option<Awaits> {
        let call = CallName::new("talk.awaits_pages");
        let version = &self.device.app_version;
        let told = self.device.journal.ask(call, |journal| journal.awaits_pages(version));

        self.heed(told).unwrap_or(Some(Awaits::Answers))
    }

    fn read_page(&self, at: EpochMillis, zone: &str) -> Option<PageRead> {
        let call = CallName::new("talk.read_page");
        let here = self.device.in_zone(call, zone, |zone| {
            Ok((zone.day(at)?, zone.offset_seconds(at)))
        });
        let (today, offset_seconds) = self.heed(here)?;
        let today = Day::new(&today.text()).ok()?;

        let read = self.device.journal.read(call, |journal| Ok(journal.held_page(today)?.ok()));
        Some(PageRead {
            held: self.heed(read)?,
            offset_seconds,
        })
    }

    // One that is made over a certain page alone, and wrote nothing, found another there.
    fn save(&self, planned: Option<Binding>, save: SpokenSave) -> bool {
        let is_guarded = save.is_guarded();
        let plan = WritePlan::new(planned, self.device.clock.now());

        let answer = self.device.journal.act(CallName::new("talk.save"), plan, || {
            Ok(PageAct::Speak(save))
        });
        let (end, told) = answer.into_parts();
        let has_written = told.changed().contains(&Lane::Journal);
        self.heed(((), told));
        end == End::Done(()) && (has_written || !is_guarded)
    }

    fn forget_pass(&self) {
        self.device.forget_pass();
    }

    fn report(&self, call: CallName, word: &'static str) {
        let report = Report::new(call, Cause::word(word));

        self.heed(((), Turn::default().with_report(report)));
    }
}

impl Device {
    // Tells Talk one thing that happened, and answers what there is to do. Where that panics nothing of it goes on, and the microphone is let go of first.
    pub fn hear_talk(&self, heard: TalkHeard<'_>, zone: &str) -> (TalkTold, Turn) {
        let phone = PhoneAtTalk::new(self);
        let mut talk = self.talk.lock().unwrap_or_else(PoisonError::into_inner);

        let told = self.entry.run(CallName::new("talk.hear"), || {
            talk.hear(heard, zone, &phone)
        });
        match told {
            Ok(told) => (told, phone.into_turn()),
            Err(report) => {
                let broken = mem::take(&mut *talk);
                *talk = TalkDesk::after(broken);
                let told = talk.tell(self.moment().mono());
                (told, phone.into_turn().with_report(report))
            }
        }
    }

    // Keeps what Talk told of itself since it was asked last.
    pub fn record_talk(&self, source: &EventSource) -> Turn {
        let mut talk = self.talk.lock().unwrap_or_else(PoisonError::into_inner);
        let events = talk.figures().take_events();
        drop(talk);

        events
            .iter()
            .map(|event| self.record(event, source))
            .fold(Turn::default(), Turn::followed_by)
    }
}
