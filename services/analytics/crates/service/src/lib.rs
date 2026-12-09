pub mod cycle;
pub mod database;
pub mod telemetry;

use analytics_storage::Store;
use cycle::{Health, Liveness};
use sentry::types::Dsn;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

// How long the service has to end once stopped; Docker kills 10 s after SIGTERM.
pub const SHUTDOWN: Duration = Duration::from_secs(5);

pub struct Config {
    pub database_url: String,
    pub sentry: Option<SentryConfig>,
    pub release: Option<String>,
}

// A DSN always comes with the environment its check-ins and Issues belong to.
pub struct SentryConfig {
    pub dsn: Dsn,
    pub environment: String,
}

impl Config {
    pub fn from_environment(read: impl Fn(&str) -> Option<String>) -> Result<Self, &'static str> {
        let optional = |key| read(key).filter(|value| !value.is_empty());
        let sentry = match optional("SENTRY_DSN") {
            None => None,
            Some(dsn) => Some(SentryConfig {
                dsn: dsn.parse().map_err(|_| "SENTRY_DSN")?,
                environment: optional("SENTRY_ENVIRONMENT").ok_or("SENTRY_ENVIRONMENT")?,
            }),
        };
        Ok(Self {
            database_url: optional("ANALYTICS_DATABASE_URL").ok_or("ANALYTICS_DATABASE_URL")?,
            sentry,
            release: optional("SENTRY_RELEASE"),
        })
    }
}

#[derive(Clone, Copy)]
pub struct Pace {
    pub cycle: Duration,
    pub probe: Duration,
    pub retry: Duration,
    // How long a statement on the lock's session may take: a proof of the session, or an attempt to take the lock.
    pub statement: Duration,
    pub migration: Duration,
}

impl Pace {
    pub const PRODUCTION: Self = Self {
        cycle: Duration::from_secs(60),
        probe: Duration::from_secs(5),
        retry: Duration::from_secs(5),
        statement: Duration::from_secs(2),
        migration: Duration::from_secs(30),
    };
}

// Migrates its database, then holds the lock and runs the cycle loop until `stop`; a loop that ends first ends it.
pub async fn run(
    store: Store,
    pace: Pace,
    health: Health,
    stop: CancellationToken,
) -> Result<(), &'static str> {
    if !database::migrate(&store, pace, &stop).await {
        return Ok(());
    }
    let liveness = Arc::new(Liveness::default());
    let (held, holding) = watch::channel(false);
    let mut loops = JoinSet::new();
    loops.spawn(database::hold_lock(
        store,
        pace,
        held,
        // A holder's session is proven at least this often, so past it the lock may be another's (INV-8).
        liveness.register("lock", pace.probe + pace.statement),
        stop.clone(),
    ));
    loops.spawn(cycle::run(
        pace.cycle,
        liveness,
        holding,
        health,
        stop.clone(),
    ));
    tokio::select! {
        _ = stop.cancelled() => {}
        _ = loops.join_next() => {}
    }
    // Once stopped, the loops end as the stop wakes this, so which branch ran says nothing; the stop does.
    let ended_first = !stop.is_cancelled();
    stop.cancel();
    let _ = tokio::time::timeout(SHUTDOWN, async {
        while loops.join_next().await.is_some() {}
    })
    .await;
    if ended_first {
        return Err("loop_ended");
    }
    Ok(())
}
