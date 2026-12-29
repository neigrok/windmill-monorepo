use domain::account::{AccountId, DisplayName};
use domain::clock::EpochMillis;
use domain::owed::{Owing, ProductService};
use domain::sign_in::ForkSource;
use sqlx::postgres::PgConnection;
use uuid::Uuid;

use crate::errors::SaveError;

// The calls the product services are owed, one row for each service that a change is to be told to.
pub struct OwedCallRepository;

impl OwedCallRepository {
    pub async fn owe(connection: &mut PgConnection, owing: &Owing) -> Result<(), SaveError> {
        match owing {
            Owing::AccountNamed { account, name } => {
                Self::owe_name(connection, *account, name).await
            }
            Owing::AccountEnded { account } => Self::owe_erasure(connection, *account).await,
            Owing::SessionEnded { session } => {
                Self::owe_revocation(connection, session.uuid()).await
            }
            Owing::KeyEnded { key } => Self::owe_revocation(connection, key.uuid()).await,
            Owing::ConnectionEnded { connection: ended } => {
                Self::owe_revocation(connection, ended.uuid()).await
            }
            Owing::ForkFollowed {
                account,
                source,
                held_until,
            } => Self::owe_plant(connection, *account, source, *held_until).await,
        }
    }

    // A newer name replaces one still owed. The order grows with each, so a service keeps the newest whichever comes last.
    async fn owe_name(
        connection: &mut PgConnection,
        account: AccountId,
        name: &DisplayName,
    ) -> Result<(), SaveError> {
        sqlx::query(
            "with named as materialized (select nextval('roadmap_name_orders') as place)
             insert into owed_service_calls (service, kind, target, body, next_at_ms)
             select service, 'put-account', $1, jsonb_build_object('name', $2::text, 'order', place)::text, 0
             from named, unnest($3::text[]) as service
             on conflict (service, kind, target) do update set body = excluded.body, attempts = 0, last_outcome = '',
                    next_at_ms = greatest(owed_service_calls.next_at_ms, excluded.next_at_ms),
                    version = owed_service_calls.version + 1",
        )
        .bind(account.uuid().to_string())
        .bind(name.as_str())
        .bind(ProductService::ALL.map(ProductService::name))
        .execute(connection)
        .await?;

        Ok(())
    }

    async fn owe_erasure(
        connection: &mut PgConnection,
        account: AccountId,
    ) -> Result<(), SaveError> {
        let account = account.uuid().to_string();
        sqlx::query(
            "delete from owed_service_calls
             where (kind in ('put-account', 'put-echoes') and target = $1)
                or (kind = 'plant-signup-fork' and starts_with(target, $1 || '/'))",
        )
        .bind(&account)
        .execute(&mut *connection)
        .await?;

        sqlx::query(
            "insert into owed_service_calls (service, kind, target, next_at_ms)
             select service, 'erase-account', $1, 0 from unnest($2::text[]) as service
             on conflict (service, kind, target) do nothing",
        )
        .bind(&account)
        .bind(ProductService::ALL.map(ProductService::name))
        .execute(connection)
        .await?;

        Ok(())
    }

    async fn owe_revocation(
        connection: &mut PgConnection,
        credential: Uuid,
    ) -> Result<(), SaveError> {
        sqlx::query(
            "insert into owed_service_calls (service, kind, target, next_at_ms)
             select service, 'revoke-credential', $1, 0 from unnest($2::text[]) as service
             on conflict (service, kind, target) do nothing",
        )
        .bind(credential.to_string())
        .bind(ProductService::ALL.map(ProductService::name))
        .execute(connection)
        .await?;

        Ok(())
    }

    // One copy of a roadmap for an account, however often its link is followed.
    async fn owe_plant(
        connection: &mut PgConnection,
        account: AccountId,
        source: &ForkSource,
        held_until: EpochMillis,
    ) -> Result<(), SaveError> {
        sqlx::query(
            "insert into owed_service_calls (service, kind, target, body, next_at_ms)
             values ($1, 'plant-signup-fork', $2 || '/' || $3,
                     jsonb_build_object('source', $3::text, 'account', $2::text)::text, $4)
             on conflict (service, kind, target) do nothing",
        )
        .bind(ProductService::Roadmap.name())
        .bind(account.uuid().to_string())
        .bind(source.as_str())
        .bind(held_until.get())
        .execute(connection)
        .await?;

        Ok(())
    }
}
