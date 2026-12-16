#![allow(dead_code)]

pub mod capture;

use ai_providers::{Anthropic, CarryKey, LiveClient, LiveConfig, Secret};
use ai_server::{Service, config::Config, policy::Policy};
use ai_storage::{Ledger, LockClaim};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};

pub const NOW: i64 = 1_800_000_000_000;
pub const TIERS: &str = include_str!("../../../../config/tiers.toml");
pub const PRICES: &str = include_str!("../../../../config/prices.toml");

pub struct Database {
    pub name: String,
    pub url: String,
    pub admin: sqlx::PgPool,
}

impl Database {
    pub async fn new() -> Self {
        let source = std::env::var("AI_TEST_DATABASE_URL")
            .expect("server tests require a disposable PostgreSQL in AI_TEST_DATABASE_URL");
        let admin = sqlx::PgPool::connect(&source).await.unwrap();
        let name = format!("ai_test_{}", uuid::Uuid::new_v4().simple());
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&admin)
            .await
            .unwrap();
        let mut url = url::Url::parse(&source).unwrap();
        url.set_path(&name);
        Self {
            name,
            url: url.to_string(),
            admin,
        }
    }

    pub fn config(&self) -> Arc<Config> {
        let variables = HashMap::from([
            ("AI_ENVIRONMENT", "development".to_owned()),
            ("AI_DATABASE_URL", self.url.clone()),
            (
                "AI_PASS_KEYS",
                r#"{"test-rfc8032":"11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"}"#.to_owned(),
            ),
            ("AI_CARRY_KEY", URL_SAFE_NO_PAD.encode([42; 32])),
            ("AI_FUNDING_SECRET", "f".repeat(32)),
            ("AI_OPERATOR_SECRET", "o".repeat(32)),
        ]);
        Arc::new(Config::from_environment(|key| variables.get(key).cloned()).unwrap())
    }

    pub async fn ledger(&self, policy: &Policy) -> Ledger {
        let ledger = Ledger::connect(&self.url, policy.tiers.clone(), policy.prices.clone())
            .await
            .unwrap();
        assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
        ledger
    }

    pub async fn service(
        &self,
        policy: Policy,
        text: Option<Arc<Anthropic>>,
        live: Option<Arc<LiveClient>>,
    ) -> Service {
        Service::new(
            self.config(),
            self.ledger(&policy).await,
            Arc::new(policy),
            text,
            live,
            Arc::new(|| NOW),
        )
    }

    pub async fn finish(self) {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "ALTER DATABASE {} ALLOW_CONNECTIONS false",
            self.name
        )))
        .execute(&self.admin)
        .await
        .unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {} WITH (FORCE)",
            self.name
        )))
        .execute(&self.admin)
        .await
        .unwrap();
        self.admin.close().await;
    }
}

pub fn policy() -> Policy {
    Policy::parse(TIERS, PRICES).unwrap()
}

pub fn anthropic(url: &str, key: &str) -> Arc<Anthropic> {
    Arc::new(Anthropic::new(url, Secret::new(key.to_owned()), CarryKey::new([42; 32])).unwrap())
}

pub fn live_client(url: String, key: &str) -> Arc<LiveClient> {
    Arc::new(
        LiveClient::new(LiveConfig {
            url,
            key: Secret::new(key.to_owned()),
            model: "gpt-live-transcribe".to_owned(),
            delay: "low".to_owned(),
        })
        .unwrap(),
    )
}

pub fn sign(claims: Value) -> String {
    sign_encoded(&URL_SAFE_NO_PAD.encode(claims.to_string()), "test-rfc8032")
}

pub fn sign_encoded(payload: &str, kid: &str) -> String {
    let seed = URL_SAFE_NO_PAD
        .decode("nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A")
        .unwrap();
    let key = SigningKey::from_bytes(&seed.try_into().unwrap());
    let signed = format!("wm-pass.v1.{kid}.{payload}");
    format!(
        "{signed}.{}",
        URL_SAFE_NO_PAD.encode(key.sign(signed.as_bytes()).to_bytes())
    )
}

pub fn fixtures() -> Value {
    serde_json::from_str(include_str!(
        "../../../../../../packages/api-contract/ai/wire/fixtures.json"
    ))
    .unwrap()
}
