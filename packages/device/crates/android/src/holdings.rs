use device_app::holdings::PhoneHoldings;
use device_gym::holding::{GymHolding, HoldingKind};

use crate::device::Device;
use crate::turn::TurnOut;

#[uniffi::export]
impl Device {
    // Asked while nobody is signed in, whenever a page shows it.
    pub fn holdings(&self) -> HoldingsTurnOut {
        let (holdings, turn) = self.0.holdings();

        HoldingsTurnOut {
            holdings: PhoneHoldingsOut::from(holdings),
            turn: TurnOut::from(&turn),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "HoldingsTurn")]
pub struct HoldingsTurnOut {
    pub holdings: PhoneHoldingsOut,
    pub turn: TurnOut,
}

// What a phone holds that nobody is signed in on.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "PhoneHoldings")]
pub struct PhoneHoldingsOut {
    pub pages: u32,
    // Its workouts, or the first other kind of which there is any.
    pub gym: Option<GymHoldingOut>,
    pub roadmaps: u32,
    // An account that signed out left changes here, which are there again once it signs in.
    pub is_work_kept: bool,
}

impl From<PhoneHoldings> for PhoneHoldingsOut {
    fn from(holdings: PhoneHoldings) -> Self {
        PhoneHoldingsOut {
            pages: holdings.pages() as u32,
            gym: holdings.gym().map(GymHoldingOut::from),
            roadmaps: holdings.roadmaps() as u32,
            is_work_kept: holdings.is_work_kept(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "GymHolding")]
pub struct GymHoldingOut {
    pub kind: GymHoldingKind,
    pub count: u32,
}

impl From<GymHolding> for GymHoldingOut {
    fn from(holding: GymHolding) -> Self {
        GymHoldingOut {
            kind: GymHoldingKind::from(holding.kind()),
            count: holding.count() as u32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum GymHoldingKind {
    Workouts,
    Routines,
    WeighIns,
    Notes,
    OwnMovements,
}

impl From<HoldingKind> for GymHoldingKind {
    fn from(kind: HoldingKind) -> Self {
        match kind {
            HoldingKind::Workouts => GymHoldingKind::Workouts,
            HoldingKind::Routines => GymHoldingKind::Routines,
            HoldingKind::WeighIns => GymHoldingKind::WeighIns,
            HoldingKind::Notes => GymHoldingKind::Notes,
            HoldingKind::OwnMovements => GymHoldingKind::OwnMovements,
        }
    }
}
