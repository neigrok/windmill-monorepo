use std::env;
use std::panic::{AssertUnwindSafe, resume_unwind};

use domain::account::{Account, AccountId, Email};
use domain::arrival::{Arrival, Opening};
use domain::batch::Batch;
use domain::clock::EpochMillis;
use domain::secrets::{Digest, SignInCode, Token};
use domain::session::{SessionId, UserAgent};
use domain::sign_in::{ForkSource, SignInMail};
use futures_util::FutureExt;
use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};
use storage::database::Database;
use storage::errors::{OptimisticLockingError, SaveError};
use url::Url;
use uuid::Uuid;

// A database of its own beside the one ACCOUNTS_TEST_DATABASE_URL names, with the deployed schema, dropped even if the test fails.
pub async fn with_accounts(test: impl AsyncFnOnce(Database, PgConnection)) {
    let maintenance = env::var("ACCOUNTS_TEST_DATABASE_URL").unwrap();
    let name = format!("accounts_test_{}", Uuid::new_v4().simple());
    let mut admin = PgConnection::connect(&maintenance).await.unwrap();
    admin.execute(AssertSqlSafe(format!("create database {name}"))).await.unwrap();

    let mut url = Url::parse(&maintenance).unwrap();
    url.set_path(&name);
    let outcome = AssertUnwindSafe(async {
        let mut connection = PgConnection::connect(url.as_str()).await.unwrap();
        let schema = include_str!("../../../../../../backend/db/schema.sql");
        connection.execute(AssertSqlSafe(schema)).await.unwrap();

        let options: PgConnectOptions = url.as_str().parse().unwrap();
        let database = Database::open(options, 4).await.unwrap();
        database.migrate().await.unwrap();
        test(database, connection).await;
    })
    .catch_unwind()
    .await;

    admin.execute(AssertSqlSafe(format!("drop database {name} with (force)"))).await.unwrap();
    if let Err(panic) = outcome {
        resume_unwind(panic);
    }
}

pub fn john() -> Email {
    Email::parse("john.doe@example.com").unwrap()
}

pub fn arrival(token: &str, fork_source: Option<&str>) -> Arrival {
    Arrival {
        email: john(),
        fork_source: fork_source.and_then(ForkSource::parse),
        user_agent: UserAgent::new("Phone".to_owned()),
        new_account: AccountId::new(Uuid::new_v4()),
        session: SessionId::new(Uuid::new_v4()),
        token: Token::new(token.to_owned()),
    }
}

pub fn signed_in(arrival: Arrival, found: Option<Account>, now: EpochMillis) -> (Account, Batch) {
    let Opening::SignedIn { account, batch } = arrival.open(found, now) else {
        panic!("the arrival signs in");
    };
    (account, batch)
}

pub async fn mailed(database: &Database, link: &str, code: &str, now: EpochMillis) -> SignInMail {
    let mailbox = database.sign_in_mails().find_mailbox(&john()).await.unwrap();
    let code = SignInCode::parse(code).unwrap();
    mailbox.next_mail(Digest::new(link), &code, None, now).unwrap()
}

pub fn moved(table: &'static str) -> Result<(), SaveError> {
    Err(SaveError::Moved(OptimisticLockingError::new(table)))
}
