use crate::StoreError;
use crate::reports::{self, ReportDelivery, ReportId};
use crate::store::{Lock, Session, bounded};
use analytics_domain::{
    Acknowledgement, Alert, AlertId, ChatDigest, Facts, Firing, Metric, RuleId, Sent, Severity,
    State, UnixMillis,
};
use sqlx::postgres::PgArguments;
use sqlx::{Connection, PgConnection, Postgres};

// An alert as the store keeps it: its id, the alert, and the sink's id of the message an edit changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub id: AlertId,
    pub alert: Alert,
    pub message: Option<i64>,
}

// The alerts a load read, and how many of its rows this build cannot read, which it leaves out so they never stop the
// others: a row a newer build wrote, or one the database holds wrong.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Alerts {
    pub stored: Vec<Stored>,
    pub undecodable: usize,
}

impl Alerts {
    fn of(rows: Vec<Row>) -> Self {
        let mut alerts = Self::default();
        for row in rows {
            match row.stored() {
                Ok(stored) => alerts.stored.push(stored),
                Err(_) => alerts.undecodable += 1,
            }
        }
        alerts
    }
}

// The message the sink took for an alert, a new one or an edit of the one last sent, which later edits change; the
// severity it now shows, which a press on its Acknowledge button covers (spec §6.1); and whether it carries the button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub message: i64,
    pub severity: Severity,
    pub button: bool,
}

// The writes one transaction on the lock's session commits, so they commit only while the process holds the lock
// (INV-8): alerts opened, alerts whose life or acknowledgement changed, what the sink was given for an alert or a report,
// where the Telegram poller resumes, and the chat the sink told that the service writes to it. Each writer touches only
// its own columns: a change never what was sent, a delivery nothing else.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    opened: Vec<Alert>,
    changed: Vec<(AlertId, Alert)>,
    delivered: Vec<(AlertId, Sent, Option<Shown>)>,
    reported: Vec<(ReportId, ReportDelivery, UnixMillis)>,
    offset: Option<i64>,
    connected: Option<(ChatDigest, UnixMillis)>,
}

impl Batch {
    pub fn open(&mut self, alert: Alert) {
        self.opened.push(alert);
    }

    pub fn change(&mut self, id: AlertId, alert: &Alert) {
        self.changed.push((id, alert.clone()));
    }

    pub fn deliver(&mut self, id: AlertId, record: Sent, shown: Option<Shown>) {
        self.delivered.push((id, record, shown));
    }

    pub fn report(&mut self, id: ReportId, delivery: ReportDelivery, at: UnixMillis) {
        self.reported.push((id, delivery, at));
    }

    pub fn offset(&mut self, next: i64) {
        self.offset = Some(next);
    }

    pub fn connected(&mut self, chat: ChatDigest, at: UnixMillis) {
        self.connected = Some((chat, at));
    }
}

// Every column of a row of `alerts`, as `Row` reads them.
macro_rules! columns {
    () => {
        "id, rule, metric, subject, opened_at_ms, changed_at_ms, severity, read_at_ms, lower_readings, \
         clear_readings, facts, spent_nano_usd, held_nano_usd, limit_nano_usd, resets_at_ms, reaches_at_ms, counted, \
         peak, acknowledged_at_ms, acknowledged_severity, resolved_at_ms, sent_state, sent_severity, sent_highest, \
         sent_repeat_at_ms, message_id"
    };
}

// The columns of an alert's life and acknowledgement, which opening it and changing it write and a delivery never does,
// in the order `bind_life` binds them.
macro_rules! life {
    () => {
        "changed_at_ms, severity, read_at_ms, lower_readings, clear_readings, facts, spent_nano_usd, held_nano_usd, \
         limit_nano_usd, resets_at_ms, reaches_at_ms, counted, peak, acknowledged_at_ms, acknowledged_severity, \
         resolved_at_ms"
    };
}

impl Alerts {
    // Every alert not resolved before `since`, in the order they opened: those a report of a date that began at `since`
    // may list.
    pub(crate) async fn since(
        connection: &mut PgConnection,
        since: UnixMillis,
    ) -> Result<Self, sqlx::Error> {
        let rows = sqlx::query_as::<_, Row>(concat!(
            "SELECT ",
            columns!(),
            " FROM alerts WHERE resolved_at_ms IS NULL OR resolved_at_ms >= $1 ORDER BY id"
        ))
        .bind(since.0)
        .fetch_all(connection)
        .await?;
        Ok(Self::of(rows))
    }
}

