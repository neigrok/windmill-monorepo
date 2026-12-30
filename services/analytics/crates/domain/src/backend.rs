use crate::{CivilDate, Event, Feedback, Metric, Product, Sample, UnixMillis};
use std::fmt;
use std::time::Duration;

// BACKEND_READ_EVERY (spec §13).
pub const BACKEND_READ_EVERY: Duration = Duration::from_secs(15 * 60);
// CURSOR_LAG (spec §13): the cursor over events moves only past events recorded at least this long before the read, and
// only by whole minutes, which `events_cursor` cuts to.
pub const CURSOR_LAG: Duration = Duration::from_secs(60);
// DAYS_BACK (spec §13): how many closed days before today a reading asks the backend for, to count those not counted yet,
// so a day missed while the service was down or the backend could not be read is counted when it returns. It reaches
// past the month a report compares against.
pub const DAYS_BACK: i32 = 35;
// DAY_SETTLE (spec §13): a closed day is counted only once this long has passed since it closed, so a sign-up still
// committing at midnight and a paid period the subscription feed delivers late are in its count.
pub const DAY_SETTLE: Duration = Duration::from_secs(6 * 60 * 60);
// EVENT_STEP_MAX (spec §13): the most event ids one reading's step spans, so a backlog drains over several readings,
// each one scan that ends well within the reader's statement timeout.
pub const EVENT_STEP_MAX: i64 = 100_000;

// A day in the owner's time zone, from one midnight to the next (spec §3.2), as days since 1970-01-01.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(pub i32);

impl fmt::Display for Day {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        CivilDate(i64::from(self.0)).fmt(formatter)
    }
}

// The owner's time zone as Postgres names it, which decides where the owner's days begin and end (spec §3.2, §7): the
// service never computes a zone itself, and hands its name to Postgres only as a bound parameter. Neither Debug nor
// Display, so it can never be printed.
#[derive(Clone)]
pub struct TimeZone(String);

impl TimeZone {
    pub fn new(name: String) -> Self {
        Self(name)
    }

    // The zone's name, to bind as a statement's parameter and nowhere else.
    pub fn name(&self) -> &str {
        &self.0
    }
}

// An event's id in the backend's `events` table. Ids grow as events are recorded, though a transaction that commits late
// can make a lower one visible after a higher one, which CURSOR_LAG covers; a restore from a dump takes them back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventId(pub i64);

// A day closed in the owner's time zone, and the instant it closed: the instant the next day began there, as Postgres
// decides it on the reader's session (spec §3.2, §7). A day's counts stand at that instant, so nothing past the reading
// needs the zone, and a reading that counts several missed days places each at its own close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClosedDay {
    pub day: Day,
    pub closes_at: UnixMillis,
}

// One closed day, counted whole by one reading (spec §3.2, §7): the accounts created on it, the accounts active on it in
// each product, the paid periods started and refunded on it, and the feedback kept on it by what it is. A day is kept once; a later count of it is not kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountedDay {
    pub closed: ClosedDay,
    pub samples: Vec<Sample>,
}

impl CountedDay {
    pub fn new(
        closed: ClosedDay,
        created: i64,
        active: impl Fn(Product) -> i64,
        started: i64,
        refunded: i64,
        feedback: impl Fn(Feedback) -> i64,
    ) -> Self {
        let mut samples = vec![Sample::count(Metric::AccountsCreated, created)];
        samples.extend(
            Product::ALL
                .map(|product| Sample::count(Metric::AccountsActive(product), active(product))),
        );
        samples.extend([
            Sample::count(Metric::OnePeriodsStarted, started),
            Sample::count(Metric::OnePeriodsRefunded, refunded),
        ]);
        samples.extend(
            Feedback::ALL.map(|kept| Sample::count(Metric::FeedbackKept(kept), feedback(kept))),
        );
        Self { closed, samples }
    }
}

// How one reading moves the cursor over events (spec §3.2). It never moves back, but after a proven restore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorMove {
    // The first reading places the cursor where the backend's stands and counts nothing, so events recorded before the
    // service first read the backend are never counted.
    Place { at: EventId },
    // A step counts the events past `from` and through `through`: none when the backend's cursor has not moved past the
    // service's, and never more than EVENT_STEP_MAX ids.
    Count { from: EventId, through: EventId },
    // The backend holds no client event as high as the cursor, so its database was restored from a dump taken before the
    // cursor passed them. The cursor is placed again where the first reading would place it, and counts nothing.
    Restore { from: EventId, at: EventId },
}

