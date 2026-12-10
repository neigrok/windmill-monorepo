use crate::StoreError;
use crate::alerts::Alerts;
use crate::store::{Lock, Session, bounded};
use analytics_domain::{
    Accounts, AiMoney, AlertLine, Alerting, Count, DailyReport, Day, Metric, Observed, Pool,
    PoolUse, Product, Provider, REPORT_AT, Read, ReportClock, ReportDay, ReportKind, ReportReads,
    RuleId, Sample, Severity, Source, Stretch, TimeZone, UnixMillis, Week, WindmillOne,
};
use serde::{Deserialize, Serialize};
use sqlx::Connection;
use std::time::Duration;

// A report's id in the service's own database, which the sender's lines and backoffs name it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReportId(pub u64);

// A report the sink is still owed something for, and how many of its parts the sink took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredReport {
    pub id: ReportId,
    pub report: DailyReport,
    pub parts_sent: usize,
}

// The reports a load read, the earliest period first, and those whose numbers this build cannot read, by id and period:
// they are never sent, only marked finished.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reports {
    pub stored: Vec<StoredReport>,
    pub undecodable: Vec<(ReportId, Day)>,
}

// What the sink was given for a report: its parts through `sent`, the last of them when `whole`; nothing, spared while
// the sink was not configured; or nothing ever, its numbers being undecodable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportDelivery {
    Part { sent: usize, whole: bool },
    Spared,
    Undecodable,
}