impl Session {
    // The alerts the sink may still be owed something for: every one but those whose resolution is recorded, the
    // earliest change first.
    pub async fn unfinished(&mut self) -> Result<Alerts, StoreError> {
        let load = sqlx::query_as::<_, Row>(concat!(
            "SELECT ",
            columns!(),
            " FROM alerts WHERE sent_state IS DISTINCT FROM 'resolved' ORDER BY changed_at_ms, id"
        ))
        .fetch_all(&mut self.connection);
        Ok(Alerts::of(bounded(self.deadline, load).await?))
    }

    pub async fn telegram_offset(&mut self) -> Result<Option<i64>, StoreError> {
        let load = sqlx::query_scalar("SELECT next_update FROM telegram_offset")
            .fetch_optional(&mut self.connection);
        bounded(self.deadline, load).await
    }
}

impl Lock {
    // Every alert not resolved, the oldest first.
    pub async fn open_alerts(&mut self) -> Result<Alerts, StoreError> {
        let load = sqlx::query_as::<_, Row>(concat!(
            "SELECT ",
            columns!(),
            " FROM alerts WHERE resolved_at_ms IS NULL ORDER BY id"
        ))
        .fetch_all(&mut self.session.connection);
        Ok(Alerts::of(bounded(self.session.deadline, load).await?))
    }

