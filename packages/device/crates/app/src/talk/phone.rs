use device_account::phone_stores::SignedIn;
use device_ai::ids::CallIds;
use device_journal::talk::spoken_save::{HeldPage, SpokenSave};
use device_kit::acts::Held;
use device_kit::day::EpochMillis;
use device_kit::syncing::awaits::Awaits;
use sync_core::id::AccountId;
use sync_replica::clock::ClockReading;
use sync_replica::model::replica_meta::Binding;

use crate::report::CallName;

// Today's page with the mark on it, and how far the phone's clock is ahead of UTC.
#[derive(Clone, Debug)]
pub struct PageRead {
    pub held: Held<HeldPage>,
    pub offset_seconds: i32,
}

// What Talk asks of the phone that it runs on.
pub trait TalkPhone {
    fn now(&self) -> ClockReading;

    fn calls(&self) -> Box<dyn CallIds>;

    fn is_connected(&self) -> bool;

    // Nobody, where the phone cannot say.
    fn signed_in(&self) -> SignedIn;

    fn is_turned_on(&self, account: &AccountId) -> bool;

    // Whether the last check of a press on this phone let this person in.
    fn was_let_in(&self, account: &AccountId) -> bool;

    fn keep_let_in(&self, account: &AccountId, is_let_in: bool);

    // What the rest of the account's pages waits for. None where they are all here.
    fn awaits_pages(&self) -> Option<Awaits>;

    // The page of the day it is then in the zone. None where it could not be read.
    fn read_page(&self, at: EpochMillis, zone: &str) -> Option<PageRead>;

    // Whether the store took it.
    fn save(&self, planned: Option<Binding>, save: SpokenSave) -> bool;

    fn forget_pass(&self);

    fn report(&self, call: CallName, word: &'static str);
}
