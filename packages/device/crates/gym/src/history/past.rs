use device_kit::day::{EpochMillis, LocalDay};
use device_kit::errors::DayError;
use device_kit::zone::Zone;
use product_gym::body::BodyWeight;
use product_gym::ids::WorkoutId;
use product_gym::reads::progress::Progress;
use product_gym::time;
use product_gym::workout::{LoggedWorkout, NotedWorkout, Span};

use crate::catalogue::Catalogue;
use crate::history::chart::ChartWindow;
use crate::history::logbook::Logbook;
use crate::history::moments::Moments;
use crate::history::unsent::UnsentWorkouts;

// A workout that is over, on the day it began where the person is.
#[derive(Clone, Debug, PartialEq)]
pub struct PastWorkout {
    noted: NotedWorkout,
    span: Span,
    day: LocalDay,
    is_unsent: bool,
}

impl PastWorkout {
    pub fn noted(&self) -> &NotedWorkout {
        &self.noted
    }

    pub fn id(&self) -> &WorkoutId {
        self.noted.id()
    }

    pub fn span(&self) -> Span {
        self.span
    }

    pub fn day(&self) -> LocalDay {
        self.day
    }

    // Whether something keeps it, or a set of it, from the person's account.
    pub fn is_unsent(&self) -> bool {
        self.is_unsent
    }
}

// What a person weighed on a day. It has a time only where they said it on that day, and not later.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayWeight {
    day: LocalDay,
    weight: BodyWeight,
    time: Option<EpochMillis>,
}

impl DayWeight {
    pub fn day(&self) -> LocalDay {
        self.day
    }

    pub fn weight(&self) -> BodyWeight {
        self.weight
    }

    pub fn time(&self) -> Option<EpochMillis> {
        self.time
    }
}

// A logbook by the calendar of the place a person is in: what is over by now, dated by their days, and what stands out in it. One that is dated ahead waits until its time has come.
#[derive(Debug)]
pub struct History {
    // Newest first.
    workouts: Vec<PastWorkout>,
    // Oldest first.
    weights: Vec<DayWeight>,
    progress: Progress,
    moments: Moments,
    catalogue: Catalogue,
    zone: Zone,
    now: EpochMillis,
    today: LocalDay,
    // The first days of the two charts' recent windows.
    trained_since: LocalDay,
    weighed_since: LocalDay,
    is_whole: bool,
}

impl History {
    // Twelve weeks back from today, and ninety days with today the last of them.
    const TRAINED_DAYS: i64 = 84;
    const WEIGHED_DAYS: i64 = 89;

    pub fn new(logbook: &Logbook, catalogue: &Catalogue, zone: Zone) -> Result<History, DayError> {
        let now = History::instant(logbook.now());
        let today = zone.day(now)?;

        let mut workouts = Vec::new();
        for noted in logbook.workouts() {
            let began_by_now = noted.workout().started_at() <= logbook.now();
            let Some(span) = noted.workout().span().filter(|_| began_by_now) else {
                continue;
            };
            workouts.push(PastWorkout {
                noted: noted.clone(),
                span,
                day: zone.day(History::instant(span.started_at()))?,
                is_unsent: false,
            });
        }
        order::sort_by(&mut workouts, |left, right| {
            right.noted.workout().compare_start(left.noted.workout())
        });

        let mut weights = Vec::new();
        for weigh_in in logbook.weigh_ins() {
            let day = LocalDay::new(&weigh_in.day().text());
            let Some(day) = day.ok().filter(|day| *day <= today) else {
                continue;
            };
            let recorded_at = History::instant(weigh_in.recorded_at());
            weights.push(DayWeight {
                day,
                weight: weigh_in.weight(),
                time: (zone.day(recorded_at)? == day).then_some(recorded_at),
            });
        }
        order::sort_by_key(&mut weights, DayWeight::day);

        let logged: Vec<LoggedWorkout> = workouts.iter().map(|past| past.noted.logged()).collect();
        let progress = Progress::new(&logged.iter().collect::<Vec<_>>());
        let moments = Moments::new(&progress, &zone, today)?;

        Ok(History {
            workouts,
            weights,
            progress,
            moments,
            catalogue: catalogue.clone(),
            trained_since: today.plus_days(-History::TRAINED_DAYS)?,
            weighed_since: today.plus_days(-History::WEIGHED_DAYS)?,
            zone,
            now,
            today,
            is_whole: logbook.is_whole(),
        })
    }

    // With those told that this phone alone holds.
    pub fn with_unsent(self, unsent: &UnsentWorkouts) -> History {
        let workouts = self.workouts.into_iter().map(|past| PastWorkout {
            is_unsent: unsent.holds(past.id()),
            ..past
        });

        History {
            workouts: workouts.collect(),
            ..self
        }
    }

    // An instant of a workout, as the phone's calendar takes it.
    pub fn instant(at: time::EpochMillis) -> EpochMillis {
        EpochMillis::new(i64::try_from(at.millis()).unwrap_or(i64::MAX))
    }

    // The day of an instant that this history was made of, each of which was dated as it was made.
    pub fn day(&self, at: time::EpochMillis) -> LocalDay {
        self.zone.day(History::instant(at)).unwrap_or(self.today)
    }

    // Whether the phone holds all that was ever logged. Until it does, a count or a best may be missing some.
    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    // Newest first.
    pub fn workouts(&self) -> &[PastWorkout] {
        &self.workouts
    }

    // None where it is open yet, or no longer there.
    pub fn workout(&self, id: &WorkoutId) -> Option<&PastWorkout> {
        self.workouts.iter().find(|past| past.id() == id)
    }

    // Oldest first.
    pub fn weights(&self) -> &[DayWeight] {
        &self.weights
    }

    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    pub fn moments(&self) -> &Moments {
        &self.moments
    }

    pub fn catalogue(&self) -> &Catalogue {
        &self.catalogue
    }

    pub fn zone(&self) -> &Zone {
        &self.zone
    }

    pub fn now(&self) -> EpochMillis {
        self.now
    }

    pub fn today(&self) -> LocalDay {
        self.today
    }

    // The first day a movement's chart shows, none for all of them.
    pub fn trained_since(&self, window: ChartWindow) -> Option<LocalDay> {
        match window {
            ChartWindow::Recent => Some(self.trained_since),
            ChartWindow::All => None,
        }
    }

    // The first day the chart of the weigh-ins shows, none for all of them.
    pub fn weighed_since(&self, window: ChartWindow) -> Option<LocalDay> {
        match window {
            ChartWindow::Recent => Some(self.weighed_since),
            ChartWindow::All => None,
        }
    }
}