impl CursorMove {
    // From the service's cursor, none before its first reading, to the backend's cursor `to`, CURSOR_LAG behind the
    // reading, given `last`, the highest id of an event a client recorded at any time.
    pub fn new(cursor: Option<EventId>, to: EventId, last: EventId) -> Self {
        let Some(from) = cursor else {
            return Self::Place { at: to };
        };
        if last < from {
            return Self::Restore { from, at: to };
        }
        let through = to.0.clamp(from.0, from.0.saturating_add(EVENT_STEP_MAX));
        Self::Count {
            from,
            through: EventId(through),
        }
    }

    // The ids past which, and through which, the move counts events, when it counts any.
    pub fn span(self) -> Option<(EventId, EventId)> {
        match self {
            Self::Count { from, through } if through > from => Some((from, through)),
            _ => None,
        }
    }
}

// One reading's move of the cursor, with each allowlisted name's count of the events it passed. It is kept only while the
// service's cursor still stands where the move began, so no event is counted twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventStep {
    pub cursor: CursorMove,
    pub samples: Vec<Sample>,
}

impl EventStep {
    // A step that counts holds each allowlisted name's count over its span, 0 where it has none; a move that places the
    // cursor holds none.
    pub fn new(cursor: CursorMove, counted: impl Fn(Event) -> i64) -> Self {
        let samples = match cursor {
            CursorMove::Place { .. } | CursorMove::Restore { .. } => Vec::new(),
            CursorMove::Count { .. } => {
                let spanned = cursor.span().is_some();
                Event::ALL
                    .iter()
                    .map(|&event| {
                        let count = if spanned { counted(event) } else { 0 };
                        Sample::count(Metric::EventsCounted(event), count)
                    })
                    .collect()
            }
        };
        Self { cursor, samples }
    }
}

// What the service holds of the backend's counts: where its cursor over events stands, none before its first reading, and
// which recent closed days it has counted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    pub cursor: Option<EventId>,
    pub days: Vec<Day>,
}

impl Counted {
    // Of the days the backend says have closed by `at`, those a reading at `at` counts: each one not counted yet that has
    // settled, in the order given.
    pub fn days_to_count(
        &self,
        closed: impl IntoIterator<Item = ClosedDay>,
        at: UnixMillis,
    ) -> Vec<ClosedDay> {
        let settled =
            |closed: &ClosedDay| closed.closes_at.0 + DAY_SETTLE.as_millis() as i64 <= at.0;
        closed
            .into_iter()
            .filter(|closed| settled(closed) && !self.days.contains(&closed.day))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BACKEND_READ_EVERY, ClosedDay, Counted, CountedDay, CursorMove, DAY_SETTLE, Day,
        EVENT_STEP_MAX, EventId, EventStep,
    };
    use crate::{Event, Feedback, Metric, Product, Sample, UnixMillis};
    use std::time::Duration;

    #[test]
    fn the_cursor_is_placed_first_then_steps_forward_at_most_event_step_max_and_moves_back_only_after_a_restore()
     {
        let from = Some(EventId(100));
        assert_eq!(
            CursorMove::new(None, EventId(500), EventId(900)),
            CursorMove::Place { at: EventId(500) }
        );
        assert_eq!(
            [
                40,
                99,
                100,
                101,
                500,
                100 + EVENT_STEP_MAX,
                101 + EVENT_STEP_MAX
            ]
            .map(|to| CursorMove::new(from, EventId(to), EventId(to.max(100)))),
            [
                CursorMove::Count {
                    from: EventId(100),
                    through: EventId(100)
                },
                CursorMove::Count {
                    from: EventId(100),
                    through: EventId(100)
                },
                CursorMove::Count {
                    from: EventId(100),
                    through: EventId(100)
                },
                CursorMove::Count {
                    from: EventId(100),
                    through: EventId(101)
                },
                CursorMove::Count {
                    from: EventId(100),
                    through: EventId(500)
                },
                CursorMove::Count {
                    from: EventId(100),
                    through: EventId(100 + EVENT_STEP_MAX)
                },
                CursorMove::Count {
                    from: EventId(100),
                    through: EventId(100 + EVENT_STEP_MAX)
                },
            ]
        );
        assert_eq!(
            [99, 100].map(|last| CursorMove::new(from, EventId(40), EventId(last))),
            [
                CursorMove::Restore {
                    from: EventId(100),
                    at: EventId(40)
                },
                CursorMove::Count {
                    from: EventId(100),
                    through: EventId(100)
                }
            ]
        );
        assert_eq!(
            [
                CursorMove::Place { at: EventId(500) },
                CursorMove::new(from, EventId(100), EventId(100)),
                CursorMove::new(from, EventId(500), EventId(500)),
                CursorMove::Restore {
                    from: EventId(100),
                    at: EventId(40)
                },
            ]
            .map(CursorMove::span),
            [None, None, Some((EventId(100), EventId(500))), None]
        );
    }

