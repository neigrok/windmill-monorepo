use crate::{Event, Metric, Product, Sample};
use std::time::Duration;

// BACKEND_READ_EVERY (spec §13).
pub const BACKEND_READ_EVERY: Duration = Duration::from_secs(15 * 60);
// CURSOR_LAG (spec §13): the cursor over events moves only past events recorded at least this long before the read, and
// only by whole minutes, which `events_cursor` cuts to.
pub const CURSOR_LAG: Duration = Duration::from_secs(60);
// DAYS_BACK (spec §13): how many closed days before today a reading counts when it finds them not yet counted, so a day
// missed while the service was down or the backend could not be read is counted when it returns. It reaches past the
// month a report compares against.
pub const DAYS_BACK: i32 = 35;

// A day in the owner's time zone, from one midnight to the next (spec §3.2), as days since 1970-01-01.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(pub i32);

// An event's id in the backend's `events` table. Ids grow as events are recorded, though a transaction that commits late
// can make a lower one visible after a higher one, which CURSOR_LAG covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventId(pub i64);

// One closed day, counted whole by one reading (spec §3.2, §7): the accounts created on it, the accounts active on it in
// each product, and the paid periods started and refunded on it. A day is kept once; a later count of it is not kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountedDay {
    pub day: Day,
    pub samples: Vec<Sample>,
}

impl CountedDay {
    pub fn new(
        day: Day,
        created: i64,
        active: impl Fn(Product) -> i64,
        started: i64,
        refunded: i64,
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
        Self { day, samples }
    }
}

// One move of the cursor over events (spec §3.2): from where the service's cursor stood, none before its first reading, to
// where the backend's stands, with each allowlisted name's count of the events past the one and up to the other. It is
// kept only while the service's cursor still stands where the step began, so no event is counted twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventStep {
    pub from: Option<EventId>,
    pub to: EventId,
    pub samples: Vec<Sample>,
}

impl EventStep {
    // The ids past which, and up to which, a step from `from` to `to` counts events: none on the first reading, which only
    // places the cursor, so events recorded before the service first read the backend are never counted; and none where
    // the backend's cursor has not moved past the service's. One behind it, as after the backend's database was restored,
    // counts nothing, and the cursor follows it back.
    pub fn span(from: Option<EventId>, to: EventId) -> Option<(EventId, EventId)> {
        from.filter(|&from| to > from).map(|from| (from, to))
    }

    // Every step but the first holds each allowlisted name's count over its span, 0 where it has none.
    pub fn new(from: Option<EventId>, to: EventId, counted: impl Fn(Event) -> i64) -> Self {
        let spanned = Self::span(from, to).is_some();
        let samples = match from {
            None => Vec::new(),
            Some(_) => Event::ALL
                .iter()
                .map(|&event| {
                    let count = if spanned { counted(event) } else { 0 };
                    Sample::count(Metric::EventsCounted(event), count)
                })
                .collect(),
        };
        Self { from, to, samples }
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
    // The closed days a reading on `today` counts, oldest first: each of the DAYS_BACK days before today not counted yet.
    pub fn days_to_count(&self, today: Day) -> Vec<Day> {
        (today.0 - DAYS_BACK..today.0)
            .map(Day)
            .filter(|day| !self.days.contains(day))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Counted, CountedDay, DAYS_BACK, Day, EventId, EventStep};
    use crate::{Event, Metric, Product, Sample};

    #[test]
    fn a_reading_counts_each_of_the_closed_days_before_today_it_has_not_counted_oldest_first() {
        let today = Day(20_430);
        let never = Counted::default();
        let yesterday_done = Counted {
            cursor: None,
            days: vec![Day(20_429), Day(20_400)],
        };
        let all_done = Counted {
            cursor: None,
            days: (20_430 - DAYS_BACK..20_431).map(Day).collect(),
        };

        assert_eq!(
            never.days_to_count(today),
            (20_395..20_430).map(Day).collect::<Vec<_>>()
        );
        assert_eq!(never.days_to_count(today).len(), 35);
        assert_eq!(
            yesterday_done.days_to_count(today),
            (20_395..20_429)
                .filter(|day| *day != 20_400)
                .map(Day)
                .collect::<Vec<_>>()
        );
        assert_eq!(all_done.days_to_count(today), []);
    }

    #[test]
    fn events_are_counted_only_past_the_cursor_the_service_holds_and_only_when_the_backends_moved_past_it()
     {
        assert_eq!(EventStep::span(None, EventId(500)), None);
        assert_eq!(
            [99, 100, 101, 500].map(|to| EventStep::span(Some(EventId(100)), EventId(to))),
            [
                None,
                None,
                Some((EventId(100), EventId(101))),
                Some((EventId(100), EventId(500)))
            ]
        );
    }

    #[test]
    fn a_step_counts_every_allowlisted_name_except_on_the_first_reading_and_nothing_when_the_backend_did_not_move_on()
     {
        let counted = |event: Event| event.as_str().len() as i64;
        let every = |count: &dyn Fn(Event) -> i64| -> Vec<Sample> {
            Event::ALL
                .iter()
                .map(|&event| Sample::count(Metric::EventsCounted(event), count(event)))
                .collect()
        };

        assert_eq!(
            EventStep::new(None, EventId(500), counted),
            EventStep {
                from: None,
                to: EventId(500),
                samples: vec![]
            }
        );
        assert_eq!(
            EventStep::new(Some(EventId(100)), EventId(500), counted).samples,
            every(&counted)
        );
        for to in [100, 40] {
            assert_eq!(
                EventStep::new(Some(EventId(100)), EventId(to), counted),
                EventStep {
                    from: Some(EventId(100)),
                    to: EventId(to),
                    samples: every(&|_| 0)
                }
            );
        }
    }

    #[test]
    fn a_counted_day_holds_accounts_created_active_by_product_and_periods_started_and_refunded() {
        let active = |product: Product| match product {
            Product::Roadmap => 3,
            Product::Journal => 2,
            Product::Gym => 1,
        };
        assert_eq!(
            CountedDay::new(Day(20_429), 7, active, 4, 1),
            CountedDay {
                day: Day(20_429),
                samples: vec![
                    Sample::count(Metric::AccountsCreated, 7),
                    Sample::count(Metric::AccountsActive(Product::Roadmap), 3),
                    Sample::count(Metric::AccountsActive(Product::Journal), 2),
                    Sample::count(Metric::AccountsActive(Product::Gym), 1),
                    Sample::count(Metric::OnePeriodsStarted, 4),
                    Sample::count(Metric::OnePeriodsRefunded, 1),
                ]
            }
        );
    }
}
