use domain::account::AccountId;
use domain::clock::EpochMillis;
use domain::debt::Debt;
use domain::period_grant::{Held, Known, PeriodGrant, PeriodStatement};
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

// The allowance each paid period funds in the AI service, and what that service last said of it.
#[derive(Clone)]
pub struct PeriodGrantRepository {
    pool: PgPool,
}

impl PeriodGrantRepository {
    const TABLE: &str = "period_grants";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, period: Uuid) -> Result<Option<PeriodGrant>, StoreFault> {
        Ok(self.find_all(&[period]).await?.pop())
    }

    pub async fn find_all(&self, periods: &[Uuid]) -> Result<Vec<PeriodGrant>, StoreFault> {
        let rows: Vec<PeriodGrantRow> =
            sqlx::query_as("select * from period_grants where period_id = any($1)")
                .bind(periods)
                .fetch_all(&self.pool)
                .await?;

        rows.into_iter().map(PeriodGrant::try_from).collect()
    }

    // Every close before any fund, then the earliest period first.
    pub async fn find_due(
        &self,
        now: EpochMillis,
        most: i64,
    ) -> Result<Vec<PeriodGrant>, StoreFault> {
        let rows: Vec<PeriodGrantRow> = sqlx::query_as(
            "select * from period_grants
             where owed_since_ms is not null and (next_attempt_ms is null or next_attempt_ms <= $1)
             order by (refunded_at_ms is null and erased_at_ms is null), period_start_ms, recorded_seq, period_id
             limit $2",
        )
        .bind(now.get())
        .bind(most)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(PeriodGrant::try_from).collect()
    }

    // The grants of running periods that were last answered for by then.
    pub async fn find_answered_by(
        &self,
        by: EpochMillis,
        now: EpochMillis,
        most: i64,
    ) -> Result<Vec<PeriodGrant>, StoreFault> {
        let rows: Vec<PeriodGrantRow> = sqlx::query_as(
            "select * from period_grants
             where owed_since_ms is null and answer is not null and answered_at_ms <= $1 and period_end_ms > $2
             order by (refunded_at_ms is null and erased_at_ms is null), period_start_ms, recorded_seq, period_id
             limit $3",
        )
        .bind(by.get())
        .bind(now.get())
        .bind(most)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(PeriodGrant::try_from).collect()
    }

    pub async fn save(connection: &mut PgConnection, grant: &PeriodGrant) -> Result<(), SaveError> {
        let statement = if grant.version().is_new() {
            "insert into period_grants
                 (period_id, account_id, period_start_ms, period_end_ms, recorded_seq, refunded_at_ms, erased_at_ms,
                  statement_epoch, statement_seq, owed_since_ms, attempts, next_attempt_ms, reported_at_ms, answer,
                  answered_at_ms, answered_closed_at_ms, version)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17 + 1)"
        } else {
            "update period_grants
             set account_id = $2, period_start_ms = $3, period_end_ms = $4, recorded_seq = $5, refunded_at_ms = $6,
                 erased_at_ms = $7, statement_epoch = $8, statement_seq = $9, owed_since_ms = $10, attempts = $11,
                 next_attempt_ms = $12, reported_at_ms = $13, answer = $14, answered_at_ms = $15,
                 answered_closed_at_ms = $16, version = version + 1
             where period_id = $1 and version = $17"
        };
        let known = grant.known();
        let closed_at = known.and_then(|known| match known.held {
            Held::Closed { at } => Some(at.get()),
            Held::Funded | Held::Nothing | Held::Conflict => None,
        });

        let written = sqlx::query(statement)
            .bind(grant.period())
            .bind(grant.account().map(AccountId::uuid))
            .bind(grant.start().get())
            .bind(grant.end().get())
            .bind(grant.recorded_seq())
            .bind(grant.refunded_at().map(EpochMillis::get))
            .bind(grant.erased_at().map(EpochMillis::get))
            .bind(&grant.statement().epoch)
            .bind(grant.statement().seq)
            .bind(grant.debt().map(|debt| debt.since().get()))
            .bind(grant.debt().map_or(0, Debt::attempts))
            .bind(grant.debt().and_then(Debt::next_at).map(EpochMillis::get))
            .bind(grant.debt().and_then(Debt::reported_at).map(EpochMillis::get))
            .bind(known.map(|known| known.held.name()))
            .bind(known.map(|known| known.at.get()))
            .bind(closed_at)
            .bind(grant.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    pub async fn remove(
        connection: &mut PgConnection,
        grant: &PeriodGrant,
    ) -> Result<(), SaveError> {
        let removed =
            sqlx::query("delete from period_grants where period_id = $1 and version = $2")
                .bind(grant.period())
                .bind(grant.version().get())
                .execute(connection)
                .await?;

        SaveError::unless_one(Self::TABLE, removed.rows_affected())
    }
}

#[derive(sqlx::FromRow)]
struct PeriodGrantRow {
    period_id: Uuid,
    account_id: Option<Uuid>,
    period_start_ms: i64,
    period_end_ms: i64,
    recorded_seq: i64,
    refunded_at_ms: Option<i64>,
    erased_at_ms: Option<i64>,
    statement_epoch: String,
    statement_seq: i64,
    owed_since_ms: Option<i64>,
    attempts: i32,
    next_attempt_ms: Option<i64>,
    reported_at_ms: Option<i64>,
    answer: Option<String>,
    answered_at_ms: Option<i64>,
    answered_closed_at_ms: Option<i64>,
    version: i64,
}

impl TryFrom<PeriodGrantRow> for PeriodGrant {
    type Error = StoreFault;

    fn try_from(row: PeriodGrantRow) -> Result<Self, StoreFault> {
        let closed_at = row.answered_closed_at_ms.map(EpochMillis::new);
        let held = match (row.answer.as_deref(), closed_at) {
            (None, _) => None,
            (Some("funded"), _) => Some(Held::Funded),
            (Some("closed"), Some(at)) => Some(Held::Closed { at }),
            (Some("unchanged"), _) => Some(Held::Nothing),
            (Some("conflict"), _) => Some(Held::Conflict),
            (Some(_), _) => {
                return Err(StoreFault::Unread {
                    column: "period_grants.answer",
                });
            }
        };
        let known = held.zip(row.answered_at_ms).map(|(held, at)| Known {
            held,
            at: EpochMillis::new(at),
        });
        let debt = row.owed_since_ms.map(|since| {
            Debt::stored(
                EpochMillis::new(since),
                row.attempts,
                row.next_attempt_ms.map(EpochMillis::new),
                row.reported_at_ms.map(EpochMillis::new),
            )
        });

        Ok(PeriodGrant::stored(
            row.period_id,
            row.account_id.map(AccountId::new),
            EpochMillis::new(row.period_start_ms),
            EpochMillis::new(row.period_end_ms),
            row.recorded_seq,
            row.refunded_at_ms.map(EpochMillis::new),
            row.erased_at_ms.map(EpochMillis::new),
            PeriodStatement {
                epoch: row.statement_epoch,
                seq: row.statement_seq,
            },
            debt,
            known,
            Version::new(row.version),
        ))
    }
}
