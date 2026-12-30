use crate::SetupFailure;
use analytics_domain::{
    Answer, CURSOR_LAG, Cause, ClosedDay, Counted, CountedDay, CursorMove, DAYS_BACK, Day, Event,
    EventId, EventStep, Metric, Product, Sample, Sqlstate, TimeZone, UnixMillis,
};
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, Connection, PgConnection};
use std::collections::HashMap;
use std::str::FromStr;
use std::time::Duration;

// The backend's database as `windmill_analytics_reader`, which may call the count functions in the schema
// `analytics_reader` and nothing else (spec §3.2). Each reading holds one session of the reader's two, from its start to
// its end.
pub struct BackendSource {
    options: PgConnectOptions,
    zone: TimeZone,
}

impl BackendSource {
    // A whole reading, its session and every call it makes, ends within this; the reader's own statement_timeout ends
    // each call at 5 s. Counting the DAYS_BACK days after a long outage takes seven calls a day.
    pub const READ_DEADLINE: Duration = Duration::from_secs(60);

    // `url` names the reader's role, its password and the database `windmill`; it is never printed.
    pub fn new(url: &str, zone: TimeZone) -> Result<Self, SetupFailure> {
        let options = PgConnectOptions::from_str(url)
            .map_err(|_| SetupFailure::Url)?
            .application_name("analytics")
            .disable_statement_logging();
        Ok(Self { options, zone })
    }

    // One reading at `at`, from what the service holds of the backend's counts: accounts paying now; the move of the
    // service's cursor over events towards where the backend's stands, CURSOR_LAG before `at`; and each of the DAYS_BACK
    // days before the owner's today at `at` that has settled and the service has not counted, with the instant it closed,
    // both as Postgres decides them in the owner's zone. Any call that fails fails the reading with one cause.
    pub async fn read(&self, at: UnixMillis, counted: &Counted) -> Result<Answer, Cause> {
        let reading = async {
            let mut session = PgConnection::connect_with(&self.options).await?;
            let closed: Vec<(i32, i64)> = sqlx::query_as(
                "SELECT day - date '1970-01-01', \
                 (extract(epoch FROM (day + 1)::timestamp AT TIME ZONE $2) * 1000)::bigint \
                 FROM generate_series(1, $3) AS back, \
                 LATERAL (SELECT (to_timestamp($1 / 1000.0) AT TIME ZONE $2)::date - back AS day) AS closed \
                 ORDER BY day",
            )
            .bind(at.0)
            .bind(self.zone.name())
            .bind(DAYS_BACK)
            .fetch_all(&mut session)
            .await?;
            let paying: i64 = sqlx::query_scalar("SELECT analytics_reader.one_paying()")
                .fetch_one(&mut session)
                .await?;
            let (to, last): (i64, i64) = sqlx::query_as(
                "SELECT analytics_reader.events_cursor(to_timestamp($1 / 1000.0)), \
                 analytics_reader.events_cursor('infinity')",
            )
            .bind(at.0 - CURSOR_LAG.as_millis() as i64)
            .fetch_one(&mut session)
            .await?;
            let cursor = CursorMove::new(counted.cursor, EventId(to), EventId(last));
            let events: HashMap<String, i64> = match cursor.span() {
                Some((from, through)) => sqlx::query_as(
                    "SELECT name, counted FROM analytics_reader.events_counted($1, $2, $3)",
                )
                .bind(from.0)
                .bind(through.0)
                .bind(Event::ALL.map(Event::as_str).to_vec())
                .fetch_all(&mut session)
                .await?
                .into_iter()
                .collect(),
                None => HashMap::new(),
            };
            let names = Product::ALL.map(|product| {
                let names: Vec<&str> = Event::ALL
                    .iter()
                    .filter(|event| event.product() == product)
                    .map(|event| event.as_str())
                    .collect();
                (product, names)
            });
            let mut days = Vec::new();
            let closed = closed.into_iter().map(|(day, closes_at)| ClosedDay {
                day: Day(day),
                closes_at: UnixMillis(closes_at),
            });
            for closed in counted.days_to_count(closed, at) {
                let created: i64 = sqlx::query_scalar(
                    "SELECT analytics_reader.accounts_created(date '1970-01-01' + $1::int4)",
                )
                .bind(closed.day.0)
                .fetch_one(&mut session)
                .await?;
                let mut active = HashMap::new();
                for (product, names) in &names {
                    let count: i64 = sqlx::query_scalar(
                        "SELECT analytics_reader.accounts_active(date '1970-01-01' + $1::int4, $2)",
                    )
                    .bind(closed.day.0)
                    .bind(names)
                    .fetch_one(&mut session)
                    .await?;
                    active.insert(*product, count);
                }
                let (started, refunded): (i64, i64) = sqlx::query_as(
                    "SELECT analytics_reader.one_periods_started(date '1970-01-01' + $1::int4), \
                     analytics_reader.one_periods_refunded(date '1970-01-01' + $1::int4)",
                )
                .bind(closed.day.0)
                .fetch_one(&mut session)
                .await?;
                let feedback: HashMap<String, i64> = sqlx::query_as(
                    "SELECT label, counted FROM analytics_reader.feedback_kept(date '1970-01-01' + $1::int4)",
                )
                .bind(closed.day.0)
                .fetch_all(&mut session)
                .await?
                .into_iter()
                .collect();
                days.push(CountedDay::new(
                    closed,
                    created,
                    |product| active.get(&product).copied().unwrap_or(0),
                    started,
                    refunded,
                    |kept| feedback.get(kept.as_str()).copied().unwrap_or(0),
                ));
            }
            let _ = session.close().await;
            Ok(Answer {
                samples: vec![Sample::count(Metric::OnePaying, paying)],
                days,
                events: Some(EventStep::new(cursor, |event| {
                    events.get(event.as_str()).copied().unwrap_or(0)
                })),
                ..Answer::default()
            })
        };
        tokio::time::timeout(Self::READ_DEADLINE, reading)
            .await
            .map_err(|_| Cause::Timeout)?
            .map_err(|error: sqlx::Error| match error {
                sqlx::Error::Database(error) if error.code().as_deref() == Some("57014") => {
                    Cause::Timeout
                }
                sqlx::Error::Database(error) => error
                    .code()
                    .and_then(|code| Sqlstate::parse(&code))
                    .map_or(Cause::Decode, Cause::Sqlstate),
                sqlx::Error::RowNotFound
                | sqlx::Error::TypeNotFound { .. }
                | sqlx::Error::ColumnIndexOutOfBounds { .. }
                | sqlx::Error::ColumnNotFound(_)
                | sqlx::Error::ColumnDecode { .. }
                | sqlx::Error::Decode(_) => Cause::Decode,
                _ => Cause::Connect,
            })
    }
}
