pub mod cycle;
pub mod database;
pub mod poll;
pub mod rules_file;
pub mod telemetry;

use analytics_domain::BACKEND_READ_EVERY;
use analytics_sources::{AiSource, BackendSource, ReaderSecret, SetupFailure, TimeZone};
use analytics_storage::Store;
use cycle::{Health, Liveness};
use database::Lease;
use poll::Reader;
use sentry::types::Dsn;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

// How long the service has to end once stopped; Docker kills 10 s after SIGTERM.
pub const SHUTDOWN: Duration = Duration::from_secs(5);

pub struct Config {
    pub database_url: String,
    pub sentry: Option<SentryConfig>,
    pub release: Option<String>,
    // The AI source, read while both its address and its reader secret are set; neither leaves it unread (§10.2).
    pub ai: Option<AiSource>,
    // The backend source, read while both the reader's address and the owner's time zone are set: the deploy leaves the
    // address empty while the reader's password is unset, and the zone `malformed` when it is not one it accepts. Either
    // unset leaves it unread.
    pub backend: Option<BackendSource>,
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
        let ai = match (optional("AI_INTERNAL_URL"), optional("AI_READER_SECRET")) {
            (None, None) => None,
            (Some(_), None) => return Err("AI_READER_SECRET"),
            (None, Some(_)) => return Err("AI_INTERNAL_URL"),
            (Some(url), Some(secret)) => {
                Some(AiSource::new(&url, ReaderSecret::new(secret)).map_err(
                    |failure| match failure {
                        SetupFailure::Url => "AI_INTERNAL_URL",
                        SetupFailure::Secret => "AI_READER_SECRET",
                        SetupFailure::Tls => "tls",
                    },
                )?)
            }
        };
        let zone = optional("ANALYTICS_TIME_ZONE").filter(|zone| zone != "malformed");
        let backend = match (optional("ANALYTICS_READER_DATABASE_URL"), zone) {
            (Some(url), Some(zone)) => Some(
                BackendSource::new(&url, TimeZone::new(zone))
                    .map_err(|_| "ANALYTICS_READER_DATABASE_URL")?,
            ),
            _ => None,
        };
        Ok(Self {
            database_url: optional("ANALYTICS_DATABASE_URL").ok_or("ANALYTICS_DATABASE_URL")?,
            sentry,
            release: optional("SENTRY_RELEASE"),
            ai,
            backend,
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
    // AI_READ_EVERY (spec §13).
    pub read_ai: Duration,
    // BACKEND_READ_EVERY (spec §13).
    pub read_backend: Duration,
}

impl Pace {
    pub const PRODUCTION: Self = Self {
        cycle: Duration::from_secs(60),
        probe: Duration::from_secs(5),
        retry: Duration::from_secs(5),
        statement: Duration::from_secs(2),
        migration: Duration::from_secs(30),
        read_ai: Duration::from_secs(60),
        read_backend: BACKEND_READ_EVERY,
    };
}

// Migrates its database, then holds the lock and runs the cycle loop, and a loop for each source that is set, until
// `stop`; a loop that ends first ends it.
pub async fn run(
    store: Store,
    ai: Option<AiSource>,
    backend: Option<BackendSource>,
    pace: Pace,
    health: Health,
    stop: CancellationToken,
) -> Result<(), &'static str> {
    if !database::migrate(&store, pace, &stop).await {
        return Ok(());
    }
    let liveness = Arc::new(Liveness::default());
    let lease = Lease::default();
    let holding = lease.holding();
    let mut loops = JoinSet::new();
    for reader in [
        ai.map(Reader::Ai),
        backend.map(|backend| Reader::Backend(Box::new(backend))),
    ]
    .into_iter()
    .flatten()
    {
        // A reading's reads and writes each end within their deadlines, well inside the next tick.
        let progress = liveness.register(reader.source().as_str(), reader.every(pace) * 2);
        loops.spawn(poll::read(
            reader,
            store.clone(),
            pace,
            holding.clone(),
            progress,
            stop.clone(),
        ));
    }
    loops.spawn(database::hold_lock(
        store,
        pace,
        lease,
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
