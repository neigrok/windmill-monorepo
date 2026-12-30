use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use device_kit::day::{EpochMillis, LocalDay};
use device_kit::errors::DayError;
use device_kit::zone::Zone;
use product_gym::ids::{MovementId, WorkoutId};
use product_gym::reads::progress::{Mark, Progress};

use crate::history::past::History;

#[derive(Clone, Debug, PartialEq)]
pub enum MomentKind {
    // An estimate that beat every one before it, as the log states it.
    Best {
        movement: MovementId,
        workout: WorkoutId,
        kg: f64,
    },
    // A month that is over and had a workout in every week of it, by its first day.
    FullMonth(LocalDay),
}

// Something the log says between its workouts.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    at: EpochMillis,
    day: LocalDay,
    kind: MomentKind,
}

impl Moment {
    pub fn at(&self) -> EpochMillis {
        self.at
    }

    pub fn day(&self) -> LocalDay {
        self.day
    }

    pub fn kind(&self) -> &MomentKind {
        &self.kind
    }

    // Of a week's moments the least one is said: a best before a month, then the newest, then the first by name.
    fn rank(&self) -> (bool, Reverse<EpochMillis>, String) {
        match &self.kind {
            MomentKind::Best {
                movement, workout, ..
            } => {
                let name = format!("{}:{}", movement.as_str(), workout.as_str());
                (false, Reverse(self.at), name)
            }
            MomentKind::FullMonth(first) => (true, Reverse(self.at), first.text()),
        }
    }
}

// What stands out in a whole log. It says one thing a week, from Monday on, so a good week does not drown its workouts.
#[derive(Clone, Debug, PartialEq)]
pub struct Moments {
    said: Vec<Moment>,
    // Every workout that set a new best, and those a said moment tells of.
    best_workouts: BTreeSet<WorkoutId>,
    told_workouts: BTreeSet<WorkoutId>,
}

impl Moments {
    pub fn new(progress: &Progress, zone: &Zone, today: LocalDay) -> Result<Moments, DayError> {
        let bests = Moments::bests(progress, zone)?;
        let best_workouts = bests.iter().filter_map(Moments::told_workout).cloned().collect();
        let months = Moments::full_months(progress, zone, today)?;

        let mut by_week: BTreeMap<LocalDay, Moment> = BTreeMap::new();
        for moment in bests.into_iter().chain(months) {
            let week = moment.day.monday();
            let is_said = by_week.get(&week).is_none_or(|said| moment.rank() < said.rank());
            if is_said {
                by_week.insert(week, moment);
            }
        }

        let said: Vec<Moment> = by_week.into_values().collect();
        Ok(Moments {
            told_workouts: said.iter().filter_map(Moments::told_workout).cloned().collect(),
            best_workouts,
            said,
        })
    }

    // Each step of each movement after its first, which only says where it began.
    fn bests(progress: &Progress, zone: &Zone) -> Result<Vec<Moment>, DayError> {
        let facts = progress.workouts().iter().flat_map(|workout| workout.movements());
        let movements: BTreeSet<&MovementId> = facts.map(|fact| fact.movement()).collect();

        let mut bests = Vec::new();
        for movement in movements {
            for step in progress.series(movement).ladder_points().iter().skip(1) {
                let Some(kg) = step.estimated().as_ref().and_then(Mark::stated_kg) else {
                    continue;
                };
                let at = History::instant(step.at());
                bests.push(Moment {
                    at,
                    day: zone.day(at)?,
                    kind: MomentKind::Best {
                        movement: movement.clone(),
                        workout: step.workout().clone(),
                        kg,
                    },
                });
            }
        }
        Ok(bests)
    }

    // A month's weeks are all that hold a day of it, and a workout counts for the month of its own day.
    fn full_months(
        progress: &Progress,
        zone: &Zone,
        today: LocalDay,
    ) -> Result<Vec<Moment>, DayError> {
        let mut trained_weeks: BTreeMap<LocalDay, BTreeSet<LocalDay>> = BTreeMap::new();
        for workout in progress.workouts() {
            let day = zone.day(History::instant(workout.started_at()))?;
            trained_weeks.entry(day.first_of_month()).or_default().insert(day.monday());
        }

        let past = trained_weeks.range(..today.first_of_month());
        let full = past.filter(|(first, weeks)| {
            let days = first.monday().days_until(first.last_of_month().monday());
            weeks.len() as i64 == days / 7 + 1
        });
        let moments = full.map(|(first, _)| {
            let last = first.last_of_month();
            Moment {
                at: zone.start(last),
                day: last,
                kind: MomentKind::FullMonth(*first),
            }
        });
        Ok(moments.collect())
    }

    fn told_workout(moment: &Moment) -> Option<&WorkoutId> {
        match &moment.kind {
            MomentKind::Best { workout, .. } => Some(workout),
            MomentKind::FullMonth(_) => None,
        }
    }

    // Oldest first.
    pub fn said(&self) -> &[Moment] {
        &self.said
    }

    // Whether a workout set a new best that no moment tells of.
    pub fn is_untold_best(&self, workout: &WorkoutId) -> bool {
        self.best_workouts.contains(workout) && !self.told_workouts.contains(workout)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::cases::CaseFile;
    use crate::history::samples::SampleLog;

    #[test]
    fn a_new_best_is_what_the_shared_cases_say() {
        let file = CaseFile::new(include_str!(
            "../../../../../api-contract/gym/domain/training-reads.json"
        ));

        let mut answered = 0;
        for case in file.cases() {
            // This phone holds the whole log, or none of it.
            let is_partial = case.name().contains("partial history");
            if case.verb() != "ProgressRecords" || is_partial {
                continue;
            }

            answered += 1;
            // One of the cases has workouts ahead of its own moment, which the log leaves for later.
            let history = case.history(case.now().after(Duration::from_secs(30 * 24 * 60 * 60)));
            let bests = Moments::bests(history.progress(), history.zone()).unwrap();
            let bests = bests.iter().map(|best| match best.kind() {
                MomentKind::Best {
                    movement,
                    workout,
                    kg,
                } => (movement.as_str(), workout.as_str(), *kg),
                MomentKind::FullMonth(first) => panic!("{first:?} is no best"),
            });
            let bests: Vec<(&str, &str, f64)> = bests.collect();

            let expected = case.result().unwrap().get("movements").unwrap();
            let expected = expected.as_object().unwrap().members().iter();
            let expected = expected.flat_map(|(movement, records)| {
                let records = records.as_array().unwrap().iter();
                records.map(move |record| {
                    let workout = record.get("session").unwrap().as_str().unwrap();
                    let kg = record.get("estimate").unwrap().as_number().unwrap().get();
                    (&**movement, workout, kg)
                })
            });
            assert_eq!(bests, expected.collect::<Vec<_>>(), "{}", case.name());
        }

        assert_eq!(answered, 5);
    }

    #[test]
    fn a_month_trained_in_each_of_its_weeks_is_told_once_it_is_over() {
        let log = ["01", "08", "15", "22"].into_iter().fold(SampleLog::new(), |log, day| {
            let start = format!("2027-02-{day}T10:00:00Z");
            log.with_workout(&start, 60, &[("bench-press", 60.0, 5)])
        });
        let told = |now: &str| -> Vec<String> {
            let history = log.history(now);
            let days = history.moments().said().iter().map(|moment| moment.day().text());
            days.collect()
        };

        assert_eq!(told("2027-02-28T12:00:00Z"), [""; 0]);
        assert_eq!(told("2027-03-01T12:00:00Z"), ["2027-02-28"]);
    }
}