    // Whether the sink told `chat` that the service writes to it, with this token (spec §8).
    pub async fn told(&mut self, chat: ChatDigest) -> Result<bool, StoreError> {
        let load = sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM telegram_connected WHERE chat_digest = $1)",
        )
        .bind(&chat.0[..])
        .fetch_one(&mut self.session.connection);
        bounded(self.session.deadline, load).await
    }

    // The alert a press on `message`'s Acknowledge button names, and the severity that message was last recorded
    // showing; None when the store holds no such alert or none this build can read, and no severity when it holds no
    // such message of it.
    pub async fn pressed(
        &mut self,
        alert: AlertId,
        message: i64,
    ) -> Result<Option<(Stored, Option<Severity>)>, StoreError> {
        let Ok(id) = i64::try_from(alert.0) else {
            return Ok(None);
        };
        let connection = &mut self.session.connection;
        let load = async {
            let Some(row) = sqlx::query_as::<_, Row>(concat!(
                "SELECT ",
                columns!(),
                " FROM alerts WHERE id = $1"
            ))
            .bind(id)
            .fetch_optional(&mut *connection)
            .await?
            else {
                return Ok(None);
            };
            let shown: Option<String> = sqlx::query_scalar(
                "SELECT severity FROM alert_messages WHERE alert = $1 AND message_id = $2",
            )
            .bind(id)
            .bind(message)
            .fetch_optional(&mut *connection)
            .await?;
            Ok::<_, sqlx::Error>(Some((row, shown)))
        };
        let Some((row, shown)) = bounded(self.session.deadline, load).await? else {
            return Ok(None);
        };
        let Ok(stored) = row.stored() else {
            return Ok(None);
        };
        let shown = shown.map(|name| severity(&name)).transpose()?;
        Ok(Some((stored, shown)))
    }

    // Commits the batch in one transaction on the lock's session, so only while the process holds the lock (INV-8). Its
    // changes come first, so an alert resolved in it makes room for one it opens. A second alert opened for a rule and
    // subject with one open fails on INV-7's index and commits nothing. The ids of the alerts opened, in order.
    pub async fn commit(&mut self, batch: Batch) -> Result<Vec<AlertId>, StoreError> {
        let connection = &mut self.session.connection;
        let write = async {
            let mut transaction = connection.begin().await?;
            let mut opened = Vec::new();
            for (id, alert) in &batch.changed {
                let update = sqlx::query_scalar(concat!(
                    "UPDATE alerts SET (",
                    life!(),
                    ") = ($2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17) \
                     WHERE id = $1 RETURNING id"
                ))
                .bind(stored_id(*id));
                bind_life(update, alert)
                    .fetch_one(&mut *transaction)
                    .await?;
            }
            for alert in &batch.opened {
                let insert = sqlx::query_scalar(concat!(
                    "INSERT INTO alerts (rule, metric, subject, opened_at_ms, ",
                    life!(),
                    ") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, \
                     $19, $20) RETURNING id"
                ))
                .bind(alert.rule.as_str())
                .bind(alert.subject.key())
                .bind(alert.subject.subject())
                .bind(alert.opened_at.0);
                opened.push(
                    bind_life(insert, alert)
                        .fetch_one(&mut *transaction)
                        .await?,
                );
            }
            for (id, record, shown) in &batch.delivered {
                sqlx::query_scalar::<_, i64>(
                    "UPDATE alerts SET sent_state = $2, sent_severity = $3, sent_highest = $4, sent_repeat_at_ms = $5, \
                     message_id = COALESCE($6, message_id) WHERE id = $1 RETURNING id",
                )
                .bind(stored_id(*id))
                .bind(record.state.as_str())
                .bind(record.severity.as_str())
                .bind(record.highest.as_str())
                .bind(record.repeat_at.map(|at| at.0))
                .bind(shown.map(|shown| shown.message))
                .fetch_one(&mut *transaction)
                .await?;
                if let Some(shown) = shown.filter(|shown| shown.button) {
                    sqlx::query(
                        "INSERT INTO alert_messages (alert, message_id, severity) VALUES ($1, $2, $3) \
                         ON CONFLICT (alert, message_id) DO UPDATE SET severity = excluded.severity",
                    )
                    .bind(stored_id(*id))
                    .bind(shown.message)
                    .bind(shown.severity.as_str())
                    .execute(&mut *transaction)
                    .await?;
                }
            }
            for (id, delivery, at) in &batch.reported {
                reports::deliver(&mut transaction, *id, *delivery, *at).await?;
            }
            if let Some(next) = batch.offset {
                sqlx::query(
                    "INSERT INTO telegram_offset (next_update) VALUES ($1) \
                     ON CONFLICT (singleton) DO UPDATE SET next_update = excluded.next_update",
                )
                .bind(next)
                .execute(&mut *transaction)
                .await?;
            }
            // A chat is told once for its digest: the first record stands.
            if let Some((chat, at)) = batch.connected {
                sqlx::query(
                    "INSERT INTO telegram_connected (chat_digest, told_at_ms) VALUES ($1, $2) \
                     ON CONFLICT (chat_digest) DO NOTHING",
                )
                .bind(&chat.0[..])
                .bind(at.0)
                .execute(&mut *transaction)
                .await?;
            }
            transaction.commit().await?;
            Ok::<_, sqlx::Error>(opened)
        };
        let opened = bounded(self.session.deadline, write).await?;
        opened
            .into_iter()
            .map(|id| {
                u64::try_from(id)
                    .map(AlertId)
                    .map_err(|_| StoreError::Decode)
            })
            .collect()
    }
}

// Binds the columns `life!` names, in its order.
fn bind_life<'q>(
    query: sqlx::query::QueryScalar<'q, Postgres, i64, PgArguments>,
    alert: &Alert,
) -> sqlx::query::QueryScalar<'q, Postgres, i64, PgArguments> {
    let firing = alert.firing;
    let (kind, spent, held, limit, resets_at, reaches_at, counted) = match firing.facts {
        Facts::Level {
            spent,
            held,
            limit,
            resets_at,
        } => (
            "level",
            Some(spent),
            Some(held),
            Some(limit),
            Some(resets_at.0),
            None,
            None,
        ),
        Facts::Runway {
            spent,
            limit,
            resets_at,
            reaches_at,
        } => (
            "runway",
            Some(spent),
            None,
            Some(limit),
            Some(resets_at.0),
            reaches_at.map(|at| at.0),
            None,
        ),
        Facts::Flag => ("flag", None, None, None, None, None, None),
        Facts::Count { counted } => ("count", None, None, None, None, None, Some(counted)),
    };
    query
        .bind(alert.changed_at.0)
        .bind(firing.severity.as_str())
        .bind(firing.read_at.0)
        .bind(i16::from(firing.lower))
        .bind(i16::from(firing.clear))
        .bind(kind)
        .bind(spent)
        .bind(held)
        .bind(limit)
        .bind(resets_at)
        .bind(reaches_at)
        .bind(counted)
        .bind(alert.peak.as_str())
        .bind(
            alert
                .acknowledged
                .map(|acknowledgement| acknowledgement.at.0),
        )
        .bind(
            alert
                .acknowledged
                .map(|acknowledgement| acknowledgement.severity.as_str()),
        )
        .bind(alert.resolved_at.map(|at| at.0))
}

