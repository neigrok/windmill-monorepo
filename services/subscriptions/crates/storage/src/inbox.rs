use std::fmt;

use domain::{Environment, Instant, Store};
use sqlx::{FromRow, PgConnection};

use crate::ledger::{self, Ledger, PgQuery, StorageError, commit};
use crate::subscriptions::named;

const KEEP: &str = "insert into inbox (store, notification_id, environment, signed_payload) \
     values ($1, $2, $3, $4) on conflict do nothing";
const SELECT_KEPT_UNSETTLED: &str = "select store, notification_id, environment, signed_payload from inbox \
     where store = $1 and notification_id = $2 and settled_at is null";
const SELECT_UNSETTLED: &str = "select store, notification_id, environment, signed_payload from inbox \
     where settled_at is null and (next_attempt_at is null or next_attempt_at <= now_millis()) \
     order by received_at, notification_id limit $1";
const SELECT_INBOX_BACKLOG: &str = "select count(*)::bigint, \
     case when count(*) > 0 then greatest(now_millis() - min(received_at), 0)::bigint end \
     from inbox where settled_at is null";
const SELECT_NEWEST_RECEIVED_AT: &str = "select max(received_at) from inbox \
     where store = $1 and environment = $2";
const SELECT_HISTORY_WATERMARK: &str = "select synced_through from history_watermarks \
     where store = $1 and environment = $2";
const SEED_HISTORY_WATERMARK: &str = "insert into history_watermarks (store, environment, synced_through) \
     values ($1, $2, $3) on conflict (store, environment) do nothing";
const ADVANCE_HISTORY_WATERMARK: &str = "insert into history_watermarks (store, environment, synced_through) \
     values ($1, $2, $3) on conflict (store, environment) \
     do update set synced_through = greatest(history_watermarks.synced_through, excluded.synced_through)";
// A kept notification's lock. Every write that changes its inbox row holds it first, so the door, a redelivery and the
// sweep apply it once, and a settle, a postponement or a failed attempt counted beside an apply waits for the apply to
// end. `receive` only inserts the row.
const HOLD_NOTIFICATION: &str = "select pg_advisory_xact_lock(hashtextextended(\
     format('notification %s %s', $1::text, $2::text), 0))";
const IS_UNSETTLED: &str = "select exists (select from inbox \
     where store = $1 and notification_id = $2 and settled_at is null)";
const SETTLE: &str = "update inbox set settled_at = now_millis(), outcome = $3 \
     where store = $1 and notification_id = $2 and settled_at is null";
const POSTPONE: &str = "update inbox set next_attempt_at = now_millis() + $3 \
     where store = $1 and notification_id = $2 and settled_at is null";
const POSTPONE_WHILE_YOUNG: &str = "update inbox set next_attempt_at = now_millis() + $3 \
     where store = $1 and notification_id = $2 and settled_at is null and received_at > now_millis() - $4";
// The attempt that fails for the n-th time for a reason a retry cannot change waits 2^(n-1) hours before the next,
// 1, 2, 4 and 8 hours, and the fifth settles the notification `failed`, which the sweep reports.
const COUNT_FAILED_ATTEMPT: &str = "update inbox set attempts = attempts + 1, \
     next_attempt_at = now_millis() + 3600000 * (1::bigint << attempts), \
     settled_at = case when attempts + 1 >= 5 then now_millis() end, \
     outcome = case when attempts + 1 >= 5 then 'failed' end \
     where store = $1 and notification_id = $2 and settled_at is null";

// A store's notification as its door verified it: the store's own id for it, and the payload as sent,
// which no log line or panic message may carry (spec §10).
#[derive(Clone, PartialEq, Eq)]
pub struct Notification {
    pub store: Store,
    pub id: String,
    // Unknown for a message of Google Play's, which does not say.
    pub environment: Option<Environment>,
    pub signed_payload: String,
}

impl fmt::Debug for Notification {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let environment: &dyn fmt::Debug = match &self.environment {
            Some(environment) => environment,
            None => &"(unstated)",
        };
        formatter
            .debug_struct("Notification")
            .field("store", &self.store)
            .field("id", &self.id)
            .field("environment", environment)
            .field("signed_payload", &"(redacted)")
            .finish()
    }
}

// A notification the inbox holds. Only the ledger makes one, so nothing applies a notification it does not keep.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptNotification(Notification);

