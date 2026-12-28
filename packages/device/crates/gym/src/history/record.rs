use device_kit::day::LocalDay;
use product_gym::ids::{MovementId, WorkoutId};
use product_gym::reads::progress::{Mark, MovementPoint, MovementSeries};
use product_gym::values::HeldLoad;

use crate::history::chart::{Chart, ChartWindow, Reading, Stretch};
use crate::history::past::History;

// A set and the day its workout began on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DatedSet {
    pub day: LocalDay,
    pub mark: Mark,
}

// The one number a record opens on: the best estimate or, of a movement that has none, the heaviest load.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Headline {
    Estimated(DatedSet),
    Heaviest(DatedSet),
}

// The best estimate of a workout, a dot of the chart.
#[derive(Clone, Debug, PartialEq)]
pub struct EstimatedSet {
    pub workout: WorkoutId,
    pub set: DatedSet,
    // Whether it is the best there ever was.
    pub is_best: bool,
}

// How a movement's estimate went within a window.
#[derive(Clone, Debug, PartialEq)]
pub struct Strength {
    workout_count: usize,
    estimates: Vec<EstimatedSet>,
    chart: Option<Chart>,
}

impl Strength {
    // Fewer dots, or all of them within less, draw no line anyone could read.
    const LEAST_DOT_COUNT: usize = 4;
    const LEAST_DAYS: i64 = 21;
    // More days than these without a workout of it is a gap.
    const USUAL_DAYS: i64 = 21;

    pub fn new(
        history: &History,
        series: &MovementSeries<'_>,
        best: Option<MovementPoint<'_>>,
        window: ChartWindow,
    ) -> Strength {
        let since = history.trained_since(window);
        let is_within =
            |point: &&MovementPoint<'_>| since.is_none_or(|since| history.day(point.at()) >= since);
        let points = series.estimated_points();
        let within: Vec<EstimatedSet> = points
            .iter()
            .filter(is_within)
            .filter_map(|point| {
                let mark = point.estimated()?;
                Some(EstimatedSet {
                    workout: point.workout().clone(),
                    set: DatedSet {
                        day: history.day(mark.at()),
                        mark,
                    },
                    is_best: best.is_some_and(|best| best.workout() == point.workout()),
                })
            })
            .collect();

        Strength {
            workout_count: series.points().iter().filter(is_within).count(),
            chart: Strength::drawn(history, &within, since),
            estimates: within,
        }
    }

    fn drawn(
        history: &History,
        estimates: &[EstimatedSet],
        since: Option<LocalDay>,
    ) -> Option<Chart> {
        let first = estimates.first()?;
        let last = estimates.last()?;
        let days = first.set.day.days_until(last.set.day);
        if estimates.len() < Strength::LEAST_DOT_COUNT || days < Strength::LEAST_DAYS {
            return None;
        }

        let readings = estimates.iter().filter_map(|estimate| {
            Some(Reading {
                day: estimate.set.day,
                at: History::instant(estimate.set.mark.at()),
                kg: estimate.set.mark.estimate_kg()?,
            })
        });
        let readings: Vec<Reading> = readings.collect();
        let from = match since {
            Some(since) => history.zone().start(since),
            None => History::instant(first.set.mark.at()),
        };
        let stretch = Stretch::new(from, history.now());
        Some(Chart::new(
            &readings,
            stretch,
            Strength::USUAL_DAYS,
            history.zone(),
        ))
    }

    // Every workout of the window that holds the movement, with an estimate or without.
    pub fn workout_count(&self) -> usize {
        self.workout_count
    }

    // Oldest first, one a dot of the chart.
    pub fn estimates(&self) -> &[EstimatedSet] {
        &self.estimates
    }

    // None while there is too little to draw.
    pub fn chart(&self) -> Option<&Chart> {
        self.chart.as_ref()
    }

    // The best of the window where neither the chart nor the headline tells of it.
    pub fn untold_best(&self) -> Option<DatedSet> {
        if self.chart.is_some() || self.estimates.iter().any(|estimate| estimate.is_best) {
            return None;
        }

        let sets = self.estimates.iter().map(|estimate| estimate.set);
        sets.reduce(
            |best, set| match set.mark.score().compare(&best.mark.score()).is_gt() {
                true => set,
                false => best,
            },
        )
    }
}

// A set that was a movement's best once, or is its heaviest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecordRow {
    pub set: DatedSet,
    pub is_heaviest: bool,
}

// Everything the log says of one movement.
#[derive(Clone, Debug, PartialEq)]
pub struct MovementRecord {
    headline: Option<Headline>,
    strength: Option<Strength>,
    rows: Vec<RecordRow>,
}