// The database gives ids from 1, so an id a u64 holds past i64 is none it gave and matches no row.
fn stored_id(id: AlertId) -> i64 {
    i64::try_from(id.0).unwrap_or(-1)
}

fn severity(name: &str) -> Result<Severity, StoreError> {
    Severity::parse(name).ok_or(StoreError::Decode)
}

// One row of `alerts`, as written.
#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    rule: String,
    metric: String,
    subject: Option<String>,
    opened_at_ms: i64,
    changed_at_ms: i64,
    severity: String,
    read_at_ms: i64,
    lower_readings: i16,
    clear_readings: i16,
    facts: String,
    spent_nano_usd: Option<i64>,
    held_nano_usd: Option<i64>,
    limit_nano_usd: Option<i64>,
    resets_at_ms: Option<i64>,
    reaches_at_ms: Option<i64>,
    counted: Option<i64>,
    peak: String,
    acknowledged_at_ms: Option<i64>,
    acknowledged_severity: Option<String>,
    resolved_at_ms: Option<i64>,
    sent_state: Option<String>,
    sent_severity: Option<String>,
    sent_highest: Option<String>,
    sent_repeat_at_ms: Option<i64>,
    message_id: Option<i64>,
}

impl Row {
    // A metric or subject this build no longer knows reads as `Metric::Unknown`, which no rule watches; any other value it
    // cannot read leaves the row undecodable.
    fn stored(self) -> Result<Stored, StoreError> {
        let decode = StoreError::Decode;
        let need = |value: Option<i64>| value.ok_or(decode);
        let facts = match self.facts.as_str() {
            "level" => Facts::Level {
                spent: need(self.spent_nano_usd)?,
                held: need(self.held_nano_usd)?,
                limit: need(self.limit_nano_usd)?,
                resets_at: UnixMillis(need(self.resets_at_ms)?),
            },
            "runway" => Facts::Runway {
                spent: need(self.spent_nano_usd)?,
                limit: need(self.limit_nano_usd)?,
                resets_at: UnixMillis(need(self.resets_at_ms)?),
                reaches_at: self.reaches_at_ms.map(UnixMillis),
            },
            "flag" => Facts::Flag,
            "count" => Facts::Count {
                counted: need(self.counted)?,
            },
            _ => return Err(decode),
        };
        let readings = |count: i16| u8::try_from(count).map_err(|_| decode);
        let firing = Firing {
            severity: severity(&self.severity)?,
            facts,
            read_at: UnixMillis(self.read_at_ms),
            lower: readings(self.lower_readings)?,
            clear: readings(self.clear_readings)?,
        };
        let acknowledged = match (self.acknowledged_at_ms, self.acknowledged_severity) {
            (Some(at), Some(name)) => Some(Acknowledgement {
                at: UnixMillis(at),
                severity: severity(&name)?,
            }),
            _ => None,
        };
        let sent = match (self.sent_state, self.sent_severity, self.sent_highest) {
            (Some(state), Some(shown), Some(highest)) => Some(Sent {
                state: State::parse(&state).ok_or(decode)?,
                severity: severity(&shown)?,
                highest: severity(&highest)?,
                repeat_at: self.sent_repeat_at_ms.map(UnixMillis),
            }),
            _ => None,
        };
        Ok(Stored {
            id: AlertId(u64::try_from(self.id).map_err(|_| decode)?),
            alert: Alert {
                rule: RuleId::new(&self.rule).ok_or(decode)?,
                subject: Metric::parse(&self.metric, self.subject.as_deref())
                    .unwrap_or(Metric::Unknown),
                opened_at: UnixMillis(self.opened_at_ms),
                changed_at: UnixMillis(self.changed_at_ms),
                firing,
                peak: severity(&self.peak)?,
                acknowledged,
                resolved_at: self.resolved_at_ms.map(UnixMillis),
                sent,
            },
            message: self.message_id,
        })
    }
}
