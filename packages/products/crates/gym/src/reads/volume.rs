use crate::ids::SetId;
use crate::movement::{LoadCount, Movement, Movements};
use crate::values::{HeldLoad, Kg, Reps};
use crate::workout::LoggedSet;

// How many times over a set moves the load it is logged with: twice for a pair of dumbbells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadsMoved(LoadCount);

impl LoadsMoved {
    pub fn new(movement: &Movement) -> LoadsMoved {
        LoadsMoved(movement.dumbbells().unwrap_or(LoadCount::One))
    }

    // As a link froze it.
    pub fn frozen(count: LoadCount) -> LoadsMoved {
        LoadsMoved(count)
    }

    pub fn count(self) -> u32 {
        self.0.count()
    }
}

// A set's share of the tonnage. An assisted one moves nothing; one of no known movement is not told.
#[derive(Clone, Debug, PartialEq)]
pub struct SetVolume {
    set: SetId,
    kg: Option<Kg>,
}

impl SetVolume {
    pub fn all(sets: &[LoggedSet], movements: &Movements) -> Vec<SetVolume> {
        sets.iter()
            .map(|set| {
                let moved =
                    movements.find(set.movement()).map(|movement| LoadsMoved::new(&movement));
                SetVolume::new(set.id().clone(), set.load(), set.reps(), moved)
            })
            .collect()
    }

    pub fn new(set: SetId, load: HeldLoad, reps: Reps, moved: Option<LoadsMoved>) -> SetVolume {
        let kg = moved
            .map(|moved| load.kg().max(0.0) * f64::from(reps.count()) * f64::from(moved.count()))
            .filter(|kg| kg.is_finite());

        SetVolume {
            set,
            kg: kg.map(Kg::new),
        }
    }

    // Summed in the order of the sets' ids, so every reader of the same sets comes to the same float.
    pub fn total_kg(mut parts: Vec<SetVolume>) -> Option<f64> {
        order::sort_by(&mut parts, |left, right| left.set.cmp(&right.set));

        let total = parts.iter().try_fold(0.0, |total, part| part.kg.map(|kg| total + kg.get()))?;
        Some(total).filter(|total| total.is_finite())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tonnage_counts_a_pair_twice_and_an_assisted_set_for_nothing() {
        let part = |id: &str, kg: f64, reps: i64, moved: Option<LoadsMoved>| {
            let set = SetId::new(id).unwrap();
            SetVolume::new(
                set,
                HeldLoad::new(kg).unwrap(),
                Reps::new(reps).unwrap(),
                moved,
            )
        };
        let bar = part("set-bar00", 100.0, 5, Some(LoadsMoved(LoadCount::One)));
        let pair = part("set-pair0", 20.0, 10, Some(LoadsMoved(LoadCount::Pair)));
        let assisted = part("set-dip00", -20.0, 8, Some(LoadsMoved(LoadCount::One)));
        let unknown = part("set-gone0", 50.0, 5, None);

        assert_eq!(
            SetVolume::total_kg(vec![pair.clone(), assisted, bar.clone()]),
            Some(900.0)
        );
        assert_eq!(SetVolume::total_kg(vec![bar, pair, unknown]), None);
    }

    #[test]
    fn a_workout_without_sets_moves_a_zero_with_no_sign() {
        let total = SetVolume::total_kg(vec![]).unwrap();
        assert_eq!(total, 0.0);
        assert!(total.is_sign_positive());
    }

    #[test]
    fn tonnage_is_one_float_whatever_order_the_sets_are_read_in_and_none_past_the_largest() {
        let part = |id: &str, kg: f64| {
            let set = SetId::new(id).unwrap();
            let load = HeldLoad::new(kg).unwrap();
            SetVolume::new(
                set,
                load,
                Reps::new(1).unwrap(),
                Some(LoadsMoved(LoadCount::One)),
            )
        };
        let first = part("set-0001", 1.0);
        let second = part("set-0002", 1.0);
        let heavy = part("set-0003", 1e16);

        assert_eq!(
            SetVolume::total_kg(vec![heavy.clone(), second.clone(), first.clone()]),
            Some(10_000_000_000_000_002.0)
        );
        assert_eq!(
            SetVolume::total_kg(vec![first, heavy, second]),
            Some(10_000_000_000_000_002.0)
        );
        assert_eq!(
            SetVolume::total_kg(vec![part("set-0004", 1e308), part("set-0005", 1e308)]),
            None
        );
    }
}
