use crate::plan::{SetTarget, Targets};
use crate::values::{HeldLoad, Reps};
use crate::workout::{LoggedSet, NotedSet};

// The load and the reps a set still to lift starts from, for the lifter to change or to log as they are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prefill {
    load: HeldLoad,
    reps: Reps,
}

impl Prefill {
    // A set at a place counted from none, after the one logged just before it. Where every set is asked the same, the lifter's own last set goes on. Where they differ, each place has its own target, then its own set of last time. An empty bar where nothing says better.
    pub fn new(
        place: usize,
        just_logged: Option<&LoggedSet>,
        targets: &Targets,
        last_time: &[NotedSet],
    ) -> Prefill {
        let is_straight = targets.is_straight();
        if let Some(logged) = just_logged.filter(|_| is_straight) {
            return Prefill {
                load: logged.load(),
                reps: logged.reps(),
            };
        }

        let scheme = targets.sets().unwrap_or_default();
        let target = match is_straight {
            true => scheme.first(),
            false => scheme.get(place),
        };
        let past_load = match is_straight {
            true => last_time.last(),
            false => last_time.get(place),
        };
        let past_reps = match is_straight {
            true => last_time.first(),
            false => last_time.get(place),
        };

        let load = target.and_then(SetTarget::load);
        let load = load.or(past_load.map(|noted| noted.set().load()));
        let reps = target.and_then(SetTarget::reps).map(|reps| reps.logged());
        let reps = reps.or(past_reps.map(|noted| noted.set().reps()));
        Prefill {
            load: load.or(just_logged.map(LoggedSet::load)).unwrap_or(HeldLoad::EMPTY_BAR),
            reps: reps.or(just_logged.map(LoggedSet::reps)).unwrap_or(Reps::FIRST_TIME),
        }
    }

    // The loads the plan expects of its sets after the ones lifted. What was lifted today never enters it, and one that last time alone could tell is none where last time is not read yet.
    pub fn expected_loads(
        lifted: usize,
        targets: &Targets,
        last_time: Option<&[NotedSet]>,
    ) -> Vec<Option<HeldLoad>> {
        let scheme = targets.sets().unwrap_or_default();
        let asked = scheme.iter().enumerate().skip(lifted);

        asked
            .map(|(place, target)| match (last_time, targets.is_straight()) {
                (Some(sets), _) => Some(Prefill::new(place, None, targets, sets).load),
                (None, true) => scheme.first().and_then(SetTarget::load),
                (None, false) => target.load(),
            })
            .collect()
    }

    pub fn load(&self) -> HeldLoad {
        self.load
    }

    pub fn reps(&self) -> Reps {
        self.reps
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{MovementId, SetId, WorkoutId};
    use crate::time::EpochMillis;

    #[test]
    fn a_line_left_to_the_lifter_starts_from_the_last_load_and_the_first_reps_of_last_time() {
        let noted = |id: &str, kg: f64, reps: i64| {
            let set = LoggedSet::new(
                SetId::new(id).unwrap(),
                WorkoutId::new("workout-1").unwrap(),
                MovementId::new("back-squat").unwrap(),
                HeldLoad::new(kg).unwrap(),
                Reps::new(reps).unwrap(),
                EpochMillis::new(5000),
            );
            NotedSet::new(set, String::new())
        };
        let last_time = [noted("set-0001", 80.0, 8), noted("set-0002", 100.0, 3)];

        let prefill = Prefill::new(0, None, &Targets::default(), &last_time);

        assert_eq!((prefill.load().kg(), prefill.reps().count()), (100.0, 8));
    }
}
