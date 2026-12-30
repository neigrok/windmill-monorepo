use std::fmt;

use domain::{AccountId, Environment, Instant, Lineage, StoreSubscriptionId};
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

use crate::ledger::{Ledger, StorageError, commit};
use crate::subscriptions::named;

const SELECT_HELD: &str = "select first.token as first, first.started_at, newest.token as newest, s.account_id \
     from play_store_purchases p \
     join play_store_purchases first on first.token = p.lineage \
     join play_store_purchases newest on newest.lineage = p.lineage and not newest.replaced \
     left join subscriptions s on s.store = 'play_store' and s.environment = first.environment \
         and s.store_subscription_id = first.token \
     where p.token = $1";
const RECORD_EARLIER: &str = "insert into play_store_purchases \
     (token, lineage, environment, started_at, replaced) values ($1, $2, $3, $4, true) on conflict do nothing";
// A purchase that was replaced never comes back into force: a reading of it applied late replaces nothing.
const REPLACE_OTHERS: &str = "update play_store_purchases set replaced = true \
     where lineage = $1 and token <> $2 and not replaced \
     and not exists (select from play_store_purchases read where read.token = $2 and read.replaced)";
// What Google says of an acknowledgement is its newest word, and one owed keeps since when it is.
const RECORD: &str = "insert into play_store_purchases \
     (token, lineage, environment, started_at, bought_again_after, unacknowledged_since) \
     values ($1, $2, $3, $4, $5, case when $6 then now_millis() end) \
     on conflict (token) do update set \
     bought_again_after = coalesce(play_store_purchases.bought_again_after, excluded.bought_again_after), \
     unacknowledged_since = case when $6 \
         then coalesce(play_store_purchases.unacknowledged_since, excluded.unacknowledged_since) end";
// Owed only for a purchase somebody has: one nobody claims is given back.
const SELECT_OWED: &str = "select p.token, p.environment, p.bought_again_after is not null as bought_again, \
     s.account_id, now_millis() - p.unacknowledged_since as owed_for_ms \
     from play_store_purchases p join subscriptions s on s.store = 'play_store' \
         and s.environment = p.environment and s.store_subscription_id = p.lineage \
     where p.unacknowledged_since is not null and s.account_id is not null \
     and (p.next_attempt_at is null or p.next_attempt_at <= now_millis()) \
     order by p.unacknowledged_since, p.token limit $1";
const ACKNOWLEDGED: &str = "update play_store_purchases set unacknowledged_since = null, next_attempt_at = null \
     where token = $1";
const POSTPONE: &str =
    "update play_store_purchases set next_attempt_at = now_millis() + $2 where token = $1";

// What a reading says of the purchase itself, kept in the transaction that applies the reading. Its token is a secret,
// like its lineage's name, so neither shows in Debug.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayStorePurchase {
    pub token: StoreSubscriptionId,
    pub started_at: Instant,
    pub bought_again_after: Option<StoreSubscriptionId>,
    // Google waits for a word of ours, and the purchase still runs.
    pub unacknowledged: bool,
    // Those of its lineage from before it that the ledger did not know, from the first on. A message about one of them
    // may still come, and must not pass for news.
    pub earlier: Vec<EarlierPurchase>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EarlierPurchase {
    pub token: StoreSubscriptionId,
    pub started_at: Instant,
}

// The lineage a purchase the ledger knows belongs to: its first purchase, which names it, the one in force, and the
// account it is bound to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldPurchase {
    pub first: StoreSubscriptionId,
    pub started_at: Instant,
    pub newest: StoreSubscriptionId,
    pub account_id: Option<Uuid>,
}

// A purchase that is somebody's and that Google waits for a word on.
#[derive(Clone, PartialEq, Eq)]
pub struct OwedAcknowledgement {
    pub token: StoreSubscriptionId,
    pub environment: Environment,
    // Bought again in Google Play itself, where the app could name no account.
    pub bought_again: bool,
    pub account_id: AccountId,
    pub owed_for_ms: i64,
}

