use device_app::store_on_phone::{StoreOnPhone, Tried};
use device_app::turn::Lane;

use crate::device::Device;
use crate::turn::TurnOut;

#[uniffi::export]
impl Device {
    // Where a person tries once more. Only a broken file is one they may have set aside.
    pub fn try_store(&self, store: StoreOnPhoneIo) -> StoreTurnOut {
        let (tried, turn) = self.0.try_store(store.into());

        StoreTurnOut {
            tried: TriedOut::from(tried),
            turn: TurnOut::from(&turn),
        }
    }

    // By the person's word alone. Its file stays on the phone, where no build looks for it, and a new one stands in its place.
    pub fn set_store_aside(&self, store: StoreOnPhoneIo) -> StoreTurnOut {
        let (tried, turn) = self.0.set_store_aside(store.into());

        StoreTurnOut {
            tried: TriedOut::from(tried),
            turn: TurnOut::from(&turn),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "StoreTurn")]
pub struct StoreTurnOut {
    pub tried: TriedOut,
    pub turn: TurnOut,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "StoreOnPhone")]
pub enum StoreOnPhoneIo {
    Roadmap,
    Journal,
    Gym,
    // What the app knows of itself, and no work of a person's.
    Phone,
}

impl From<StoreOnPhone> for StoreOnPhoneIo {
    fn from(store: StoreOnPhone) -> Self {
        match store {
            StoreOnPhone::Product(Lane::Roadmap) => StoreOnPhoneIo::Roadmap,
            StoreOnPhone::Product(Lane::Journal) => StoreOnPhoneIo::Journal,
            StoreOnPhone::Product(Lane::Gym) => StoreOnPhoneIo::Gym,
            StoreOnPhone::Phone => StoreOnPhoneIo::Phone,
        }
    }
}

impl From<StoreOnPhoneIo> for StoreOnPhone {
    fn from(store: StoreOnPhoneIo) -> Self {
        match store {
            StoreOnPhoneIo::Roadmap => StoreOnPhone::Product(Lane::Roadmap),
            StoreOnPhoneIo::Journal => StoreOnPhone::Product(Lane::Journal),
            StoreOnPhoneIo::Gym => StoreOnPhone::Product(Lane::Gym),
            StoreOnPhoneIo::Phone => StoreOnPhone::Phone,
        }
    }
}

// What another try at a store brought.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "StoreTried")]
pub enum TriedOut {
    Opens,
    // Room, time or a newer app may mend it.
    Shut,
    // No try mends it, so the person may have it set aside.
    Damaged,
}

impl From<Tried> for TriedOut {
    fn from(tried: Tried) -> Self {
        match tried {
            Tried::Opens => TriedOut::Opens,
            Tried::Shut => TriedOut::Shut,
            Tried::Damaged => TriedOut::Damaged,
        }
    }
}