impl KeptNotification {
    pub fn notification(&self) -> &Notification {
        &self.0
    }

    fn lock(&self) -> PgQuery<'_> {
        sqlx::query(HOLD_NOTIFICATION)
            .bind(self.0.store.name())
            .bind(&self.0.id)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Receipt {
    Kept(KeptNotification),
    // The inbox already holds a notification by this store's id, and nothing changed. While it is unsettled it is
    // handed back, so the door can apply a redelivery at once.
    Duplicate(Option<KeptNotification>),
}

// How many inbox notifications remain unsettled (excluding those settled as `failed`) and how long the oldest has waited.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InboxBacklog {
    pub unsettled: i64,
    pub oldest_age_ms: Option<i64>,
}

impl Ledger {
    // §5.1 step 3: keeps the notification, once, within the bounds of every write.
    pub async fn receive(&self, notification: Notification) -> Result<Receipt, StorageError> {
        let mut transaction = self.begin_write().await?;
        let kept = sqlx::query(KEEP)
            .bind(notification.store.name())
            .bind(&notification.id)
            .bind(notification.environment.map(Environment::name))
            .bind(&notification.signed_payload)
            .execute(&mut *transaction)
            .await?;
        let receipt = if kept.rows_affected() == 0 {
            let unsettled: Option<NotificationRow> = sqlx::query_as(SELECT_KEPT_UNSETTLED)
                .bind(notification.store.name())
                .bind(&notification.id)
                .fetch_optional(&mut *transaction)
                .await?;
            Receipt::Duplicate(unsettled.map(KeptNotification::try_from).transpose()?)
        } else {
            Receipt::Kept(KeptNotification(notification))
        };
        commit(transaction).await?;
        Ok(receipt)
    }

    // §7 step 1: at most `limit` notifications kept and not yet settled, the longest kept first, but for those
    // waiting after a failed attempt.
    pub async fn unsettled(&self, limit: i64) -> Result<Vec<KeptNotification>, StorageError> {
        let rows: Vec<NotificationRow> = sqlx::query_as(SELECT_UNSETTLED)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?;
        rows.into_iter().map(KeptNotification::try_from).collect()
    }

    // §10: count and oldest age of unsettled (non-failed) inbox rows, read via the partial `inbox_unsettled` index.
    pub async fn inbox_backlog(&self) -> Result<InboxBacklog, StorageError> {
        let (unsettled, oldest_age_ms): (i64, Option<i64>) = sqlx::query_as(SELECT_INBOX_BACKLOG)
            .fetch_one(&self.pool)
            .await?;
        Ok(InboxBacklog {
            unsettled,
            oldest_age_ms,
        })
    }

    // §7 step 4: when the ledger last kept a notification for this store and environment, if ever.
    pub async fn newest_inbox_received_at(
        &self,
        store: Store,
        environment: Environment,
    ) -> Result<Option<Instant>, StorageError> {
        let received_at: Option<i64> = sqlx::query_scalar(SELECT_NEWEST_RECEIVED_AT)
            .bind(store.name())
            .bind(environment.name())
            .fetch_one(&self.pool)
            .await?;
        Ok(received_at.map(Instant::from_epoch_millis))
    }

    // §7 step 4: the persisted instant through which notification history has been cleanly synced.
    pub async fn history_synced_through(
        &self,
        store: Store,
        environment: Environment,
    ) -> Result<Option<Instant>, StorageError> {
        let synced_through: Option<i64> = sqlx::query_scalar(SELECT_HISTORY_WATERMARK)
            .bind(store.name())
            .bind(environment.name())
            .fetch_optional(&self.pool)
            .await?;
        Ok(synced_through.map(Instant::from_epoch_millis))
    }

    // Records an initial history watermark only if none exists yet, so a partial first pass that inserts rows into
    // `inbox` before failing never advances the fallback past pages it did not finish.
    pub async fn seed_history_watermark(
        &self,
        store: Store,
        environment: Environment,
        through: Instant,
    ) -> Result<(), StorageError> {
        let mut transaction = self.begin_write().await?;
        sqlx::query(SEED_HISTORY_WATERMARK)
            .bind(store.name())
            .bind(environment.name())
            .bind(through.epoch_millis())
            .execute(&mut *transaction)
            .await?;
        commit(transaction).await
    }