impl fmt::Debug for OwedAcknowledgement {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OwedAcknowledgement")
            .field("environment", &self.environment)
            .field("bought_again", &self.bought_again)
            .finish_non_exhaustive()
    }
}

impl Ledger {
    pub async fn play_store_purchase(
        &self,
        token: &str,
    ) -> Result<Option<HeldPurchase>, StorageError> {
        let row: Option<HeldPurchaseRow> = sqlx::query_as(SELECT_HELD)
            .bind(token)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|row| HeldPurchase {
            first: StoreSubscriptionId::new(row.first),
            started_at: Instant::from_epoch_millis(row.started_at),
            newest: StoreSubscriptionId::new(row.newest),
            account_id: row.account_id,
        }))
    }

    // §7: at most `limit` purchases Google waits for a word on, the longest waiting first, but for those postponed.
    pub async fn owed_acknowledgements(
        &self,
        limit: i64,
    ) -> Result<Vec<OwedAcknowledgement>, StorageError> {
        let rows: Vec<OwedAcknowledgementRow> = sqlx::query_as(SELECT_OWED)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?;
        rows.into_iter()
            .map(|row| {
                Ok(OwedAcknowledgement {
                    token: StoreSubscriptionId::new(row.token),
                    environment: named(Environment::from_name, &row.environment)?,
                    bought_again: row.bought_again,
                    account_id: AccountId::new(row.account_id.to_string()),
                    owed_for_ms: row.owed_for_ms,
                })
            })
            .collect()
    }

    // Google took our word.
    pub async fn record_acknowledgement(
        &self,
        owed: &OwedAcknowledgement,
    ) -> Result<(), StorageError> {
        let mut transaction = self.begin_write().await?;
        sqlx::query(ACKNOWLEDGED)
            .bind(owed.token.as_str())
            .execute(&mut *transaction)
            .await?;
        commit(transaction).await
    }

    // Google did not take it: it stays owed and waits.
    pub async fn postpone_acknowledgement(
        &self,
        owed: &OwedAcknowledgement,
        by_millis: i64,
    ) -> Result<(), StorageError> {
        let mut transaction = self.begin_write().await?;
        sqlx::query(POSTPONE)
            .bind(owed.token.as_str())
            .bind(by_millis)
            .execute(&mut *transaction)
            .await?;
        commit(transaction).await
    }
}

// Keeps the purchase a reading was of as the one in force of its lineage, which the caller holds, unless another one has
// replaced it already.
pub(crate) async fn record(
    connection: &mut PgConnection,
    lineage: &Lineage,
    purchase: &PlayStorePurchase,
) -> Result<(), StorageError> {
    let first = lineage.store_subscription_id.as_str();
    let environment = lineage.environment.name();
    for earlier in &purchase.earlier {
        sqlx::query(RECORD_EARLIER)
            .bind(earlier.token.as_str())
            .bind(first)
            .bind(environment)
            .bind(earlier.started_at.epoch_millis())
            .execute(&mut *connection)
            .await?;
    }
    sqlx::query(REPLACE_OTHERS)
        .bind(first)
        .bind(purchase.token.as_str())
        .execute(&mut *connection)
        .await?;
    sqlx::query(RECORD)
        .bind(purchase.token.as_str())
        .bind(first)
        .bind(environment)
        .bind(purchase.started_at.epoch_millis())
        .bind(
            purchase
                .bought_again_after
                .as_ref()
                .map(StoreSubscriptionId::as_str),
        )
        .bind(purchase.unacknowledged)
        .execute(connection)
        .await?;
    Ok(())
}

#[derive(FromRow)]
struct HeldPurchaseRow {
    first: String,
    started_at: i64,
    newest: String,
    account_id: Option<Uuid>,
}

#[derive(FromRow)]
struct OwedAcknowledgementRow {
    token: String,
    environment: String,
    bought_again: bool,
    account_id: Uuid,
    owed_for_ms: i64,
}
