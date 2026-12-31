use std::error::Error;
use std::fmt;
use std::str::FromStr;

use domain::account::{Email, Owners};
use domain::ai_pass::ServedUses;
use domain::membership::PaidLine;
use domain::owed::ProductService;
use domain::retention::RetentionWindows;
use domain::secrets::SignInCode;
use domain::sign_in::Reviewer;
use service_process::environment::{ListenAddress, VariableError, Variables};
use service_process::telemetry::TelemetryConfig;
use service_web::cors::AllowedOrigins;
use service_web::secret::Secret;
use sqlx::postgres::PgConnectOptions;
use url::Url;
use vendors::amplitude::AmplitudeAccess;
use vendors::apple::{AppleBrowser, AppleConfig, AppleKey};
use vendors::google::GoogleConfig;
use vendors::network_key::NetworkKey;
use vendors::pass_signer::{PassEnvironment, PassSigner};
use vendors::resend::ResendConfig;
use vendors::restore_keys::RestoreKeys;
use vendors::seal::Seal;
use vendors::service_client::ServiceAddress;

use crate::ai_access::{PassSettings, SignedOutSettings};
use crate::cookies::{CookieScopes, Cookies, DomainRefused};
use crate::internal::askers::Askers;
use crate::windmill_one::WindmillOneAddresses;

// All the service is told by its environment, read once as it starts.
pub struct Settings {
    pub address: ListenAddress,
    pub internal_address: ListenAddress,
    pub askers: Askers,
    pub products: Vec<(ProductService, ServiceAddress)>,
    pub owners: Owners,
    pub database: PgConnectOptions,
    pub origins: AllowedOrigins,
    pub cookies: Cookies,
    pub mail: ResendConfig,
    pub reviewer: Option<Reviewer>,
    pub apple: Option<AppleConfig>,
    pub serves_apple_tokens: bool,
    pub google: Option<GoogleConfig>,
    pub restore_keys: Option<RestoreKeys>,
    pub api_url: Url,
    pub telemetry: TelemetryConfig,
    pub retention: RetentionWindows,
    // None where no AI service takes our passes.
    pub passes: Option<PassSettings>,
    // None where nobody asks an AI service signed out.
    pub signed_out: Option<SignedOutSettings>,
    pub analytics: Option<AmplitudeAccess>,
    pub paid_line: PaidLine,
    // None where Windmill One is neither sold nor funded.
    pub windmill_one: Option<WindmillOneAddresses>,
}

impl Settings {
    const ANY_HOST: &str = "0.0.0.0";
    const PORT: &str = "8080";
    const INTERNAL_ADDRESS: &str = "127.0.0.1:8081";
    const RESEND: &str = "https://api.resend.com";
    const AMPLITUDE: &str = "api2.amplitude.com";
    const APPLE: &str = "https://appleid.apple.com";
    const GOOGLE: &str = "https://oauth2.googleapis.com";
    const GOOGLE_KEYS: &str = "https://www.googleapis.com";
    const SENDER: &str = "Windmill <login@windmill.works>";

