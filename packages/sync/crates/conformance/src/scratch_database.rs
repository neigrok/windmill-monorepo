use std::env;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::process;

use futures_util::FutureExt;
use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};

use crate::errors::ScratchError;

// An empty database of one test's or one scenario's beside the one a variable names, there until it is dropped.
pub struct ScratchDatabase {
    maintenance: PgConnectOptions,
    name: String,
}

impl ScratchDatabase {
    // The variable of the library's own tests; a product's tests name one of theirs.
    pub const VARIABLE: &str = "SYNC_TEST_DATABASE_URL";

    // Named after `name` and this process, so two runs at once never share one.
    pub async fn new(variable: &'static str, name: &str) -> Result<Self, ScratchError> {
        let Ok(url) = env::var(variable) else {
            return Err(ScratchError::Unset(variable));
        };
        let maintenance: PgConnectOptions =
            url.parse().map_err(|error| ScratchError::Unparsed { variable, error })?;

        let name = format!("{}_{}", name.replace('-', "_"), process::id());
        let created = async {
            let mut admin = PgConnection::connect_with(&maintenance).await?;
            admin.execute(AssertSqlSafe(format!("create database {name}"))).await
        };

        match created.await {
            Ok(_) => Ok(Self { maintenance, name }),
            Err(error) => Err(ScratchError::Uncreated {
                database: name,
                error,
            }),
        }
    }

    pub fn options(&self) -> PgConnectOptions {
        self.maintenance.clone().database(&self.name)
    }

    // What a test makes of the database, which is dropped whether the test passes or panics; its panic goes on after.
    pub async fn lend<T>(
        self,
        test: impl AsyncFnOnce(&PgConnectOptions) -> T,
    ) -> Result<T, ScratchError> {
        let options = self.options();
        // Called within the block, so a test that panics before it gives its future is caught too.
        let outcome = AssertUnwindSafe(async { test(&options).await }).catch_unwind().await;

        match outcome {
            Ok(tested) => self.drop().await.map(|()| tested),
            Err(panic) => resume_unwind(self.drop_after(panic).await),
        }
    }

    // Gone, with every session still on it.
    pub async fn drop(self) -> Result<(), ScratchError> {
        let dropped = async {
            let mut admin = PgConnection::connect_with(&self.maintenance).await?;
            let drop = format!("drop database if exists {} with (force)", self.name);
            admin.execute(AssertSqlSafe(drop)).await
        };

        match dropped.await {
            Ok(_) => Ok(()),
            Err(error) => Err(ScratchError::Undropped {
                database: self.name,
                error,
            }),
        }
    }

    // Gone after what used it failed: that failure stays the cause, and a database left behind is told on stderr.
    pub async fn drop_after<E>(self, failure: E) -> E {
        if let Err(undropped) = self.drop().await {
            eprintln!("{undropped}");
        }
        failure
    }
}

#[cfg(test)]
mod tests {
    use std::future::Ready;

    use sqlx::PgPool;

    use super::*;

    #[tokio::test]
    #[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
    async fn a_lent_database_is_gone_once_its_test_has_passed_or_panicked() {
        let passed =
            ScratchDatabase::new(ScratchDatabase::VARIABLE, "sync_pg_test_lent_passed").await;
        let passed = passed.unwrap();
        let panicked =
            ScratchDatabase::new(ScratchDatabase::VARIABLE, "sync_pg_test_lent_panicked").await;
        let panicked = panicked.unwrap();
        let unstarted =
            ScratchDatabase::new(ScratchDatabase::VARIABLE, "sync_pg_test_lent_unstarted").await;
        let unstarted = unstarted.unwrap();
        let admin = PgPool::connect_with(passed.maintenance.clone()).await.unwrap();
        let names = [&passed, &panicked, &unstarted].map(|database| database.name.clone());

        let current = async |options: &PgConnectOptions| -> String {
            let mut session = PgConnection::connect_with(options).await.unwrap();
            sqlx::query_scalar("select current_database()").fetch_one(&mut session).await.unwrap()
        };
        let tested = passed.lend(current).await.unwrap();
        let panic = AssertUnwindSafe(panicked.lend(async |options| -> () {
            let connected = current(options).await;
            panic!("the test over {connected} failed");
        }));
        let panic = panic.catch_unwind().await.err().unwrap();
        let early = AssertUnwindSafe(unstarted.lend(|_: &PgConnectOptions| -> Ready<()> {
            panic!("the test failed before it gave its future");
        }));
        let early = early.catch_unwind().await.err().unwrap();

        let left: Vec<String> =
            sqlx::query_scalar("select datname::text from pg_database where datname = any($1)")
                .bind(names.as_slice())
                .fetch_all(&admin)
                .await
                .unwrap();
        assert_eq!(tested, names[0]);
        assert_eq!(
            panic.downcast_ref::<String>(),
            Some(&format!("the test over {} failed", names[1]))
        );
        assert_eq!(
            early.downcast_ref::<&str>(),
            Some(&"the test failed before it gave its future")
        );
        assert_eq!(left, Vec::<String>::new());
    }

    #[tokio::test]
    #[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
    async fn a_database_that_is_not_created_is_named_with_the_servers_reason() {
        let first =
            ScratchDatabase::new(ScratchDatabase::VARIABLE, "sync_pg_test_lent_twice").await;
        let first = first.unwrap();
        let name = first.name.clone();

        let second =
            ScratchDatabase::new(ScratchDatabase::VARIABLE, "sync_pg_test_lent_twice").await;
        first.drop().await.unwrap();

        // The text ends with a line of the server's source, which its version decides.
        let told = second.err().unwrap().to_string();
        let (told, _) = told.rsplit_once(" at line ").unwrap();
        assert_eq!(
            told,
            format!(
                "the scratch database {name} was not created: error returned from database: database \"{name}\" already exists"
            )
        );
    }

    #[tokio::test]
    async fn a_database_left_behind_is_named_and_the_panic_of_its_test_still_goes_on() {
        let left_behind = || ScratchDatabase {
            maintenance: PgConnectOptions::new_without_pgpass().socket("/no-such-directory"),
            name: "big_task_1000".to_owned(),
        };

        let passed = left_behind().lend(async |_| ()).await;
        let panic = AssertUnwindSafe(left_behind().lend(async |_| -> () {
            panic!("the test failed");
        }));
        let panic = panic.catch_unwind().await.err().unwrap();

        assert_eq!(
            passed.map_err(|error| error.to_string()),
            Err("the scratch database big_task_1000 was not dropped: error communicating with database: No such file or directory (os error 2)".to_owned())
        );
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"the test failed"));
    }
}