    // Advances the persisted history watermark monotonically once a history pass finishes all pages cleanly.
    pub async fn advance_history_watermark(
        &self,
        store: Store,
        environment: Environment,
        through: Instant,
    ) -> Result<(), StorageError> {
        let mut transaction = self.begin_write().await?;
        sqlx::query(ADVANCE_HISTORY_WATERMARK)
            .bind(store.name())
            .bind(environment.name())
            .bind(through.epoch_millis())
            .execute(&mut *transaction)
            .await?;
        commit(transaction).await
    }

    // Settles a notification there is nothing to apply for, such as Apple's test, with the code of what it was.
    // One settled already keeps its first outcome.
    pub async fn settle(
        &self,
        kept: &KeptNotification,
        outcome: &'static str,
    ) -> Result<(), StorageError> {
        let mut transaction = self.begin_write().await?;
        ledger::hold(&mut transaction, kept.lock()).await?;
        settle(&mut transaction, kept, outcome).await?;
        commit(transaction).await
    }

    // Leaves a kept notification unsettled and out of `unsettled` for `by_millis`: one that waits on what no retry
    // brings sooner, such as its subscription's status. A redelivery still hands it back.
    pub async fn postpone(
        &self,
        kept: &KeptNotification,
        by_millis: i64,
    ) -> Result<(), StorageError> {
        let mut transaction = self.begin_write().await?;
        ledger::hold(&mut transaction, kept.lock()).await?;
        sqlx::query(POSTPONE)
            .bind(kept.0.store.name())
            .bind(&kept.0.id)
            .bind(by_millis)
            .execute(&mut *transaction)
            .await?;
        commit(transaction).await
    }

    // The same for one that may wait `at_most_millis` in all since the ledger kept it: false once it has, and then
    // nothing changed.
    pub async fn postpone_while_young(
        &self,
        kept: &KeptNotification,
        by_millis: i64,
        at_most_millis: i64,
    ) -> Result<bool, StorageError> {
        let mut transaction = self.begin_write().await?;
        ledger::hold(&mut transaction, kept.lock()).await?;
        let postponed = sqlx::query(POSTPONE_WHILE_YOUNG)
            .bind(kept.0.store.name())
            .bind(&kept.0.id)
            .bind(by_millis)
            .bind(at_most_millis)
            .execute(&mut *transaction)
            .await?;
        commit(transaction).await?;
        Ok(postponed.rows_affected() == 1)
    }

    pub(crate) async fn count_failed_attempt(
        &self,
        kept: &KeptNotification,
    ) -> Result<(), StorageError> {
        let mut transaction = self.begin_write().await?;
        ledger::hold(&mut transaction, kept.lock()).await?;
        sqlx::query(COUNT_FAILED_ATTEMPT)
            .bind(kept.0.store.name())
            .bind(&kept.0.id)
            .execute(&mut *transaction)
            .await?;
        commit(transaction).await
    }
}

// Holds the kept notification's lock until the transaction ends; false when it is settled already.
pub(crate) async fn hold_unsettled(
    connection: &mut PgConnection,
    kept: &KeptNotification,
) -> Result<bool, StorageError> {
    ledger::hold(connection, kept.lock()).await?;
    Ok(sqlx::query_scalar(IS_UNSETTLED)
        .bind(kept.0.store.name())
        .bind(&kept.0.id)
        .fetch_one(connection)
        .await?)
}

pub(crate) async fn settle(
    connection: &mut PgConnection,
    kept: &KeptNotification,
    outcome: &'static str,
) -> Result<(), StorageError> {
    sqlx::query(SETTLE)
        .bind(kept.0.store.name())
        .bind(&kept.0.id)
        .bind(outcome)
        .execute(connection)
        .await?;
    Ok(())
}

#[derive(FromRow)]
struct NotificationRow {
    store: String,
    notification_id: String,
    environment: Option<String>,
    signed_payload: String,
}

impl TryFrom<NotificationRow> for KeptNotification {
    type Error = StorageError;

    fn try_from(row: NotificationRow) -> Result<KeptNotification, StorageError> {
        Ok(KeptNotification(Notification {
            store: named(Store::from_name, &row.store)?,
            id: row.notification_id,
            environment: row
                .environment
                .map(|environment| named(Environment::from_name, &environment))
                .transpose()?,
            signed_payload: row.signed_payload,
        }))
    }
}