    pub fn new(variables: &Variables) -> Result<Self, SettingsError> {
        let host = variables.optional("WINDMILL_HOST")?.unwrap_or(Self::ANY_HOST);
        let port = variables.optional("PORT")?.unwrap_or(Self::PORT);
        let address = ListenAddress::new(&format!("{host}:{port}"));
        let address = address.ok_or(SettingsError::Address)?;

        let internal = variables.optional("WINDMILL_INTERNAL_ADDRESS")?;
        let internal = ListenAddress::new(internal.unwrap_or(Self::INTERNAL_ADDRESS));
        let internal_address = internal.ok_or(SettingsError::InternalAddress)?;

        Self::check_secrets(variables)?;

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
            internal_address,
            askers: Self::askers(variables)?,
            products: Self::products(variables)?,
            owners: Owners::new(variables.optional("WINDMILL_OWNER_EMAILS")?.unwrap_or_default()),
            database,
            origins,
            cookies,
            mail,
            reviewer: Self::reviewer(variables)?,
            apple: Self::apple(variables)?,
            serves_apple_tokens: variables.optional("APPLE_NATIVE_ENABLED")? == Some("1"),
            google: Self::google(variables)?,
            restore_keys: Self::restore_keys(variables)?,
            api_url: variables.service_url("WINDMILL_API_URL")?,
            telemetry: TelemetryConfig::new(variables)?,
            retention: Self::retention(variables)?,
            passes: Self::passes(variables)?,
            signed_out: Self::signed_out(variables)?,
            analytics: Self::analytics(variables)?,
            paid_line: Self::paid_line(variables)?,
            windmill_one: Self::windmill_one(variables)?,
        })
    }

    // Where each product service is told what it is owed, and the secret it knows us by.
    fn products(
        variables: &Variables,
    ) -> Result<Vec<(ProductService, ServiceAddress)>, SettingsError> {
        let mut products = Vec::new();
        for service in ProductService::ALL {
            let prefix = service.name().to_ascii_uppercase();
            let address = ServiceAddress {
                base_url: variables.service_url(&format!("{prefix}_INTERNAL_URL"))?,
                secret: variables.required(&format!("{prefix}_INTERNAL_SECRET"))?.to_owned(),
            };
            products.push((service, address));
        }
        Ok(products)
    }

    fn askers(variables: &Variables) -> Result<Askers, SettingsError> {
        let mut secrets = Vec::new();
        for service in ProductService::ALL {
            let prefix = service.name().to_ascii_uppercase();
            let secret = variables.required(&format!("{prefix}_PLATFORM_SECRET"))?;
            secrets.push((service, Secret::new(secret)));
        }
        Ok(Askers::new(secrets))
    }

    // Each door opens to a secret of its own: one that two of them shared would open one service's to another.
    fn check_secrets(variables: &Variables) -> Result<(), SettingsError> {
        let mut known: Vec<&str> = Vec::new();
        for service in ProductService::ALL {
            for side in ["INTERNAL", "PLATFORM"] {
                let variable = format!("{}_{side}_SECRET", service.name().to_ascii_uppercase());
                let secret = variables.required(&variable)?;
                let is_whole = secret.bytes().all(|byte| byte.is_ascii_graphic());
                if !is_whole || known.contains(&secret) {
                    return Err(SettingsError::ServiceSecret(variable));
                }
                known.push(secret);
            }
        }
        Ok(())
    }

    // A site served over TLS is the one people use, so its passes are for production.
    fn passes(variables: &Variables) -> Result<Option<PassSettings>, SettingsError> {
        let Some(seed) = variables.optional("AI_PASS_PRIVATE_SEED")? else {
            return Ok(None);
        };
        let is_live = variables.required("WINDMILL_APP_URL")?.starts_with("https://");
        let environment = match variables.optional("AI_PASS_ENVIRONMENT")? {
            Some(name) => PassEnvironment::parse(name),
            None if is_live => Some(PassEnvironment::Production),
            None => Some(PassEnvironment::Development),
        };
        let environment = environment
            .filter(|environment| !is_live || *environment == PassEnvironment::Production)
            .ok_or(SettingsError::AiPass("AI_PASS_ENVIRONMENT"))?;

        let signer = PassSigner::new(seed, variables.required("AI_PASS_KID")?, environment);
        let uses = serde_json::from_str(variables.required("AI_PASS_MIN_VERSIONS")?).ok();
        Ok(Some(PassSettings {
            signer: signer.ok_or(SettingsError::AiPass("AI_PASS_PRIVATE_SEED or AI_PASS_KID"))?,
            uses: uses
                .and_then(ServedUses::new)
                .ok_or(SettingsError::AiPass("AI_PASS_MIN_VERSIONS"))?,
        }))
    }

    fn signed_out(variables: &Variables) -> Result<Option<SignedOutSettings>, SettingsError> {
        let mode = "AI_INSTALLATIONS_ENABLED";
        match variables.optional(mode)? {
            None | Some("false" | "0") => return Ok(None),
            Some("true" | "1") => {}
            Some(_) => return Err(SettingsError::Installations(mode)),
        }
        let limit = |variable: &'static str, most: i32, default: i32| {
            let limit = match variables.optional(variable)? {
                Some(limit) => limit.parse().ok(),
                None => Some(default),
            };
            let limit = limit.filter(|limit| (1..=most).contains(limit));
            limit.ok_or(SettingsError::Installations(variable))
        };

        let key = "AI_INSTALLATION_IP_HMAC_KEY";
        let networks = NetworkKey::new(variables.required(key)?);
        Ok(Some(SignedOutSettings {
            networks: networks.ok_or(SettingsError::Installations(key))?,
            installations_a_day: limit("AI_INSTALLATION_ISSUES_PER_DAY", 1_000, 10)?,
            passes_an_hour: limit("AI_INSTALLATION_GENERATIONS_PER_HOUR", 10_000, 30)?,
        }))
    }

    // The host may be named without a scheme, which is then HTTPS.
    fn analytics(variables: &Variables) -> Result<Option<AmplitudeAccess>, SettingsError> {
        let Some(api_key) = variables.optional("AMPLITUDE_API_KEY")? else {
            return Ok(None);
        };
        let host = variables.optional("AMPLITUDE_HOST")?.unwrap_or(Self::AMPLITUDE);
        let base_url = if host.contains("://") {
            host.to_owned()
        } else {
            format!("https://{host}")
        };

        Ok(Some(AmplitudeAccess {
            base_url: Variables::parsed_service_url("AMPLITUDE_HOST", &base_url)?,
            api_key: api_key.to_owned(),
        }))
    }

    fn paid_line(variables: &Variables) -> Result<PaidLine, SettingsError> {
        let listed = variables.optional("SUBSCRIPTIONS_PURCHASABLE_STORES")?;
        PaidLine::parse(listed.unwrap_or_default()).ok_or(SettingsError::PaidLine)
    }

    // All four or none: a purchase that is heard of and never funded would be a month paid for and not given.
    fn windmill_one(variables: &Variables) -> Result<Option<WindmillOneAddresses>, SettingsError> {
        let names = [
            "SUBSCRIPTIONS_INTERNAL_URL",
            "SUBSCRIPTIONS_INTERNAL_TOKEN",
            "AI_INTERNAL_URL",
            "AI_FUNDING_SECRET",
        ];
        let mut missing = Vec::new();
        for name in names {
            if variables.optional(name)?.is_none() {
                missing.push(name);
            }
        }
        if missing.len() == names.len() {
            return Ok(None);
        }
        if let Some(name) = missing.first() {
            return Err(SettingsError::WindmillOne(name));
        }

        let address = |url: &str, secret: &str| {
            Ok::<_, SettingsError>(ServiceAddress {
                base_url: variables.service_url(url)?,
                secret: variables.required(secret)?.to_owned(),
            })
        };
        Ok(Some(WindmillOneAddresses {
            subscriptions: address("SUBSCRIPTIONS_INTERNAL_URL", "SUBSCRIPTIONS_INTERNAL_TOKEN")?,
            ai: address("AI_INTERNAL_URL", "AI_FUNDING_SECRET")?,
        }))
    }

    fn retention(variables: &Variables) -> Result<RetentionWindows, SettingsError> {
        let window = |variable: &'static str, default: u32| {
            let days = match variables.optional(variable)? {
                Some(days) => days.parse().map_err(|_| SettingsError::RetentionDays(variable))?,
                None => default,
            };
            Ok::<_, SettingsError>((days > 0).then(|| RetentionWindows::DAY * days))
        };

        Ok(RetentionWindows {
            events: window(
                "WINDMILL_EVENTS_RETENTION_DAYS",
                RetentionWindows::EVENT_DAYS,
            )?,
            feedback: window(
                "WINDMILL_FEEDBACK_RETENTION_DAYS",
                RetentionWindows::FEEDBACK_DAYS,
            )?,
            server_errors: window(
                "WINDMILL_SERVER_ERROR_RETENTION_DAYS",
                RetentionWindows::SERVER_ERROR_DAYS,
            )?,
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

        let client_id = variables.optional("APPLE_CLIENT_ID")?;
        let browser = match variables.optional("APPLE_BROWSER_CLIENT_ID")? {
            Some(_) if client_id.is_none() || key.is_none() => {
                return Err(SettingsError::AppleBrowser);
            }
            Some(client_id) => {
                let mut answer = variables.service_url("WINDMILL_API_URL")?;
                answer.set_path("/v1/auth/apple/browser/return");
                Some(AppleBrowser {
                    client_id: client_id.to_owned(),
                    redirect_uri: answer.into(),
                })
            }
            None => None,
        };

        let base_url = variables.optional("APPLE_BASE_URL")?.unwrap_or(Self::APPLE);
        let base_url = Variables::parsed_service_url("APPLE_BASE_URL", base_url)?;
        Ok(client_id.map(|client_id| AppleConfig {
            base_url,
            client_id: client_id.to_owned(),
            browser,
            key,
            seal,
        }))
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

    fn restore_keys(variables: &Variables) -> Result<Option<RestoreKeys>, SettingsError> {
        let Some(certificates) = variables.optional("ANDROID_APP_CERTIFICATES")? else {
            return Ok(None);
        };

        let keys = RestoreKeys::new(certificates).ok_or(SettingsError::AndroidCertificates)?;
        Ok(Some(keys))
    }
}

// What of its environment the service cannot start by. No value is repeated but a cookie's Domain: some are secrets.
#[derive(Debug)]
pub enum SettingsError {
    Variable(VariableError),
    Address,
    InternalAddress,
    ServiceSecret(String),
    DatabaseUrl,
    CookieDomain(DomainRefused),
    Reviewer,
    AppleKeyParts,
    AppleIdentifier(&'static str),
    ApplePrivateKey,
    AppleBrowser,
    AppleSealKey,
    AndroidCertificates,
    RetentionDays(&'static str),
    AiPass(&'static str),
    Installations(&'static str),
    PaidLine,
    WindmillOne(&'static str),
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
            Self::InternalAddress => formatter.write_str(
                "WINDMILL_INTERNAL_ADDRESS is not a host and a port, such as server-internal:8081",
            ),
            Self::ServiceSecret(variable) => write!(
                formatter,
                "{variable} must be printed characters with no blank, and the secret of no other door"
            ),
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
            Self::AppleBrowser => formatter
                .write_str("APPLE_BROWSER_CLIENT_ID needs APPLE_CLIENT_ID and the Sign in with Apple key"),
            Self::AndroidCertificates => formatter.write_str(
                "ANDROID_APP_CERTIFICATES must be SHA-256 fingerprints as AB:CD:…, with commas between them",
            ),
            Self::RetentionDays(variable) => {
                write!(formatter, "{variable} must be a number of days, 0 to keep for good")
            }
            Self::AiPass(variable) => {
                write!(formatter, "{variable} signs no passes the AI service would take")
            }
            Self::Installations(variable) => {
                write!(formatter, "{variable} is not what an AI installation goes by")
            }
            Self::PaidLine => formatter.write_str(
                "SUBSCRIPTIONS_PURCHASABLE_STORES names a store that Windmill One is not sold in",
            ),
            Self::WindmillOne(variable) => write!(
                formatter,
                "{variable} is missing: SUBSCRIPTIONS_INTERNAL_URL, SUBSCRIPTIONS_INTERNAL_TOKEN, AI_INTERNAL_URL and \
                 AI_FUNDING_SECRET are set together or not at all"
            ),
            Self::AppleSealKey => formatter
                .write_str("APPLE_TOKEN_SEAL_KEY must be 32 bytes as unpadded base64url"),
        }
    }
}

impl Error for SettingsError {}
