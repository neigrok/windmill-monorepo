use std::error::Error;
use std::fmt;
use std::str::FromStr;

use domain::account::{Email, Owners};
use domain::secrets::SignInCode;
use domain::sign_in::Reviewer;
use service_process::environment::{ListenAddress, VariableError, Variables};
use service_process::telemetry::TelemetryConfig;
use service_web::cors::AllowedOrigins;
use sqlx::postgres::PgConnectOptions;
use vendors::resend::ResendConfig;

use crate::cookies::{CookieScopes, DomainRefused, SessionCookies};

// All the service is told by its environment, read once as it starts.
pub struct Settings {
    pub address: ListenAddress,
    pub database: PgConnectOptions,
    pub origins: AllowedOrigins,
    pub cookies: SessionCookies,
    pub mail: ResendConfig,
    pub reviewer: Option<Reviewer>,
    pub telemetry: TelemetryConfig,
}

impl Settings {
    const ANY_HOST: &str = "0.0.0.0";
    const PORT: &str = "8080";
    const RESEND: &str = "https://api.resend.com";
    const SENDER: &str = "Windmill <login@windmill.works>";

    pub fn new(variables: &Variables) -> Result<Self, SettingsError> {
        let host = variables.optional("WINDMILL_HOST")?.unwrap_or(Self::ANY_HOST);
        let port = variables.optional("PORT")?.unwrap_or(Self::PORT);
        let address = ListenAddress::new(&format!("{host}:{port}"));
        let address = address.ok_or(SettingsError::Address)?;

        let database = PgConnectOptions::from_str(variables.required("DATABASE_URL")?);
        let database = database.map_err(|_| SettingsError::DatabaseUrl)?;

        let origins = AllowedOrigins::new(variables)?;
        let app_origin = origins.app().as_str().to_owned();

        let live = variables.optional("WINDMILL_COOKIE_DOMAIN")?.unwrap_or_default();
        let retired = variables.optional("WINDMILL_COOKIE_RETIRED_DOMAINS")?.unwrap_or_default();
        let scopes = CookieScopes::new(live, retired)?;
        let cookies = SessionCookies::new(scopes, app_origin.starts_with("https://"));

        let base_url = variables.optional("RESEND_BASE_URL")?.unwrap_or(Self::RESEND);
        let mail = ResendConfig {
            base_url: Variables::parsed_service_url("RESEND_BASE_URL", base_url)?,
            key: variables.optional("RESEND_API_KEY")?.map(str::to_owned),
            from: variables.optional("RESEND_FROM")?.unwrap_or(Self::SENDER).to_owned(),
            app_origin,
        };

        Ok(Self {
            address,
            database,
            origins,
            cookies,
            mail,
            reviewer: Self::reviewer(variables)?,
            telemetry: TelemetryConfig::new(variables)?,
        })
    }

    // A code that never changes opens no account that matters, so an owner's address is refused.
    fn reviewer(variables: &Variables) -> Result<Option<Reviewer>, SettingsError> {
        let email = variables.optional("WINDMILL_REVIEWER_EMAIL")?;
        let code = variables.optional("WINDMILL_REVIEWER_CODE")?;
        let (email, code) = match (email, code) {
            (None, None) => return Ok(None),
            (Some(email), Some(code)) => (Email::parse(email), SignInCode::parse(code)),
            (Some(_), None) | (None, Some(_)) => return Err(SettingsError::Reviewer),
        };
        let (Some(email), Some(code)) = (email, code) else {
            return Err(SettingsError::Reviewer);
        };

        let owners = Owners::new(variables.optional("WINDMILL_OWNER_EMAILS")?.unwrap_or_default());
        if owners.contains(&email) {
            return Err(SettingsError::Reviewer);
        }
        Ok(Some(Reviewer::new(email, code)))
    }
}

// What of its environment the service cannot start by. No value is repeated but a cookie's Domain: some are secrets.
#[derive(Debug)]
pub enum SettingsError {
    Variable(VariableError),
    Address,
    DatabaseUrl,
    CookieDomain(DomainRefused),
    Reviewer,
}

impl From<VariableError> for SettingsError {
    fn from(error: VariableError) -> Self {
        Self::Variable(error)
    }
}

impl From<DomainRefused> for SettingsError {
    fn from(refused: DomainRefused) -> Self {
        Self::CookieDomain(refused)
    }
}

impl fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Variable(error) => write!(formatter, "{error}"),
            Self::Address => formatter.write_str("WINDMILL_HOST and PORT are not a host and a port"),
            Self::DatabaseUrl => formatter.write_str("DATABASE_URL is not a PostgreSQL URL"),
            Self::CookieDomain(refused) => write!(
                formatter,
                "WINDMILL_COOKIE_DOMAIN or WINDMILL_COOKIE_RETIRED_DOMAINS: {refused}"
            ),
            Self::Reviewer => formatter.write_str(
                "WINDMILL_REVIEWER_EMAIL must be an address no owner holds and WINDMILL_REVIEWER_CODE its six \
                 digits, both set or neither",
            ),
        }
    }
}

impl Error for SettingsError {}