impl Session {
    // The daily report's clock at `at` in `zone` (spec §7), as Postgres decides it, the zone a bound parameter alone: the
    // owner's REPORT_AT today once it has passed and yesterday's until then, the date before it and that date's
    // midnights, and the next REPORT_AT. None for a zone the service does not take: one Postgres does not name in
    // `pg_timezone_names`, or one it also reads as an abbreviation of a fixed offset, UTC and GMT aside, which mean the same
    // either way. The deploy's analytics-db step (backend/deploy/subscriptions-db/provision.sh) asks the same.
    pub async fn report_clock(
        &mut self,
        zone: &TimeZone,
        at: UnixMillis,
    ) -> Result<Option<ReportClock>, StoreError> {
        let known = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT FROM pg_timezone_names WHERE name = $1) \
               AND ($1 IN ('UTC', 'GMT') OR NOT EXISTS (SELECT FROM pg_timezone_abbrevs WHERE abbrev = $1))",
        )
        .bind(zone.name())
        .fetch_one(&mut self.connection);
        if !bounded(self.deadline, known).await? {
            return Ok(None);
        }
        let load = sqlx::query_as::<_, (i32, i64, i64, i64, i64)>(
            "WITH local AS (SELECT (to_timestamp($1 / 1000.0) AT TIME ZONE $2)::date AS today), \
             due AS (SELECT CASE \
               WHEN ((today + make_interval(secs => $3)) AT TIME ZONE $2) <= to_timestamp($1 / 1000.0) THEN today \
               ELSE today - 1 END AS day FROM local) \
             SELECT day - 1 - date '1970-01-01', \
               (extract(epoch FROM ((day + make_interval(secs => $3)) AT TIME ZONE $2)) * 1000)::bigint, \
               (extract(epoch FROM ((day - 1)::timestamp AT TIME ZONE $2)) * 1000)::bigint, \
               (extract(epoch FROM (day::timestamp AT TIME ZONE $2)) * 1000)::bigint, \
               (extract(epoch FROM ((day + 1 + make_interval(secs => $3)) AT TIME ZONE $2)) * 1000)::bigint \
             FROM due",
        )
        .bind(at.0)
        .bind(zone.name())
        .bind(REPORT_AT.as_secs_f64())
        .fetch_one(&mut self.connection);
        let (day, due, start, end, next) = bounded(self.deadline, load).await?;
        Ok(Some(ReportClock {
            due: UnixMillis(due),
            covers: ReportDay {
                day: Day(day),
                start: UnixMillis(start),
                end: UnixMillis(end),
            },
            next: UnixMillis(next),
        }))
    }

    // Whether a report of `kind` for `period`, or for a later date, is kept: once one is, an earlier date is never
    // reported, though a wall clock stepped back or a zone moved west owes it again.
    pub async fn reported(&mut self, kind: ReportKind, period: Day) -> Result<bool, StoreError> {
        let load = sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM reports WHERE kind = $1 AND period >= date '1970-01-01' + $2::int4)",
        )
        .bind(kind.as_str())
        .bind(period.0)
        .fetch_one(&mut self.connection);
        bounded(self.deadline, load).await
    }

    // What a daily report reads (spec §7), in one read-only transaction so every part of it sees the store at one
    // instant; and how many of its alerts this build cannot read, which it leaves out.
    pub async fn observe(&mut self, reads: &ReportReads) -> Result<(Observed, usize), StoreError> {
        let connection = &mut self.connection;
        let load = async {
            let mut transaction = connection.begin().await?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
                .execute(&mut *transaction)
                .await?;
            let keys: Vec<&str> = reads.day.iter().map(|metric| metric.key()).collect();
            let rows = sqlx::query_as::<_, (i64, String, Option<String>, i64)>(
                "SELECT read_at_ms, metric, subject, value FROM samples \
                 WHERE metric = ANY($1) AND read_at_ms >= $2 AND read_at_ms <= $3 ORDER BY read_at_ms, metric, subject",
            )
            .bind(keys)
            .bind(reads.day_since.0)
            .bind(reads.day_until.0)
            .fetch_all(&mut *transaction)
            .await?;
            let day = rows
                .into_iter()
                .filter_map(|(read_at, key, subject, value)| {
                    let metric = Metric::parse(&key, subject.as_deref())?;
                    reads
                        .day
                        .contains(&metric)
                        .then_some((UnixMillis(read_at), Sample { metric, value }))
                })
                .collect();
            let mut latest = Vec::new();
            for &metric in &reads.latest {
                let found: Option<(i64, i64)> = match metric.subject() {
                    Some(subject) => sqlx::query_as(
                        "SELECT read_at_ms, value FROM samples WHERE metric = $1 AND subject = $2 \
                         AND read_at_ms <= $3 ORDER BY read_at_ms DESC LIMIT 1",
                    )
                    .bind(metric.key())
                    .bind(subject)
                    .bind(reads.at.0),
                    None => sqlx::query_as(
                        "SELECT read_at_ms, value FROM samples WHERE metric = $1 AND subject IS NULL \
                         AND read_at_ms <= $2 ORDER BY read_at_ms DESC LIMIT 1",
                    )
                    .bind(metric.key())
                    .bind(reads.at.0),
                }
                .fetch_optional(&mut *transaction)
                .await?;
                latest.extend(
                    found.map(|(read_at, value)| (UnixMillis(read_at), Sample { metric, value })),
                );
            }
            let mut readings = Vec::new();
            for source in Source::ALL {
                let mut keys: Vec<&str> = Metric::every()
                    .into_iter()
                    .filter(|metric| metric.source() == Some(source) && !metric.counts_a_day())
                    .map(Metric::key)
                    .collect();
                keys.sort_unstable();
                keys.dedup();
                let instants: Vec<i64> = sqlx::query_scalar(
                    "SELECT DISTINCT read_at_ms FROM samples WHERE metric = ANY($1) AND read_at_ms <= $3 \
                     AND read_at_ms >= coalesce( \
                       (SELECT max(read_at_ms) FROM samples WHERE metric = ANY($1) AND read_at_ms < $2), $2) \
                     ORDER BY 1",
                )
                .bind(keys)
                .bind(reads.readings_since.0)
                .bind(reads.at.0)
                .fetch_all(&mut *transaction)
                .await?;
                readings.extend(instants.into_iter().map(|at| (source, UnixMillis(at))));
            }
            let rows = sqlx::query_as::<_, (i32, String, Option<String>, i64)>(
                "SELECT day - date '1970-01-01', metric, subject, value FROM day_counts \
                 WHERE day BETWEEN date '1970-01-01' + $1::int4 AND date '1970-01-01' + $2::int4 \
                 ORDER BY day, metric, subject",
            )
            .bind(reads.days.0.0)
            .bind(reads.days.1.0)
            .fetch_all(&mut *transaction)
            .await?;
            let counts = rows
                .into_iter()
                .filter_map(|(day, key, subject, value)| {
                    let metric = Metric::parse(&key, subject.as_deref())?;
                    Some((Day(day), Sample { metric, value }))
                })
                .collect();
            let alerts = Alerts::since(&mut transaction, reads.alerts_since).await?;
            transaction.rollback().await?;
            Ok::<_, sqlx::Error>((day, latest, readings, counts, alerts))
        };
        let (day, latest, readings, counts, alerts) = bounded(self.deadline, load).await?;
        let observed = Observed {
            day,
            latest,
            readings,
            counts,
            alerts: alerts
                .stored
                .into_iter()
                .map(|stored| stored.alert)
                .collect(),
        };
        Ok((observed, alerts.undecodable))
    }

    // Every report the sink may still be owed something for, the earliest period first.
    pub async fn unfinished_reports(&mut self) -> Result<Reports, StoreError> {
        let load = sqlx::query_as::<_, (i64, i32, i64, String, i16)>(
            "SELECT id, period - date '1970-01-01', built_at_ms, numbers::text, parts_sent FROM reports \
             WHERE finished IS NULL ORDER BY period, id",
        )
        .fetch_all(&mut self.connection);
        let rows = bounded(self.deadline, load).await?;
        let mut reports = Reports::default();
        for (id, period, built_at, numbers, parts_sent) in rows {
            let id = ReportId(u64::try_from(id).map_err(|_| StoreError::Decode)?);
            let period = Day(period);
            let decoded = serde_json::from_str::<Numbers>(&numbers)
                .ok()
                .and_then(|numbers| numbers.report(period, UnixMillis(built_at)));
            match decoded {
                Some(report) => reports.stored.push(StoredReport {
                    id,
                    report,
                    parts_sent: usize::try_from(parts_sent).unwrap_or(0),
                }),
                None => reports.undecodable.push((id, period)),
            }
        }
        Ok(reports)
    }
}