impl MovementRecord {
    pub fn new(history: &History, movement: &MovementId, window: ChartWindow) -> MovementRecord {
        let series = history.progress().series(movement);
        let dated = |mark: Mark| DatedSet {
            day: history.day(mark.at()),
            mark,
        };

        let best = series.best_point();
        let best_mark = best.and_then(|best| best.estimated());
        let heaviest =
            series.heaviest_point().filter(|top| top.heaviest().load() != HeldLoad::ZERO);
        let headline = match best_mark {
            Some(best) => Some(Headline::Estimated(dated(best))),
            None => heaviest.map(|top| Headline::Heaviest(dated(top.heaviest()))),
        };

        // Each best that another has passed since, newest first. A set that is the heaviest too is told once.
        let ladder = series.ladder_points();
        let passed = ladder.iter().rev().filter(|step| {
            let heaviest_set = heaviest.as_ref().map(|top| top.fact().heaviest().set());
            let own_set = step.fact().best_estimated().map(|set| set.set());
            best.is_none_or(|best| best.workout() != step.workout()) && own_set != heaviest_set
        });
        let passed = passed.filter_map(MovementPoint::estimated).map(|mark| RecordRow {
            set: dated(mark),
            is_heaviest: false,
        });
        let heaviest_row = heaviest.filter(|_| best.is_some()).map(|top| RecordRow {
            set: dated(top.heaviest()),
            is_heaviest: true,
        });

        // Where the heaviest load stands for it, there is no estimate that could have gone anywhere.
        let is_estimated = !matches!(headline, Some(Headline::Heaviest(_)));
        let strength = (is_estimated && series.workout_count() > 0)
            .then(|| Strength::new(history, &series, best, window));

        MovementRecord {
            headline,
            strength,
            rows: heaviest_row.into_iter().chain(passed).collect(),
        }
    }

    // None where it was never lifted with a load.
    pub fn headline(&self) -> Option<Headline> {
        self.headline
    }

    // None where no workout that is over holds it, and where its heaviest load is all there is to tell.
    pub fn strength(&self) -> Option<&Strength> {
        self.strength.as_ref()
    }

