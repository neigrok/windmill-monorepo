pub mod acknowledge;
pub mod cycle;
pub mod database;
pub mod poll;
pub mod report;
pub mod retention;
pub mod rules_file;
pub mod send;
pub mod telemetry;

use analytics_domain::{
    BACKEND_READ_EVERY, Backoff, Rules, Source, TimeZone, UNSENT_AFTER, UnixMillis,
};
use analytics_sources::{AiSource, BackendSource, ReaderSecret, SetupFailure};
use analytics_storage::Store;
use analytics_telegram::{BotToken, ChatId, SetupFailure as TelegramSetup, Telegram, UserId};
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
    // The owner's time zone, set and not `malformed`, which the daily report's clock keeps (spec §7); unset, no report is
    // made.
    pub report: Option<TimeZone>,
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
        let report = optional("ANALYTICS_TIME_ZONE")
            .filter(|zone| zone != "malformed")
            .map(TimeZone::new);
        let backend = match (optional("ANALYTICS_READER_DATABASE_URL"), &report) {
            (Some(url), Some(zone)) => Some(
                BackendSource::new(&url, zone.clone())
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
                // A chat's id is never 0, and a user's is positive.
                let chat = chat.parse::<i64>().ok().filter(|chat| *chat != 0);
                let owner = owner.parse::<i64>().ok().filter(|owner| *owner > 0);
                // Only tests point the sink elsewhere, and in the clear only to this machine or a private network.
                let api = optional("ANALYTICS_TELEGRAM_API_URL")
                    .unwrap_or_else(|| Telegram::API.to_owned());
                let allowed = reqwest::Url::parse(&api).is_ok_and(|url| {
                    let host = url.host_str().unwrap_or_default();
                    let private = match host.trim_matches(['[', ']']).parse::<IpAddr>() {
                        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private(),
                        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
                        Err(_) => host == "localhost",
                    };
                    url.scheme() == "https" || url.scheme() == "http" && private
                });
                let built = Telegram::new(
                    &api,
                    BotToken::new(token),
                    ChatId(chat.unwrap_or_default()),
                    UserId(owner.unwrap_or_default()),
                );
                // Refused in the order the values are listed: the token, the chat, the owner, then the API's address.
                match (built, chat, owner) {
                    (Err(TelegramSetup::Token), _, _) => return Err("ANALYTICS_TELEGRAM_TOKEN"),
                    (_, None, _) => return Err("ANALYTICS_TELEGRAM_CHAT_ID"),
                    (_, _, None) => return Err("ANALYTICS_TELEGRAM_OWNER_ID"),
                    (Err(TelegramSetup::ApiUrl), _, _) => return Err("ANALYTICS_TELEGRAM_API_URL"),
                    (Err(TelegramSetup::Tls), _, _) => return Err("tls"),
                    (Ok(_), _, _) if !allowed => return Err("ANALYTICS_TELEGRAM_API_URL"),
                    (Ok(sink), Some(_), Some(_)) => Some(sink),
                }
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
            report,
        })
    }
}

#[derive(Clone, Copy)]
pub struct Pace {
    pub cycle: Duration,
    pub probe: Duration,
    pub retry: Duration,
    // How long a statement may take: on the lock's session, a proof of it or an attempt to take the lock; on a session
    // of a loop's own, a load or a reading's keep. Fenced work as a whole is bounded by it too.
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
    // How the sender backs off after refused sends and records that did not land, and the report's clock after makes
    // that failed; then how long a change may wait unsent before it says so (spec §6.2).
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
// set, the owner's time zone while the daily report is on, its pace, and where it tells the health check it is alive.
pub struct Service {
    pub store: Store,
    pub ai: Option<AiSource>,
    pub backend: Option<BackendSource>,
    pub rules: Rules,
    pub sink: Option<Telegram>,
    pub report: Option<TimeZone>,
    pub pace: Pace,
    pub health: Health,
}

impl Service {
    // Migrates its database, then holds the lock and runs the cycle loop, the sender, the retention loop, a loop for each
    // source that is set, the poller while the sink is set and the daily report's clock while it is on, until `stop`; a
    // loop that ends first ends it.
    pub async fn run(self, stop: CancellationToken) -> Result<(), &'static str> {
        let Self {
            store,
            ai,
            backend,
            rules,
            sink,
            report,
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
        let configured: Vec<Source> = [
            ai.as_ref().map(|_| Source::Ai),
            backend.as_ref().map(|_| Source::Backend),
        ]
        .into_iter()
        .flatten()
        .collect();
        let readers: Vec<Reader> = [
            ai.map(Reader::Ai),
            backend.map(|backend| Reader::Backend(Box::new(backend))),
        ]
        .into_iter()
        .flatten()
        .collect();
        // Each reader's evaluation, the poller, the report's clock and the sender fence their writes, one at a time each.
        let fencing =
            readers.len() as u32 + u32::from(sink.is_some()) + u32::from(report.is_some()) + 1;
        let fenced = database::fenced_within(pace, fencing);
        let mut loops = JoinSet::new();
        for reader in readers {
            let progress = liveness.register(reader.source().as_str(), reader.bound(pace, fenced));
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
                liveness.register("telegram", acknowledge::bound(pace, fenced)),
                stop.clone(),
            ));
        }
        if let Some(zone) = report {
            loops.spawn(
                report::Clock {
                    zone,
                    configured,
                    store: store.clone(),
                    pace,
                    holding: holding.clone(),
                    wake: wake.clone(),
                }
                .run(
                    liveness.register("report", report::Clock::bound(pace, fenced)),
                    stop.clone(),
                ),
            );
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
                liveness.register("sender", Sender::bound(pace, fenced)),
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
            // A holder's session is proven at least this often: a probe's rest, then a beat behind the fenced work of every
            // loop that fences. Past it the lock may be another's; INV-8 does not rest on it, since a write commits only on
            // the lock's own session.
            liveness.register("lock", pace.probe + fenced),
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
