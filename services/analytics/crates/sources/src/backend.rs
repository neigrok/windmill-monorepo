use crate::SetupFailure;
use analytics_domain::{
    Answer, CURSOR_LAG, Cause, Counted, CountedDay, Day, Event, EventId, EventStep, Metric,
    Product, Sample, Sqlstate, UnixMillis,
};
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, Connection, PgConnection};
use std::str::FromStr;
use std::time::Duration;

// A whole reading, its session and every call it makes, ends within this; the reader's own statement_timeout ends each
// call at 5 s. Counting the DAYS_BACK days after a long outage takes six calls a day.
const READ_DEADLINE: Duration = Duration::from_secs(60);

// The owner's time zone as Postgres names it, which decides the day a reading closes (spec §7). Neither Debug nor
// Display, so it can never be printed.
pub struct TimeZone(String);

impl TimeZone {
    pub fn new(name: String) -> Self {
        Self(name)
    }
}

// The backend's database as `windmill_analytics_reader`, which may call the count functions in the schema
// `analytics_reader` and nothing else (spec §3.2). Each reading holds one session of the reader's two, from its start to
// its end.
pub struct BackendSource {
    options: PgConnectOptions,
    zone: TimeZone,
}

impl BackendSource {
    // `url` names the reader's role, its password and the database `windmill`; it is never printed.
    pub fn new(url: &str, zone: TimeZone) -> Result<Self, SetupFailure> {
        let options = PgConnectOptions::from_str(url)
            .map_err(|_| SetupFailure::Url)?
            .application_name("analytics")
            .disable_statement_logging();
        Ok(Self { options, zone })
    }

    // One reading at `at`, from what the service holds of the backend's counts: accounts paying now; the step from the
    // service's cursor over events to where the backend's stands, CURSOR_LAG before `at`; and each closed day before the
    // owner's today at `at` that the service has not counted. Any call that fails fails the reading with one cause.
    pub async fn read(&self, at: UnixMillis, counted: &Counted) -> Result<Answer, Cause> {
        let reading = async {
            let mut session = PgConnection::connect_with(&self.options).await?;
            let answer = self.count(&mut session, at, counted).await;
            let _ = session.close().await;
            answer
        };
        tokio::time::timeout(READ_DEADLINE, reading)
            .await
            .map_err(|_| Cause::Timeout)?
            .map_err(|error| match error {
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

    async fn count(
        &self,
        session: &mut PgConnection,
        at: UnixMillis,
        counted: &Counted,
    ) -> Result<Answer, sqlx::Error> {
        let today: i32 = sqlx::query_scalar(
            "SELECT (to_timestamp($1 / 1000.0) AT TIME ZONE $2)::date - date '1970-01-01'",
        )
        .bind(at.0)
        .bind(&self.zone.0)
        .fetch_one(&mut *session)
        .await?;
        let paying: i64 = sqlx::query_scalar("SELECT analytics_reader.one_paying()")
            .fetch_one(&mut *session)
            .await?;
        let lag = i64::try_from(CURSOR_LAG.as_millis()).unwrap_or(i64::MAX);
        let cursor: i64 =
            sqlx::query_scalar("SELECT analytics_reader.events_cursor(to_timestamp($1 / 1000.0))")
                .bind(at.0.saturating_sub(lag))
                .fetch_one(&mut *session)
                .await?;
        let to = EventId(cursor);
        let mut events = Vec::new();
        if let Some((from, to)) = EventStep::span(counted.cursor, to) {
            for event in Event::ALL {
                let count: i64 =
                    sqlx::query_scalar("SELECT analytics_reader.events_counted($1, $2, $3)")
                        .bind(from.0)
                        .bind(to.0)
                        .bind(event.as_str())
                        .fetch_one(&mut *session)
                        .await?;
                events.push((event, count));
            }
        }
        let mut days = Vec::new();
        for day in counted.days_to_count(Day(today)) {
            let created: i64 = sqlx::query_scalar(
                "SELECT analytics_reader.accounts_created(date '1970-01-01' + $1::int4)",
            )
            .bind(day.0)
            .fetch_one(&mut *session)
            .await?;
            let mut active = Vec::new();
            for product in Product::ALL {
                let names: Vec<&str> = Event::ALL
                    .iter()
                    .filter(|event| event.product() == product)
                    .map(|event| event.as_str())
                    .collect();
                let count: i64 = sqlx::query_scalar(
                    "SELECT analytics_reader.accounts_active(date '1970-01-01' + $1::int4, $2)",
                )
                .bind(day.0)
                .bind(names)
                .fetch_one(&mut *session)
                .await?;
                active.push((product, count));
            }
            let (started, refunded): (i64, i64) = sqlx::query_as(
                "SELECT analytics_reader.one_periods_started(date '1970-01-01' + $1::int4), \
                 analytics_reader.one_periods_refunded(date '1970-01-01' + $1::int4)",
            )
            .bind(day.0)
            .fetch_one(&mut *session)
            .await?;
            days.push(CountedDay::new(
                day,
                created,
                |product| count_of(&active, product),
                started,
                refunded,
            ));
        }
        Ok(Answer {
            samples: vec![Sample::count(Metric::OnePaying, paying)],
            days,
            events: Some(EventStep::new(counted.cursor, to, |event| {
                count_of(&events, event)
            })),
            ..Answer::default()
        })
    }
}

fn count_of<T: PartialEq>(counts: &[(T, i64)], subject: T) -> i64 {
    counts
        .iter()
        .find(|(counted, _)| *counted == subject)
        .map_or(0, |(_, count)| *count)
}