impl Lock {
    // Keeps a report on the lock's session, so only while the process holds the lock (INV-8), unless one of its kind for
    // its period or a later one is kept already, which stands: its id, or none when one stood.
    pub async fn keep_report(
        &mut self,
        kind: ReportKind,
        report: &DailyReport,
    ) -> Result<Option<ReportId>, StoreError> {
        let numbers =
            serde_json::to_string(&Numbers::of(report)).map_err(|_| StoreError::Decode)?;
        let insert = sqlx::query_scalar::<_, i64>(
            "INSERT INTO reports (kind, period, built_at_ms, numbers) \
             SELECT $1, date '1970-01-01' + $2::int4, $3, $4::jsonb \
             WHERE NOT EXISTS (SELECT FROM reports WHERE kind = $1 AND period >= date '1970-01-01' + $2::int4) \
             ON CONFLICT (kind, period) DO NOTHING RETURNING id",
        )
        .bind(kind.as_str())
        .bind(report.period.0)
        .bind(report.built_at.0)
        .bind(numbers)
        .fetch_optional(&mut self.session.connection);
        let kept = bounded(self.session.deadline, insert).await?;
        kept.map(|id| {
            u64::try_from(id)
                .map(ReportId)
                .map_err(|_| StoreError::Decode)
        })
        .transpose()
    }
}

// What the sink was given for a report, as one statement of a batch's transaction.
pub(crate) async fn deliver(
    connection: &mut sqlx::PgConnection,
    id: ReportId,
    delivery: ReportDelivery,
    at: UnixMillis,
) -> Result<(), sqlx::Error> {
    let id = i64::try_from(id.0).unwrap_or(-1);
    let finished = match delivery {
        ReportDelivery::Part { sent, whole } => {
            sqlx::query_scalar::<_, i64>(
                "UPDATE reports SET parts_sent = GREATEST(parts_sent, $2), sent_at_ms = $3, \
                 finished = CASE WHEN $4 THEN 'sent' ELSE finished END, \
                 finished_at_ms = CASE WHEN $4 THEN $3 ELSE finished_at_ms END WHERE id = $1 RETURNING id",
            )
            .bind(id)
            .bind(i16::try_from(sent).unwrap_or(i16::MAX))
            .bind(at.0)
            .bind(whole)
            .fetch_one(connection)
            .await?;
            return Ok(());
        }
        ReportDelivery::Spared => "spared",
        ReportDelivery::Undecodable => "undecodable",
    };
    sqlx::query_scalar::<_, i64>(
        "UPDATE reports SET finished = $2, finished_at_ms = $3 WHERE id = $1 RETURNING id",
    )
    .bind(id)
    .bind(finished)
    .bind(at.0)
    .fetch_one(connection)
    .await?;
    Ok(())
}

