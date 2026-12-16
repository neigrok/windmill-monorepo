use sqlx::{Connection, PgConnection};
use sync_core::limits::LOCK_TIMEOUT;
use sync_server::errors::{StoreFault, TransientCause};
use sync_server::ports::store::Store;
use tokio::time::timeout;

use crate::errors::{ServeError, lock_fault, silence_fault, store_fault};
use crate::meta::PgMeta;
use crate::rows::PgRows;
use crate::store::PgStore;
use crate::visibility::VisibilityRules;

// Who has the store: every service that serves it shares one advisory lock, and a tool takes it whole.
pub struct PgClaims<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgClaims<'t> {
    // A write transaction's share, taken by the query of its BEGIN and kept until it ends: no write lands
    // beside a tool, whatever became of its service's claim. It waits under the lock timeout set before it.
    pub const SHARE_FOR_WRITE: &str =
        "select pg_advisory_xact_lock_shared(hashtext('serve'), hashtext('sync'))";

    pub fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
    }

    // Whole, until the session ends or gives it up; not taken while a service or another tool has it.
    pub async fn take(&mut self) -> Result<bool, StoreFault> {
        sqlx::query_scalar("select pg_try_advisory_lock(hashtext('serve'), hashtext('sync'))")
            .fetch_one(&mut *self.connection)
            .await
            .map_err(store_fault)
    }

    // Whole, until the transaction ends.
    pub async fn take_for_transaction(&mut self) -> Result<bool, StoreFault> {
        sqlx::query_scalar("select pg_try_advisory_xact_lock(hashtext('serve'), hashtext('sync'))")
            .fetch_one(&mut *self.connection)
            .await
            .map_err(store_fault)
    }

    // Every lock of the session given up, and known to be: PostgreSQL ends a session some time after its
    // connection closed, and until then whoever asks next would be refused.
    pub async fn give_up(&mut self) -> Result<(), StoreFault> {
        sqlx::query("select pg_advisory_unlock_all()")
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }

    // Shared with the services beside this one, waiting at most LOCK_TIMEOUT for one that is starting up.
    pub async fn share(&mut self) -> Result<bool, StoreFault> {
        let lock_timeout = LOCK_TIMEOUT.as_millis().to_string();
        sqlx::query("select set_config('lock_timeout', $1, false)")
            .bind(lock_timeout)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        let shared =
            sqlx::query("select pg_advisory_lock_shared(hashtext('serve'), hashtext('sync'))")
                .execute(&mut *self.connection)
                .await;
        match shared.map_err(lock_fault) {
            Ok(_) => Ok(true),
            Err(StoreFault::Transient(TransientCause::LockTimeout(_))) => Ok(false),
            Err(fault) => Err(fault),
        }
    }

    // A whole claim made a shared one, which nothing can come between: the session holds both at once.
    pub async fn share_taken(&mut self) -> Result<(), StoreFault> {
        sqlx::query(
            "select pg_advisory_lock_shared(hashtext('serve'), hashtext('sync')),
                    pg_advisory_unlock(hashtext('serve'), hashtext('sync'))",
        )
        .execute(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        Ok(())
    }
}

// A service's share of the store, held by a session of its own from before it serves until it stops. No
// tool changes the store under it, and the `visible` flags it reads follow its own registry's rules.
pub struct ServiceClaim {
    session: PgConnection,
}

impl ServiceClaim {
    pub async fn new(store: &PgStore) -> Result<Self, ServeError> {
        let session = store.pool().acquire().await.map_err(store_fault)?.detach();

        let mut claim = Self { session };
        if let Err(refusal) = claim.take(store).await {
            let _ = claim.release().await;
            return Err(refusal);
        }
        Ok(claim)
    }

    // The store shared and its rules checked, apart from `new` so that a refusal gives the session up at
    // once. A rule on record is replaced only while nobody else serves by it.
    async fn take(&mut self, store: &PgStore) -> Result<(), ServeError> {
        let alone = PgClaims::new(&mut self.session).take().await?;
        if !alone && !PgClaims::new(&mut self.session).share().await? {
            return Err(ServeError::Maintained);
        }

        let mut transaction = self.session.begin().await.map_err(store_fault)?;
        let recorded = PgMeta::new(&mut transaction).lock_visibility().await?;
        let declared = VisibilityRules::new(store.registry());
        if declared.replaces(&recorded) && !alone {
            return Err(ServeError::OtherRulesServed);
        }

        let held_types = PgRows::new(&mut transaction, store.registry())
            .find_held_types(&declared.type_names())
            .await?;
        let stale = declared.find_stale(&recorded, &held_types);
        if !stale.is_empty() {
            return Err(ServeError::StaleVisibility(stale));
        }

        let rules = declared.over(&recorded);
        if rules != recorded {
            PgMeta::new(&mut transaction).put_visibility(&rules).await?;
        }
        transaction.commit().await.map_err(store_fault)?;

        if alone {
            PgClaims::new(&mut self.session).share_taken().await?;
        }
        Ok(())
    }

    // Whether the claim still stands: it ends with its session, and a service that lost it serves unguarded.
    // A session that does not answer within LOCK_TIMEOUT is lost: the database may have ended its end.
    pub async fn confirm(&mut self) -> Result<(), StoreFault> {
        let answered = timeout(LOCK_TIMEOUT, self.session.ping()).await;
        answered.map_err(silence_fault)?.map_err(store_fault)
    }

    // Given up once the service has stopped, so a tool may take the store at once; within LOCK_TIMEOUT.
    pub async fn release(mut self) -> Result<(), StoreFault> {
        let given_up = async {
            PgClaims::new(&mut self.session).give_up().await?;
            self.session.close().await.map_err(store_fault)
        };
        timeout(LOCK_TIMEOUT, given_up).await.map_err(silence_fault)?
    }
}
