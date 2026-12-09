use crate::database::Holding;
use crate::telemetry::{self, Failure};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

// Every loop the cycle answers for, with the last time it made progress and the bound it must make progress within.
#[derive(Default)]
pub struct Liveness {
    loops: Mutex<Vec<Watched>>,
}

struct Watched {
    name: &'static str,
    bound: Duration,
    last: Instant,
}

pub struct Progress {
    liveness: Arc<Liveness>,
    index: usize,
}

impl Liveness {
    pub fn register(self: &Arc<Self>, name: &'static str, bound: Duration) -> Progress {
        let mut loops = self.loops.lock().unwrap_or_else(PoisonError::into_inner);
        loops.push(Watched {
            name,
            bound,
            last: Instant::now(),
        });
        Progress {
            liveness: self.clone(),
            index: loops.len() - 1,
        }
    }

    pub fn stalled(&self, now: Instant) -> Option<&'static str> {
        let loops = self.loops.lock().unwrap_or_else(PoisonError::into_inner);
        loops
            .iter()
            .find(|watched| now.saturating_duration_since(watched.last) > watched.bound)
            .map(|watched| watched.name)
    }
}

impl Progress {
    pub fn made(&self) {
        let mut loops = self
            .liveness
            .loops
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loops[self.index].last = Instant::now();
    }
}

// The cycle loop's progress for `analytics health`: the instant, in Unix milliseconds, after which it is stale.
pub struct Health {
    path: PathBuf,
}

impl Health {
    pub fn in_temp_dir() -> Self {
        Self::at(std::env::temp_dir().join("analytics-health"))
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn beat(&self, until: SystemTime) -> io::Result<()> {
        let next = self.path.with_extension("next");
        std::fs::write(&next, unix_millis(until).to_string())?;
        std::fs::rename(&next, &self.path)
    }

    pub fn fresh(&self, now: SystemTime) -> bool {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|until| until.parse::<u128>().ok())
            .is_some_and(|until| unix_millis(now) <= until)
    }
}

fn unix_millis(at: SystemTime) -> u128 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis())
}

// Once each `every`: records progress for the health check, and checks in while the lock is held and no loop stalled.
pub async fn run(
    every: Duration,
    liveness: Arc<Liveness>,
    holding: Holding,
    health: Health,
    stop: CancellationToken,
) {
    let mut tick = tokio::time::interval(every);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tick.tick() => {}
        }
        if health.beat(SystemTime::now() + every * 2).is_err() {
            telemetry::report_failure(Failure::HealthWrite, "io");
        }
        if holding.term().is_none() {
            continue;
        }
        match liveness.stalled(Instant::now()) {
            Some(stalled) => tracing::warn!(
                operation = "cycle.stalled",
                product = "analytics",
                stalled,
                "a loop made no progress within its bound, so the cycle does not check in"
            ),
            None => telemetry::check_in(),
        }
    }
}