// The numbers a report showed, as `reports.numbers` keeps them. Every value is the domain's: a number, an instant in Unix
// milliseconds, a duration in milliseconds or a label from a closed set; a label this build does not know, or a field it
// does not, makes the row undecodable.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Numbers {
    ai: AiNumbers,
    accounts: AccountNumbers,
    one: OneNumbers,
    alerts: AlertNumbers,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AiNumbers {
    day_ms: i64,
    day_pools: Vec<(String, Figure<PoolNumbers>)>,
    month_pools: Vec<(String, Figure<PoolNumbers>)>,
    fuses: Vec<(String, Figure<u64>)>,
    background_hour: Figure<i64>,
    unread_ms: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PoolNumbers {
    spent: i64,
    limit: Option<i64>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "read", rename_all = "snake_case", deny_unknown_fields)]
enum Figure<T> {
    Current { value: T },
    Stale { value: T, read_at_ms: i64 },
    NotRead,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "count", rename_all = "snake_case", deny_unknown_fields)]
enum DayNumber {
    Counted { value: i64 },
    NotCounted,
    NotRead,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "week", rename_all = "snake_case", deny_unknown_fields)]
enum WeekNumbers {
    Counted { sum: i64, days: u8 },
    NotRead,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountNumbers {
    created: DayNumber,
    week: WeekNumbers,
    active: Vec<(String, DayNumber)>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OneNumbers {
    paying: Figure<i64>,
    started: DayNumber,
    refunded: DayNumber,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AlertNumbers {
    opened: u64,
    resolved: u64,
    open: u64,
    listed: Vec<LineNumbers>,
    unlisted: u64,
    stale: Vec<StretchNumbers>,
    unlisted_stale: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LineNumbers {
    rule: String,
    metric: String,
    subject: Option<String>,
    peak: String,
    opened_at_ms: i64,
    resolved_at_ms: Option<i64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StretchNumbers {
    source: String,
    from_ms: i64,
    until_ms: i64,
}

impl Numbers {
    fn of(report: &DailyReport) -> Self {
        let pools = |pools: &[(Pool, Read<PoolUse>)]| {
            pools
                .iter()
                .map(|(pool, read)| {
                    let read = Figure::of(*read, |used| PoolNumbers {
                        spent: used.spent,
                        limit: used.limit,
                    });
                    (pool.as_str().to_owned(), read)
                })
                .collect()
        };
        let ai = &report.ai;
        let accounts = &report.accounts;
        let alerts = &report.alerts;
        Self {
            ai: AiNumbers {
                day_ms: ai.day.0,
                day_pools: pools(&ai.day_pools),
                month_pools: pools(&ai.month_pools),
                fuses: ai
                    .fuses
                    .iter()
                    .map(|(provider, read)| {
                        let read = Figure::of(*read, |paused| {
                            u64::try_from(paused.as_millis()).unwrap_or(u64::MAX)
                        });
                        (provider.as_str().to_owned(), read)
                    })
                    .collect(),
                background_hour: Figure::of(ai.background_hour, |peak| peak),
                unread_ms: u64::try_from(ai.unread.as_millis()).unwrap_or(u64::MAX),
            },
            accounts: AccountNumbers {
                created: DayNumber::of(accounts.created),
                week: match accounts.week {
                    Week::Counted { sum, days } => WeekNumbers::Counted { sum, days },
                    Week::NotRead => WeekNumbers::NotRead,
                },
                active: accounts
                    .active
                    .iter()
                    .map(|(product, count)| (product.as_str().to_owned(), DayNumber::of(*count)))
                    .collect(),
            },
            one: OneNumbers {
                paying: Figure::of(report.one.paying, |paying| paying),
                started: DayNumber::of(report.one.started),
                refunded: DayNumber::of(report.one.refunded),
            },
            alerts: AlertNumbers {
                opened: alerts.opened,
                resolved: alerts.resolved,
                open: alerts.open,
                listed: alerts
                    .listed
                    .iter()
                    .map(|line| LineNumbers {
                        rule: line.rule.as_str().to_owned(),
                        metric: line.subject.key().to_owned(),
                        subject: line.subject.subject().map(str::to_owned),
                        peak: line.peak.as_str().to_owned(),
                        opened_at_ms: line.opened_at.0,
                        resolved_at_ms: line.resolved_at.map(|at| at.0),
                    })
                    .collect(),
                unlisted: alerts.unlisted,
                stale: alerts
                    .stale
                    .iter()
                    .map(|stretch| StretchNumbers {
                        source: stretch.source.as_str().to_owned(),
                        from_ms: stretch.from.0,
                        until_ms: stretch.until.0,
                    })
                    .collect(),
                unlisted_stale: alerts.unlisted_stale,
            },
        }
    }

    // The report these numbers show, or none when a label or a list is one this build cannot read.
    fn report(self, period: Day, built_at: UnixMillis) -> Option<DailyReport> {
        let Self {
            ai,
            accounts,
            one,
            alerts,
        } = self;
        let pools = |pools: Vec<(String, Figure<PoolNumbers>)>| {
            labelled(pools, Pool::parse, |read| {
                read.read(|used| PoolUse {
                    spent: used.spent,
                    limit: used.limit,
                })
            })
        };
        let listed = alerts
            .listed
            .into_iter()
            .map(|line| {
                Some(AlertLine {
                    rule: RuleId::new(&line.rule)?,
                    subject: Metric::parse(&line.metric, line.subject.as_deref())
                        .unwrap_or(Metric::Unknown),
                    peak: Severity::parse(&line.peak)?,
                    opened_at: UnixMillis(line.opened_at_ms),
                    resolved_at: line.resolved_at_ms.map(UnixMillis),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let stale = alerts
            .stale
            .into_iter()
            .map(|stretch| {
                Some(Stretch {
                    source: Source::parse(&stretch.source)?,
                    from: UnixMillis(stretch.from_ms),
                    until: UnixMillis(stretch.until_ms),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(DailyReport {
            period,
            built_at,
            ai: AiMoney {
                day: UnixMillis(ai.day_ms),
                day_pools: pools(ai.day_pools)?,
                month_pools: pools(ai.month_pools)?,
                fuses: labelled(ai.fuses, Provider::parse, |read| {
                    read.read(Duration::from_millis)
                })?,
                background_hour: ai.background_hour.read(|peak| peak),
                unread: Duration::from_millis(ai.unread_ms),
            },
            accounts: Accounts {
                created: accounts.created.count(),
                week: match accounts.week {
                    WeekNumbers::Counted { sum, days } => Week::Counted { sum, days },
                    WeekNumbers::NotRead => Week::NotRead,
                },
                active: labelled(accounts.active, Product::parse, DayNumber::count)?,
            },
            one: WindmillOne {
                paying: one.paying.read(|paying| paying),
                started: one.started.count(),
                refunded: one.refunded.count(),
            },
            alerts: Alerting {
                opened: alerts.opened,
                resolved: alerts.resolved,
                open: alerts.open,
                listed,
                unlisted: alerts.unlisted,
                stale,
                unlisted_stale: alerts.unlisted_stale,
            },
        })
    }
}

// Exactly `N` entries, each label one `parse` knows.
fn labelled<K, J, V, const N: usize>(
    entries: Vec<(String, J)>,
    parse: impl Fn(&str) -> Option<K>,
    value: impl Fn(J) -> V,
) -> Option<[(K, V); N]> {
    let entries = entries
        .into_iter()
        .map(|(label, entry)| Some((parse(&label)?, value(entry))))
        .collect::<Option<Vec<_>>>()?;
    entries.try_into().ok()
}

impl<T> Figure<T> {
    fn of<U: Copy>(read: Read<U>, value: impl Fn(U) -> T) -> Self {
        match read {
            Read::Current(current) => Self::Current {
                value: value(current),
            },
            Read::Stale {
                value: stale,
                read_at,
            } => Self::Stale {
                value: value(stale),
                read_at_ms: read_at.0,
            },
            Read::NotRead => Self::NotRead,
        }
    }

    fn read<U>(self, value: impl Fn(T) -> U) -> Read<U> {
        match self {
            Self::Current { value: current } => Read::Current(value(current)),
            Self::Stale {
                value: stale,
                read_at_ms,
            } => Read::Stale {
                value: value(stale),
                read_at: UnixMillis(read_at_ms),
            },
            Self::NotRead => Read::NotRead,
        }
    }
}

impl DayNumber {
    fn of(count: Count) -> Self {
        match count {
            Count::Counted(value) => Self::Counted { value },
            Count::NotCounted => Self::NotCounted,
            Count::NotRead => Self::NotRead,
        }
    }

    fn count(self) -> Count {
        match self {
            Self::Counted { value } => Count::Counted(value),
            Self::NotCounted => Count::NotCounted,
            Self::NotRead => Count::NotRead,
        }
    }
}
