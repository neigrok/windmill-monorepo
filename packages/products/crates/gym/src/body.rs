use std::time::Duration;

use crate::errors::ValueError;
use crate::time::{Day, EpochMillis};
use crate::values::{Kg, RestSeconds};

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct BodyWeight(Kg);

impl BodyWeight {
    pub const MIN_KG: f64 = 20.0;
    pub const MAX_KG: f64 = 400.0;

    pub fn new(kg: f64) -> Result<BodyWeight, ValueError> {
        if !(BodyWeight::MIN_KG..=BodyWeight::MAX_KG).contains(&kg) {
            return Err(ValueError::BodyWeight);
        }

        Ok(BodyWeight(Kg::new(kg)))
    }

    pub fn kg(self) -> f64 {
        self.0.get()
    }
}

// What the lifter weighed on a day, one to a day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeighIn {
    day: Day,
    weight: BodyWeight,
    recorded_at: EpochMillis,
}

impl WeighIn {
    // The furthest a calendar runs ahead of UTC's is under a day.
    pub const AHEAD: Duration = Duration::from_secs(24 * 60 * 60);

    pub fn new(day: Day, weight: BodyWeight, recorded_at: EpochMillis) -> WeighIn {
        WeighIn {
            day,
            weight,
            recorded_at,
        }
    }

    pub fn day(&self) -> Day {
        self.day
    }

    pub fn weight(&self) -> BodyWeight {
        self.weight
    }

    pub fn recorded_at(&self) -> EpochMillis {
        self.recorded_at
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Units {
    Kilograms,
    Pounds,
}

impl Units {
    pub fn all() -> [Units; 2] {
        [Units::Kilograms, Units::Pounds]
    }

    pub fn name(self) -> &'static str {
        match self {
            Units::Kilograms => "kg",
            Units::Pounds => "lb",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preferences {
    units: Units,
    rest: Option<RestSeconds>,
    rest_sound: bool,
    confirm_haptic: bool,
    confirm_sound: bool,
}

impl Preferences {
    // What an account that never set any goes by.
    pub const UNSET: Preferences = Preferences {
        units: Units::Kilograms,
        rest: None,
        rest_sound: true,
        confirm_haptic: true,
        confirm_sound: false,
    };

    pub fn new(
        units: Units,
        rest: Option<RestSeconds>,
        rest_sound: bool,
        confirm_haptic: bool,
        confirm_sound: bool,
    ) -> Preferences {
        Preferences {
            units,
            rest,
            rest_sound,
            confirm_haptic,
            confirm_sound,
        }
    }

    pub fn units(&self) -> Units {
        self.units
    }

    pub fn rest(&self) -> Option<RestSeconds> {
        self.rest
    }

    pub fn rest_sound(&self) -> bool {
        self.rest_sound
    }

    pub fn confirm_haptic(&self) -> bool {
        self.confirm_haptic
    }

    pub fn confirm_sound(&self) -> bool {
        self.confirm_sound
    }
}
