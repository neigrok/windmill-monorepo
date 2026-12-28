use std::cmp::Reverse;
use std::collections::BTreeSet;

use device_kit::day::{EpochMillis, LocalDay};
use product_gym::ids::WorkoutId;

use crate::history::moments::{Moment, MomentKind};
use crate::history::past::{DayWeight, History, PastWorkout};

// A line of the log.
#[derive(Clone, Debug, PartialEq)]
pub enum LogRow<'h> {
    Workout {
        past: &'h PastWorkout,
        // Whether it set a new best that no line of its own tells of.
        is_best: bool,
    },
    Moment(&'h Moment),
    Weight(&'h DayWeight),
}

impl LogRow<'_> {
    // Newest first. At one instant a workout stands over the best it set, that over a month and that over a weight.
    fn place(&self, history: &History) -> (Reverse<EpochMillis>, u8, String) {
        match self {
            LogRow::Workout { past, .. } => {
                let at = History::instant(past.span().started_at());
                (Reverse(at), 0, past.id().as_str().to_owned())
            }
            LogRow::Moment(moment) => match moment.kind() {
                MomentKind::Best { movement, .. } => {
                    (Reverse(moment.at()), 1, movement.as_str().to_owned())
                }
                MomentKind::FullMonth(first) => (Reverse(moment.at()), 2, first.text()),
            },
            LogRow::Weight(weight) => {
                let at = weight.time().unwrap_or_else(|| history.zone().start(weight.day()));
                (Reverse(at), 3, weight.day().text())
            }
        }
    }

    fn day(&self) -> LocalDay {
        match self {
            LogRow::Workout { past, .. } => past.day(),
            LogRow::Moment(moment) => moment.day(),
            LogRow::Weight(weight) => weight.day(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogDay<'h> {
    day: LocalDay,
    rows: Vec<LogRow<'h>>,
}

impl<'h> LogDay<'h> {
    pub fn day(&self) -> LocalDay {
        self.day
    }

    pub fn rows(&self) -> &[LogRow<'h>] {
        &self.rows
    }
}

// The newest workouts of a log by their days, with the weights and the moments between them. What is older than the last of them waits with the workouts that are.
#[derive(Clone, Debug, PartialEq)]
pub struct LogPage<'h> {
    days: Vec<LogDay<'h>>,
    workout_count: usize,
    has_older: bool,
    is_whole: bool,
}

impl<'h> LogPage<'h> {
    pub const WORKOUT_COUNT: usize = 30;

    // So many pages of it at once, for the one that is read last stands under the others.
    pub fn new(history: &'h History, page_count: usize) -> LogPage<'h> {
        let workout_count = history.workouts().len();
        let shown_count = page_count.saturating_mul(LogPage::WORKOUT_COUNT);
        let has_older = shown_count < workout_count;

        let shown: Vec<&PastWorkout> = history.workouts().iter().take(shown_count).collect();
        let shown_ids: BTreeSet<&WorkoutId> = shown.iter().map(|past| past.id()).collect();
        let oldest_day = shown.last().filter(|_| has_older).map(|past| past.day());
        let is_reached = |day: LocalDay| oldest_day.is_none_or(|oldest| day >= oldest);

        // A best is one of all that was ever lifted, so none is told of while some of that is still to come.
        let is_whole = history.is_whole();
        let moments = history.moments().said().iter().filter(|moment| match moment.kind() {
            MomentKind::Best { workout, .. } => is_whole && shown_ids.contains(workout),
            MomentKind::FullMonth(_) => is_reached(moment.day()),
        });
        let weights = history.weights().iter().filter(|weight| is_reached(weight.day()));

        let workouts = shown.iter().map(|past| LogRow::Workout {
            past,
            is_best: is_whole && history.moments().is_untold_best(past.id()),
        });
        let rows = workouts.chain(moments.map(LogRow::Moment)).chain(weights.map(LogRow::Weight));
        let mut rows: Vec<LogRow<'h>> = rows.collect();
        rows.sort_by_cached_key(|row| row.place(history));

        let mut days: Vec<LogDay<'h>> = Vec::new();
        for row in rows {
            match days.last_mut().filter(|last| last.day == row.day()) {
                Some(last) => last.rows.push(row),
                None => days.push(LogDay {
                    day: row.day(),
                    rows: vec![row],
                }),
            }
        }

        LogPage {
            days,
            workout_count,
            has_older,
            is_whole,
        }
    }

    // Newest first, and so are the rows of each.
    pub fn days(&self) -> &[LogDay<'h>] {
        &self.days
    }

    pub fn has_older(&self) -> bool {
        self.has_older
    }

    // How many workouts there are, said at the end of a log that has more than one and is all here.
    pub fn total(&self) -> Option<usize> {
        let is_at_the_end = self.is_whole && !self.has_older;

        Some(self.workout_count).filter(|count| is_at_the_end && *count > 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::samples::SampleLog;

    // The log as lines of text, a day before its rows.
    fn told(page: &LogPage<'_>) -> Vec<String> {
        let told = page.days().iter().flat_map(|day| {
            let rows = day.rows().iter().map(|row| match row {
                LogRow::Workout { past, is_best } => {
                    let medal = if *is_best { " best" } else { "" };
                    format!("  {}{medal}", past.id().as_str())
                }
                LogRow::Moment(moment) => match moment.kind() {
                    MomentKind::Best { movement, kg, .. } => {
                        format!("  {} {kg}", movement.as_str())
                    }
                    MomentKind::FullMonth(first) => format!("  all of {}", first.text()),
                },
                LogRow::Weight(weight) => {
                    let time = if weight.time().is_some() {
                        " timed"
                    } else {
                        ""
                    };
                    format!("  {} kg{time}", weight.weight().kg())
                }
            });
            std::iter::once(day.day().text()).chain(rows).collect::<Vec<String>>()
        });
        told.collect()
    }

    #[test]
    fn a_log_says_one_thing_a_week_between_its_workouts_and_weights() {
        let log = SampleLog::new()
            // Every week of February has a day of training, the last of which is in two months.
            .with_workout("2027-02-01T10:00:00Z", 60, &[("bench-press", 60.0, 1)])
            .with_workout("2027-02-08T10:00:00Z", 60, &[("bench-press", 60.0, 1)])
            .with_workout("2027-02-15T10:00:00Z", 60, &[("bench-press", 60.0, 1)])
            .with_workout("2027-02-22T10:00:00Z", 60, &[("back-squat", 100.0, 1)])
            // Two bests in one week: the later is said, and the earlier leaves its workout a mark.
            .with_workout("2027-03-01T10:00:00Z", 60, &[("bench-press", 62.5, 1)])
            .with_workout("2027-03-03T10:00:00Z", 60, &[("back-squat", 105.0, 1)])
            // Past midnight in Berlin.
            .with_workout("2027-03-09T23:30:00Z", 60, &[("back-squat", 90.0, 1)])
            .with_workout("2027-03-20T10:00:00Z", 60, &[("back-squat", 200.0, 1)])
            .with_weigh_in("2027-03-03", 80.0, "2027-03-03T09:00:00Z")
            .with_weigh_in("2027-03-01", 81.0, "2027-03-03T09:00:00Z")
            .with_weigh_in("2027-03-12", 79.0, "2027-03-10T09:00:00Z");

        let history = log.history("2027-03-10T12:00:00Z");
        let page = LogPage::new(&history, 1);
        assert_eq!(
            told(&page),
            [
                "2027-03-10",
                "  20270309T233000",
                "2027-03-03",
                "  20270303T100000",
                "  back-squat 105",
                "  80 kg timed",
                "2027-03-01",
                "  20270301T100000 best",
                "  81 kg",
                "2027-02-28",
                "  all of 2027-02-01",
                "2027-02-22",
                "  20270222T100000",
                "2027-02-15",
                "  20270215T100000",
                "2027-02-08",
                "  20270208T100000",
                "2027-02-01",
                "  20270201T100000",
            ]
        );
        assert_eq!(page.total(), Some(7));
    }

    #[test]
    fn no_workout_is_said_to_hold_a_best_before_all_of_the_log_is_here() {
        // Two bests in one week, of which one is said and the other leaves its workout a mark.
        let log = SampleLog::new()
            .with_workout(
                "2027-02-22T10:00:00Z",
                60,
                &[("back-squat", 100.0, 1), ("bench-press", 60.0, 1)],
            )
            .with_workout("2027-03-01T10:00:00Z", 60, &[("bench-press", 62.5, 1)])
            .with_workout("2027-03-03T10:00:00Z", 60, &[("back-squat", 105.0, 1)]);
        let whole = log.history("2027-03-10T12:00:00Z");
        let cut_short = log.cut_short().history("2027-03-10T12:00:00Z");

        assert_eq!(
            told(&LogPage::new(&whole, 1)),
            [
                "2027-03-03",
                "  20270303T100000",
                "  back-squat 105",
                "2027-03-01",
                "  20270301T100000 best",
                "2027-02-22",
                "  20270222T100000",
            ]
        );
        assert_eq!(
            told(&LogPage::new(&cut_short, 1)),
            [
                "2027-03-03",
                "  20270303T100000",
                "2027-03-01",
                "  20270301T100000",
                "2027-02-22",
                "  20270222T100000",
            ]
        );
    }

    #[test]
    fn an_older_page_brings_what_lies_between_its_workouts() {
        let log = (1..=31).fold(SampleLog::new(), |log, day| {
            let start = format!("2027-01-{day:02}T10:00:00Z");
            log.with_workout(&start, 60, &[("back-squat", 100.0 + f64::from(day), 1)])
        });
        let log = log.with_weigh_in("2027-01-01", 80.0, "2027-01-01T11:00:00Z").with_weigh_in(
            "2027-01-02",
            81.0,
            "2027-01-02T11:00:00Z",
        );
        let history = log.history("2027-02-01T10:00:00Z");

        let first = LogPage::new(&history, 1);
        let last_lines = ["2027-01-02", "  81 kg timed", "  20270102T100000 best"];
        assert!(told(&first).ends_with(&last_lines.map(str::to_owned)));
        assert_eq!((first.has_older(), first.total()), (true, None));

        let both = LogPage::new(&history, 2);
        let last_lines = ["2027-01-01", "  80 kg timed", "  20270101T100000"];
        assert!(told(&both).ends_with(&last_lines.map(str::to_owned)));
        assert_eq!((both.has_older(), both.total()), (false, Some(31)));

        // Until the rest has come nobody can say how many there are.
        let cut_short = log.cut_short().history("2027-02-01T10:00:00Z");
        let page = LogPage::new(&cut_short, 2);
        assert_eq!((page.has_older(), page.total()), (false, None));

        let alone = SampleLog::new().with_workout("2027-01-01T10:00:00Z", 60, &[]);
        let alone = alone.history("2027-02-01T10:00:00Z");
        assert_eq!(LogPage::new(&alone, 1).total(), None);
    }
}