    // The heaviest set, then each best that was passed, newest first.
    pub fn rows(&self) -> &[RecordRow] {
        &self.rows
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sync_core::json::Json;

    use super::*;
    use crate::cases::{Case, CaseFile};
    use crate::history::samples::SampleLog;

    #[test]
    fn a_movement_s_record_is_what_the_shared_cases_say() {
        let file = CaseFile::new(include_str!(
            "../../../../../api-contract/gym/domain/training-reads.json"
        ));

        let mut answered = 0;
        for case in file.cases() {
            // This phone holds the whole log, or none of it.
            if case.verb() != "MovementProgress" || case.name().starts_with("partial history") {
                continue;
            }

            answered += 1;
            let name = case.name();
            let asked = case.asked();
            let expected = case.result().unwrap();
            let expected_id = |field: &str| Case::text(expected, field).map(str::to_owned);
            let expected_ids = |field: &str| -> Vec<String> {
                let ids = expected.get(field).unwrap().as_array().unwrap().iter();
                ids.map(|id| id.as_str().unwrap().to_owned()).collect()
            };

            let movement = MovementId::new(Case::text(asked, "exerciseId").unwrap()).unwrap();
            let is_windowed = asked.get("window").and_then(Json::as_bool) == Some(true);
            // One of the cases has workouts ahead of its own moment, which the log leaves for later.
            let later = case.now().after(Duration::from_secs(30 * 24 * 60 * 60));
            let (window, now) = match is_windowed {
                true => (ChartWindow::Recent, case.now()),
                false => (ChartWindow::All, later),
            };
            let history = case.history(now);
            let record = MovementRecord::new(&history, &movement, window);
            // A window has no records of its own on the page: those are of all there is.
            if !is_windowed {
                let series = history.progress().series(&movement);
                let best = series.best_point().map(|best| best.workout().as_str().to_owned());
                assert_eq!(best, expected_id("best"), "{name}");

                let heaviest = series.heaviest_point();
                let heaviest = heaviest.map(|top| top.workout().as_str().to_owned());
                assert_eq!(heaviest, expected_id("heaviest"), "{name}");
                let ladder = series.ladder_points();
                let ladder: Vec<&str> = ladder.iter().map(|step| step.workout().as_str()).collect();
                assert_eq!(ladder, expected_ids("records"), "{name}");
            }

            // Its heaviest load tells all there is of a movement without an estimate.
            let Some(strength) = record.strength() else {
                assert_eq!(expected_ids("estimates"), [""; 0], "{name}");
                continue;
            };
            assert_eq!(
                strength.workout_count(),
                expected_ids("sessions").len(),
                "{name}"
            );

            let estimates = strength.estimates().iter();
            let ids: Vec<&str> = estimates.map(|estimate| estimate.workout.as_str()).collect();
            assert_eq!(ids, expected_ids("estimates"), "{name}");
            assert_eq!(
                ids.last().map(|id| id.to_string()),
                expected_id("latest"),
                "{name}"
            );
            // The gaps of a chart that is too short to be drawn are shown nowhere.
            let expects_chart = expected.get("hasChart").and_then(Json::as_bool);
            assert_eq!(Some(strength.chart().is_some()), expects_chart, "{name}");
            let Some(chart) = strength.chart() else {
                continue;
            };
            let day = |gap: &Json, side: &str| {
                let id = WorkoutId::new(Case::text(gap, side).unwrap()).unwrap();
                history.workout(&id).unwrap().day()
            };
            let gaps = expected.get("gaps").unwrap().as_array().unwrap().iter();
            let gaps: Vec<_> = gaps.map(|gap| (day(gap, "before"), day(gap, "after"))).collect();
            let drawn: Vec<_> = chart.gaps().iter().map(|gap| (gap.after, gap.before)).collect();
            assert_eq!(drawn, gaps, "{name}");
        }

        assert_eq!(answered, 12);
    }

    #[test]
    fn a_record_tells_its_best_its_heaviest_and_what_was_passed_since() {
        let log = [
            ("2026-08-01", 80.0, 5),
            ("2026-08-20", 90.0, 5),
            ("2026-10-10", 110.0, 1),
            ("2026-10-15", 95.0, 8),
            ("2027-01-05", 90.0, 6),
        ];
        let log = log.into_iter().fold(SampleLog::new(), |log, (day, kg, reps)| {
            log.with_workout(
                &format!("{day}T10:00:00Z"),
                60,
                &[("bench-press", kg, reps)],
            )
        });
        let history = log.history("2027-01-15T18:00:00Z");
        let bench = MovementId::new("bench-press").unwrap();
        let words = |set: &DatedSet| {
            let reps = set.mark.reps().count();
            format!("{} {} × {reps}", set.day.text(), set.mark.load().kg())
        };

        let record = MovementRecord::new(&history, &bench, ChartWindow::All);
        let Some(Headline::Estimated(best)) = record.headline() else {
            panic!("a loaded set has an estimate");
        };
        assert_eq!(words(&best), "2026-10-15 95 × 8");
        let rows: Vec<String> = record.rows().iter().map(|row| words(&row.set)).collect();
        assert_eq!(
            rows,
            [
                "2026-10-10 110 × 1",
                "2026-08-20 90 × 5",
                "2026-08-01 80 × 5"
            ]
        );
        let is_heaviest: Vec<bool> = record.rows().iter().map(|row| row.is_heaviest).collect();
        assert_eq!(is_heaviest, [true, false, false]);
        let strength = record.strength().unwrap();
        assert_eq!(strength.chart().unwrap().dots().len(), 5);
        assert_eq!(strength.untold_best(), None);

        // Within twelve weeks there is one, too few to draw and no best of all.
        let recent = MovementRecord::new(&history, &bench, ChartWindow::Recent);
        let strength = recent.strength().unwrap();
        assert_eq!(strength.workout_count(), 1);
        assert_eq!(strength.chart(), None);
        let untold = strength.untold_best().as_ref().map(words);
        assert_eq!(untold.as_deref(), Some("2027-01-05 90 × 6"));
    }

    #[test]
    fn a_window_whose_chart_shows_its_best_does_not_tell_it_again() {
        let log = [
            ("2026-06-01", 120.0),
            ("2026-12-01", 100.0),
            ("2026-12-10", 101.0),
            ("2026-12-20", 102.0),
            ("2027-01-05", 103.0),
        ];
        let log = log.into_iter().fold(SampleLog::new(), |log, (day, kg)| {
            log.with_workout(&format!("{day}T10:00:00Z"), 60, &[("bench-press", kg, 5)])
        });
        let history = log.history("2027-01-15T18:00:00Z");
        let bench = MovementId::new("bench-press").unwrap();

        let record = MovementRecord::new(&history, &bench, ChartWindow::Recent);
        let strength = record.strength().unwrap();
        assert_eq!(strength.chart().unwrap().dots().len(), 4);
        assert!(strength.estimates().iter().all(|estimate| !estimate.is_best));
        assert_eq!(strength.untold_best(), None);
    }

    #[test]
    fn a_movement_without_an_estimate_opens_on_its_heaviest_load_or_on_nothing() {
        let log = SampleLog::new().with_workout(
            "2027-01-05T10:00:00Z",
            60,
            &[("back-squat", 60.0, 20), ("chin-up", 0.0, 8)],
        );
        let history = log.history("2027-01-15T18:00:00Z");
        let record = |movement: &str| {
            let movement = MovementId::new(movement).unwrap();
            MovementRecord::new(&history, &movement, ChartWindow::Recent)
        };

        let squat = record("back-squat");
        let Some(Headline::Heaviest(heaviest)) = squat.headline() else {
            panic!("twenty reps have no estimate");
        };
        assert_eq!(heaviest.mark.load().kg(), 60.0);
        assert_eq!(squat.rows(), []);
        assert_eq!(squat.strength(), None);

        let chin_up = record("chin-up");
        assert_eq!(chin_up.headline(), None);
        assert_eq!(chin_up.strength().map(Strength::workout_count), Some(1));
        assert_eq!(record("dip").strength(), None);
    }
}
