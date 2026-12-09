use analytics_domain::{
    BackgroundHour, Budget, Cause, Fuse, NanoUsd, Period, Pool, Provider, Sample, SharedLedger,
    UnixMillis,
};
use reqwest::header::{AUTHORIZATION, HeaderValue};
use reqwest::{Client, Url};
use serde::Deserialize;
use std::fmt;
use std::time::Duration;

const BUDGETS: &str = "/internal/v1/budgets";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
// Every period's budgets add two rows a day, about 110 KB a year; past this the answer is refused as decode.
const MAX_BODY: usize = 4 * 1024 * 1024;

// Opens the AI service's budgets door alone (spec §3.1). Neither Debug nor Display, so it can never be printed.
pub struct ReaderSecret(String);

impl ReaderSecret {
    pub fn new(value: String) -> Self {
        Self(value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupFailure {
    Url,
    Secret,
    Tls,
}

impl fmt::Display for SetupFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Url => formatter.write_str("url"),
            Self::Secret => formatter.write_str("secret"),
            Self::Tls => formatter.write_str("tls"),
        }
    }
}

impl std::error::Error for SetupFailure {}

// The AI service's budgets door on its internal listener, read with the reader secret as a bearer.
pub struct AiSource {
    http: Client,
    budgets: Url,
    authorization: HeaderValue,
}

impl AiSource {
    // `internal` is the listener's origin, such as `http://ai:8085`; the secret has the form the AI deploy accepts.
    pub fn new(internal: &str, secret: ReaderSecret) -> Result<Self, SetupFailure> {
        let origin = Url::parse(internal).map_err(|_| SetupFailure::Url)?;
        let bare = origin.username().is_empty()
            && origin.password().is_none()
            && origin.path() == "/"
            && origin.query().is_none()
            && origin.fragment().is_none();
        if !matches!(origin.scheme(), "http" | "https") || !bare {
            return Err(SetupFailure::Url);
        }
        let ReaderSecret(secret) = secret;
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
        if !(32..=256).contains(&secret.len()) || !secret.bytes().all(plain) {
            return Err(SetupFailure::Secret);
        }
        let mut authorization =
            HeaderValue::from_str(&format!("Bearer {secret}")).map_err(|_| SetupFailure::Secret)?;
        authorization.set_sensitive(true);
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .referer(false)
            .connect_timeout(REQUEST_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|_| SetupFailure::Tls)?;
        Ok(Self {
            http,
            budgets: origin.join(BUDGETS).map_err(|_| SetupFailure::Url)?,
            authorization,
        })
    }

    // One reading of the door at `at`: its samples, or the one cause it failed.
    pub async fn read(&self, at: UnixMillis) -> Result<Vec<Sample>, Cause> {
        // The client parses the body itself, so reqwest's errors, a body cut short among them, are the transport's.
        let transport = |error: reqwest::Error| {
            if error.without_url().is_timeout() {
                return Cause::Timeout;
            }
            Cause::Connect
        };
        let mut response = self
            .http
            .get(self.budgets.clone())
            .header(AUTHORIZATION, self.authorization.clone())
            .send()
            .await
            .map_err(transport)?;
        let status = response.status();
        if !status.is_success() {
            return Err(Cause::Status(status.as_u16()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport)? {
            if body.len() + chunk.len() > MAX_BODY {
                return Err(Cause::Decode);
            }
            body.extend_from_slice(&chunk);
        }
        let answer: SharedLedgerResponse =
            serde_json::from_slice(&body).map_err(|_| Cause::Decode)?;
        answer.ledger().ok_or(Cause::Decode)?.samples(at)
    }
}

// The door's answer as the AI service writes it: the `shared` example in packages/api-contract/ai/wire/fixtures.json.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedLedgerResponse {
    budgets: Vec<BudgetResponse>,
    fuses: Vec<FuseResponse>,
    background_hour: BackgroundHourResponse,
}

#[derive(Deserialize)]
struct BudgetResponse {
    kind: String,
    period: PeriodResponse,
    limit: String,
    spent: String,
    held: String,
}

#[derive(Deserialize)]
struct PeriodResponse {
    start: i64,
    end: i64,
}

#[derive(Deserialize)]
struct FuseResponse {
    provider: String,
    spent: String,
    paused: bool,
}

#[derive(Deserialize)]
struct BackgroundHourResponse {
    spent: String,
    held: String,
}

impl SharedLedgerResponse {
    // None when a budget's kind or a fuse's provider is not one the service knows, or an amount is not exact money.
    fn ledger(self) -> Option<SharedLedger> {
        let budgets = self
            .budgets
            .into_iter()
            .map(|budget| {
                Some(Budget {
                    pool: Pool::parse(&budget.kind)?,
                    period: Period {
                        start: UnixMillis(budget.period.start),
                        end: UnixMillis(budget.period.end),
                    },
                    limit: NanoUsd::parse(&budget.limit)?,
                    spent: NanoUsd::parse(&budget.spent)?,
                    held: NanoUsd::parse(&budget.held)?,
                })
            })
            .collect::<Option<_>>()?;
        let fuses = self
            .fuses
            .into_iter()
            .map(|fuse| {
                Some(Fuse {
                    provider: Provider::parse(&fuse.provider)?,
                    spent: NanoUsd::parse(&fuse.spent)?,
                    paused: fuse.paused,
                })
            })
            .collect::<Option<_>>()?;
        Some(SharedLedger {
            budgets,
            fuses,
            background_hour: BackgroundHour {
                spent: NanoUsd::parse(&self.background_hour.spent)?,
                held: NanoUsd::parse(&self.background_hour.held)?,
            },
        })
    }
}
