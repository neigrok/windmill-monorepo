use domain::account::{AccountId, Email};
use domain::door::{Door, Provider};
use sqlx::postgres::PgPool;

use crate::errors::StoreFault;

#[derive(Clone)]
pub struct DoorRepository {
    pool: PgPool,
}

impl DoorRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find_by_account(&self, account: AccountId) -> Result<Vec<Door>, StoreFault> {
        let rows: Vec<(String, String, bool)> = sqlx::query_as(
            "select provider, email_at_link, relay from user_identities where user_id = $1
             order by provider, created_at, subject",
        )
        .bind(account.uuid())
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter()
            .map(|(provider, email, is_relay)| {
                let provider = Provider::parse(&provider).ok_or(StoreFault::Unread {
                    column: "user_identities.provider",
                })?;
                Ok(Door::stored(provider, Email::stored(email), is_relay))
            })
            .collect()
    }
}
