pub mod acknowledge;
pub mod cycle;
pub mod database;
pub mod poll;
pub mod retention;
pub mod rules_file;
pub mod send;
pub mod telemetry;

use analytics_domain::{BACKEND_READ_EVERY, Backoff, Rules, UNSENT_AFTER, UnixMillis};
use analytics_sources::{AiSource, BackendSource, ReaderSecret, SetupFailure, TimeZone};
use analytics_storage::Store;
use analytics_telegram::{BotToken, ChatId, Telegram, UserId};
use cycle::{Health, Liveness};
use database::Lease;
use poll::Reader;
use send::{Sender, Wake};
use sentry::types::Dsn;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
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
    // Telegram, written to while its token, chat and owner are all set; with none set, nothing is sent (§10.2).
    pub sink: Option<Telegram>,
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
        let telegram = [
            "ANALYTICS_TELEGRAM_TOKEN",
            "ANALYTICS_TELEGRAM_CHAT_ID",
            "ANALYTICS_TELEGRAM_OWNER_ID",
        ];
        let sink = match telegram.map(optional) {
            [None, None, None] => None,
            [Some(token), Some(chat), Some(owner)] => {
                let chat = chat.parse().map_err(|_| "ANALYTICS_TELEGRAM_CHAT_ID")?;
                let owner = owner.parse().map_err(|_| "ANALYTICS_TELEGRAM_OWNER_ID")?;
                // Only tests point the sink elsewhere, and in the clear only to this machine or a private network.
                let api = optional("ANALYTICS_TELEGRAM_API_URL")
                    .unwrap_or_else(|| Telegram::API.to_owned());
                let url = reqwest::Url::parse(&api).map_err(|_| "ANALYTICS_TELEGRAM_API_URL")?;
                let host = url.host_str().unwrap_or_default();
                let private = match host.trim_matches(['[', ']']).parse::<IpAddr>() {
                    Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private(),
                    Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
                    Err(_) => host == "localhost",
                };
                if !(url.scheme() == "https" || url.scheme() == "http" && private) {
                    return Err("ANALYTICS_TELEGRAM_API_URL");
                }
                let sink = Telegram::new(&api, BotToken::new(token), ChatId(chat), UserId(owner));
                Some(sink.map_err(|failure| match failure {
                    analytics_telegram::SetupFailure::ApiUrl => "ANALYTICS_TELEGRAM_API_URL",
                    analytics_telegram::SetupFailure::Token => "ANALYTICS_TELEGRAM_TOKEN",
                    analytics_telegram::SetupFailure::Tls => "tls",
                })?)
            }
            partial => {
                let unset = telegram
                    .iter()
                    .zip(&partial)
                    .find(|(_, value)| value.is_none());
                return Err(unset.map_or("ANALYTICS_TELEGRAM_TOKEN", |(name, _)| *name));
            }
        };
        Ok(Self {
            database_url: optional("ANALYTICS_DATABASE_URL").ok_or("ANALYTICS_DATABASE_URL")?,
            sentry,
            release: optional("SENTRY_RELEASE"),
            ai,
            backend,
            sink,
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
    // RETAIN_EVERY (spec §13): how often samples are rolled into daily rows and the oldest past SAMPLE_RETENTION
    // deleted (spec §4); then how long one such pass may take.
    pub retain_every: Duration,
    pub retain_within: Duration,
    // How the sender backs off after refused sends, and how long a change may wait unsent before it says so (spec §6.2).
    pub backoff: Backoff,
    pub unsent_after: Duration,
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
        retain_every: Duration::from_secs(60 * 60),
        retain_within: Duration::from_secs(30),
        backoff: Backoff::DELIVERY,
        unsent_after: UNSENT_AFTER,
    };
}

// The instant now, as the store and the domain count it.
pub fn unix_now() -> UnixMillis {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    UnixMillis(i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

// Everything the service runs with: its database, the sources that are set, the rules file's rules, the sink when it is
// set, its pace, and where it tells the health check it is alive.
pub struct Service {
    pub store: Store,
    pub ai: Option<AiSource>,
    pub backend: Option<BackendSource>,
    pub rules: Rules,
    pub sink: Option<Telegram>,
    pub pace: Pace,
    pub health: Health,
}

impl Service {
    // Migrates its database, then holds the lock and runs the cycle loop, the sender, the retention loop, a loop for each
    // source that is set, and the poller while the sink is set, until `stop`; a loop that ends first ends it.
    pub async fn run(self, stop: CancellationToken) -> Result<(), &'static str> {
        let Self {
            store,
            ai,
            backend,
            rules,
            sink,
            pace,
            health,
        } = self;
        if !database::migrate(&store, pace, &stop).await {
            return Ok(());
        }
        let rules = Arc::new(rules);
        let sink = sink.map(Arc::new);
        let liveness = Arc::new(Liveness::default());
        let lease = Lease::default();
        let holding = lease.holding();
        let (wake, wakes) = Wake::channel();
        let mut loops = JoinSet::new();
        for reader in [
            ai.map(Reader::Ai),
            backend.map(|backend| Reader::Backend(Box::new(backend))),
        ]
        .into_iter()
        .flatten()
        {
            let progress = liveness.register(reader.source().as_str(), reader.bound(pace));
            loops.spawn(poll::read(
                reader,
                poll::Judge {
                    rules: rules.clone(),
                    wake: wake.clone(),
                },
                store.clone(),
                pace,
                holding.clone(),
                progress,
                stop.clone(),
            ));
        }
        if let Some(telegram) = &sink {
            loops.spawn(acknowledge::poll(
                telegram.clone(),
                store.clone(),
                pace,
                holding.clone(),
                wake.clone(),
                liveness.register("telegram", acknowledge::bound(pace)),
                stop.clone(),
            ));
        }
        loops.spawn(
            Sender {
                sink,
                rules,
                store: store.clone(),
                pace,
                holding: holding.clone(),
            }
            .run(
                wakes,
                liveness.register("sender", Sender::bound(pace)),
                stop.clone(),
            ),
        );
        loops.spawn(retention::run(
            store.clone(),
            pace,
            holding.clone(),
            liveness.register("retention", retention::bound(pace)),
            stop.clone(),
        ));
        loops.spawn(database::hold_lock(
            store,
            pace,
            lease,
            // A holder's session is proven at least this often, so past it the lock may be another's (INV-8): a beat waits
            // for the one fenced write ahead of it, then runs its own statement.
            liveness.register("lock", pace.probe + pace.statement * 2),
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
}
