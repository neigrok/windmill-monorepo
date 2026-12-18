use std::collections::BTreeMap;
use std::env;
use std::net::SocketAddr;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::process;

use futures_util::FutureExt;
use server::config::{Config, Variables};
use server::errors::RunError;
use server::service::Service;
use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use url::Url;

// A database beside ROADMAP_TEST_DATABASE_URL's for one test, by its URL, dropped even if the test fails.
pub async fn with_database(test_name: &str, test: impl AsyncFnOnce(&str)) {
    let maintenance = env::var("ROADMAP_TEST_DATABASE_URL")
        .expect("ROADMAP_TEST_DATABASE_URL names the database to create test databases beside");
    let name = format!("roadmap_pg_test_{test_name}_{}", process::id());
    let mut database_url = Url::parse(&maintenance).unwrap();
    database_url.set_path(&format!("/{name}"));
    let admin_options: PgConnectOptions = maintenance.parse().unwrap();
    let mut admin = PgConnection::connect_with(&admin_options).await.unwrap();

    let outcome = AssertUnwindSafe(async {
        admin.execute(AssertSqlSafe(format!("create database {name}"))).await.unwrap();
        test(database_url.as_str()).await;
    })
    .catch_unwind()
    .await;

    let drop = format!("drop database if exists {name} with (force)");
    admin.execute(AssertSqlSafe(drop)).await.unwrap();
    if let Err(panic) = outcome {
        resume_unwind(panic);
    }
}

// The service as its binary runs it, on ports of its own, over the database given.
pub struct Served {
    public: SocketAddr,
    internal: SocketAddr,
    stop: CancellationToken,
    task: JoinHandle<Result<(), RunError>>,
}

impl Served {
    // The deployment the tests serve: ports of its own, over the database given, with a platform nobody serves.
    pub fn config(database_url: &str) -> Config {
        Self::config_with_platform(database_url, "http://127.0.0.1:9")
    }

    // The deployment the tests serve, its credentials resolved by the platform at `platform_url`.
    pub fn config_with_platform(database_url: &str, platform_url: &str) -> Config {
        let variables = [
            ("ROADMAP_DATABASE_URL", database_url),
            ("ROADMAP_PUBLIC_ADDRESS", "127.0.0.1:0"),
            ("ROADMAP_INTERNAL_ADDRESS", "127.0.0.1:0"),
            ("WINDMILL_APP_URL", "https://windmill.works"),
            ("WINDMILL_API_URL", "https://api.windmill.works"),
            ("WINDMILL_ALLOWED_ORIGINS", "http://localhost:5173"),
            ("ROADMAP_PLATFORM_URL", platform_url),
            ("ROADMAP_PLATFORM_SECRET", "Big secret"),
        ];
        let variables = variables.map(|(name, value)| (name.into(), value.into()));

        Config::new(&Variables::new(BTreeMap::from(variables))).unwrap()
    }

    pub async fn new(database_url: &str) -> Self {
        Self::serve(&Self::config(database_url)).await
    }

    pub async fn serve(config: &Config) -> Self {
        let service = Service::start(config).await.unwrap();
        let public = service.public_address().unwrap();
        let internal = service.internal_address().unwrap();
        let stop = CancellationToken::new();
        let task = tokio::spawn(service.serve(stop.clone()));

        Self {
            public,
            internal,
            stop,
            task,
        }
    }

    pub fn public_url(&self, path: &str) -> String {
        format!("http://{}{path}", self.public)
    }

    pub fn internal_url(&self, path: &str) -> String {
        format!("http://{}{path}", self.internal)
    }

    pub async fn stop(self) -> Result<(), RunError> {
        self.stop.cancel();
        self.ended().await
    }

    pub async fn ended(self) -> Result<(), RunError> {
        self.task.await.unwrap()
    }
}
