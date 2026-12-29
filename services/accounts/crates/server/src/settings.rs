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
use url::Url;
use vendors::apple::{AppleConfig, AppleKey};
use vendors::google::GoogleConfig;
use vendors::resend::ResendConfig;
use vendors::seal::Seal;

use crate::cookies::{CookieScopes, Cookies, DomainRefused};

// All the service is told by its environment, read once as it starts.
pub struct Settings {
    pub address: ListenAddress,
    pub database: PgConnectOptions,
    pub origins: AllowedOrigins,
    pub cookies: Cookies,
    pub mail: ResendConfig,
    pub reviewer: Option<Reviewer>,
    pub apple: Option<AppleConfig>,
    pub serves_apple_tokens: bool,
    pub google: Option<GoogleConfig>,
    pub api_url: Url,
    pub telemetry: TelemetryConfig,
}

impl Settings {
    const ANY_HOST: &str = "0.0.0.0";
    const PORT: &str = "8080";
    const RESEND: &str = "https://api.resend.com";
    const APPLE: &str = "https://appleid.apple.com";
    const GOOGLE: &str = "https://oauth2.googleapis.com";
    const GOOGLE_KEYS: &str = "https://www.googleapis.com";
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
        let cookies = Cookies::new(scopes, app_origin.starts_with("https://"));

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
            apple: Self::apple(variables)?,
            serves_apple_tokens: variables.optional("APPLE_NATIVE_ENABLED")? == Some("1"),
            google: Self::google(variables)?,
            api_url: variables.service_url("WINDMILL_API_URL")?,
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

    // No Apple without the app's id. A key is whole or it is refused, so that none is half set and off without a word.
    fn apple(variables: &Variables) -> Result<Option<AppleConfig>, SettingsError> {
        let team_id = variables.optional("APPLE_TEAM_ID")?;
        let key_id = variables.optional("APPLE_KEY_ID")?;
        let pem = variables.optional("APPLE_PRIVATE_KEY")?;
        let key = match (team_id, key_id, pem) {
            (None, None, None) => None,
            (Some(team_id), Some(key_id), Some(pem)) => {
                if !AppleKey::is_identifier(team_id) {
                    return Err(SettingsError::AppleIdentifier("APPLE_TEAM_ID"));
                }
                if !AppleKey::is_identifier(key_id) {
                    return Err(SettingsError::AppleIdentifier("APPLE_KEY_ID"));
                }
                Some(AppleKey::new(team_id, key_id, pem).ok_or(SettingsError::ApplePrivateKey)?)
            }
            (_, _, _) => return Err(SettingsError::AppleKeyParts),
        };

        let seal = match variables.optional("APPLE_TOKEN_SEAL_KEY")? {
            Some(seal_key) => Some(Seal::new(seal_key).ok_or(SettingsError::AppleSealKey)?),
            None => None,
        };

        let base_url = variables.optional("APPLE_BASE_URL")?.unwrap_or(Self::APPLE);
        let base_url = Variables::parsed_service_url("APPLE_BASE_URL", base_url)?;
        Ok(
            variables.optional("APPLE_CLIENT_ID")?.map(|client_id| AppleConfig {
                base_url,
                client_id: client_id.to_owned(),
                key,
                seal,
            }),
        )
    }

    fn google(variables: &Variables) -> Result<Option<GoogleConfig>, SettingsError> {
        let client_id = variables.optional("GOOGLE_CLIENT_ID")?;
        let client_secret = variables.optional("GOOGLE_CLIENT_SECRET")?;
        let (Some(client_id), Some(client_secret)) = (client_id, client_secret) else {
            return Ok(None);
        };

        let base_url = variables.optional("GOOGLE_BASE_URL")?.unwrap_or(Self::GOOGLE);
        let keys_url = variables.optional("GOOGLE_KEYS_BASE_URL")?.unwrap_or(Self::GOOGLE_KEYS);
        let mut callback = variables.service_url("WINDMILL_API_URL")?;
        callback.set_path("/v1/auth/google/callback");
        Ok(Some(GoogleConfig {
            base_url: Variables::parsed_service_url("GOOGLE_BASE_URL", base_url)?,
            keys_url: Variables::parsed_service_url("GOOGLE_KEYS_BASE_URL", keys_url)?,
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
            redirect_uri: callback.into(),
        }))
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
    AppleKeyParts,
    AppleIdentifier(&'static str),
    ApplePrivateKey,
    AppleSealKey,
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
            Self::AppleKeyParts => formatter.write_str(
                "APPLE_TEAM_ID, APPLE_KEY_ID and APPLE_PRIVATE_KEY are set together or not at all",
            ),
            Self::AppleIdentifier(variable) => {
                write!(formatter, "{variable} must be ten capital letters and digits")
            }
            Self::ApplePrivateKey => formatter
                .write_str("APPLE_PRIVATE_KEY must be the .p8 of the Sign in with Apple key"),
            Self::AppleSealKey => formatter
                .write_str("APPLE_TOKEN_SEAL_KEY must be 32 bytes as unpadded base64url"),
        }
    }
}

impl Error for SettingsError {}