    #[test]
    fn a_step_counts_every_allowlisted_name_and_a_move_that_places_the_cursor_counts_none() {
        let counted = |event: Event| event.as_str().len() as i64;
        let every = |count: &dyn Fn(Event) -> i64| -> Vec<Sample> {
            Event::ALL
                .iter()
                .map(|&event| Sample::count(Metric::EventsCounted(event), count(event)))
                .collect()
        };
        let step = |cursor: CursorMove| EventStep::new(cursor, counted);

        assert_eq!(
            step(CursorMove::Count {
                from: EventId(100),
                through: EventId(500)
            })
            .samples,
            every(&counted)
        );
        assert_eq!(
            step(CursorMove::Count {
                from: EventId(100),
                through: EventId(100)
            })
            .samples,
            every(&|_| 0)
        );
        for cursor in [
            CursorMove::Place { at: EventId(500) },
            CursorMove::Restore {
                from: EventId(100),
                at: EventId(40),
            },
        ] {
            assert_eq!(
                step(cursor),
                EventStep {
                    cursor,
                    samples: vec![]
                }
            );
        }
    }

    #[test]
    fn a_day_is_counted_once_it_has_settled_and_only_if_it_is_not_counted_yet() {
        let closed = |day: i32, closes_at: i64| ClosedDay {
            day: Day(day),
            closes_at: UnixMillis(closes_at),
        };
        let settle = DAY_SETTLE.as_millis() as i64;
        let counted = Counted {
            cursor: None,
            days: vec![Day(1)],
        };
        let days = [closed(1, 0), closed(2, 1_000), closed(3, 2_000)];

        assert_eq!(
            counted.days_to_count(days, UnixMillis(1_000 + settle)),
            [closed(2, 1_000)]
        );
        assert_eq!(
            counted.days_to_count(days, UnixMillis(1_999 + settle)),
            [closed(2, 1_000)]
        );
        assert_eq!(
            counted.days_to_count(days, UnixMillis(2_000 + settle)),
            [closed(2, 1_000), closed(3, 2_000)]
        );
    }

    // REPORT_AT (spec §13) is 09:00 in the owner's zone, at least eight hours after the midnight a day closes at, even on
    // the morning the clocks go forward an hour: the morning report holds the day before it.
    #[test]
    fn a_closed_day_is_counted_before_the_morning_report() {
        assert!(DAY_SETTLE + BACKEND_READ_EVERY <= Duration::from_secs(8 * 60 * 60));
    }

    #[test]
    fn a_counted_day_holds_accounts_created_active_by_product_periods_started_and_refunded_and_feedback()
     {
        let active = |product: Product| match product {
            Product::Roadmap => 3,
            Product::Journal => 2,
            Product::Gym => 1,
        };
        let feedback = |feedback: Feedback| match feedback {
            Feedback::RoadmapReport => 5,
            Feedback::CoachAnswer => 6,
            Feedback::Other => 8,
        };
        let closed = ClosedDay {
            day: Day(20_429),
            closes_at: UnixMillis(1_765_170_000_000),
        };
        assert_eq!(
            CountedDay::new(closed, 7, active, 4, 1, feedback),
            CountedDay {
                closed,
                samples: vec![
                    Sample::count(Metric::AccountsCreated, 7),
                    Sample::count(Metric::AccountsActive(Product::Roadmap), 3),
                    Sample::count(Metric::AccountsActive(Product::Journal), 2),
                    Sample::count(Metric::AccountsActive(Product::Gym), 1),
                    Sample::count(Metric::OnePeriodsStarted, 4),
                    Sample::count(Metric::OnePeriodsRefunded, 1),
                    Sample::count(Metric::FeedbackKept(Feedback::RoadmapReport), 5),
                    Sample::count(Metric::FeedbackKept(Feedback::CoachAnswer), 6),
                    Sample::count(Metric::FeedbackKept(Feedback::Other), 8),
                ]
            }
        );
    }
}
