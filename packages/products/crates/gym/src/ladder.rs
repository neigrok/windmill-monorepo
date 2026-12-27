use crate::values::HeldLoad;

// A key beside a load: by how much it changes it, and the load it leads to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoadStep {
    by_kg: f64,
    to: HeldLoad,
}

impl LoadStep {
    // Negative where weight comes off.
    pub fn by_kg(&self) -> f64 {
        self.by_kg
    }

    pub fn to(&self) -> HeldLoad {
        self.to
    }
}

// The steps by which a lifter changes a load: the heavier it is, the longer they are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoadLadder {
    from: HeldLoad,
}

impl LoadLadder {
    pub fn new(from: HeldLoad) -> LoadLadder {
        LoadLadder { from }
    }

    // A long and a short one down, then a short and a long one up.
    pub fn steps(&self) -> [LoadStep; 4] {
        let kg = self.from.kg();
        let (short_down, long_down) = self.lengths(kg > 0.0);
        let (short_up, long_up) = self.lengths(kg < 0.0);

        [-long_down, -short_down, short_up, long_up].map(|by_kg| LoadStep {
            by_kg,
            to: self.from.changed_by(by_kg),
        })
    }

    // The short step and the long one. Where two kinds of steps meet, a step towards zero is one of the lighter kind.
    fn lengths(&self, is_towards_zero: bool) -> (f64, f64) {
        let size = self.from.kg().abs();
        let is_within = |bound: f64| size < bound || (is_towards_zero && size == bound);

        if is_within(20.0) {
            return (1.0, 2.5);
        }
        if is_within(50.0) {
            return (2.5, 5.0);
        }
        (2.5, 10.0)
    }
}
