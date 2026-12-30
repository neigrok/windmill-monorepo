use std::time::{Duration, Instant};

use axum::http::{HeaderMap, StatusCode};
use domain::ai_pass::{PassSubject, ServedUses};
use domain::clock::EpochMillis;
use domain::installation::{Installation, NetworkAllowance, NetworkUse};
use domain::secrets::Digest;
use service_process::rate_limit::RateLimit;
use sync_server::client::ClientAddress;
use vendors::network_key::NetworkKey;
use vendors::pass_signer::PassSigner;

use crate::errors::ApiError;

// The credential an app sends for its installation, in a header of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SentInstallation {
    None,
    One(Digest),
    // Sent twice, or spelled as none is.
    Malformed,
}

impl SentInstallation {
    const HEADER: &str = "x-windmill-installation";

    pub fn new(headers: &HeaderMap) -> Self {
        let mut sent = headers.get_all(Self::HEADER).iter();
        let (first, second) = (sent.next(), sent.next());
        let Some(first) = first else {
            return Self::None;
        };

        let credential = first.to_str().ok().map(str::trim);
        let credential = credential.and_then(Installation::parse_credential);
        match (credential, second) {
            (Some(credential), None) => Self::One(credential),
            (Some(_), Some(_)) | (None, _) => Self::Malformed,
        }
    }
}

// How the passes are signed, and for which uses.
pub struct PassSettings {
    pub signer: PassSigner,
    pub uses: ServedUses,
}

// What a network may ask for while nobody is signed in.
pub struct SignedOutSettings {
    pub networks: NetworkKey,
    pub installations_a_day: i32,
    pub passes_an_hour: i32,
}

// What the doors to the AI services work with. Either half may be off.
pub struct AiAccess {
    passes: Option<PassSettings>,
    signed_out: Option<SignedOutSettings>,
    asked: RateLimit<String>,
}

impl AiAccess {
    // Thirty passes a minute for each account or installation.
    const ASKED_EVERY: Duration = Duration::from_secs(2);
    const ASKED_AT_ONCE: u32 = 30;

    pub fn new(passes: Option<PassSettings>, signed_out: Option<SignedOutSettings>) -> Self {
        Self {
            passes,
            signed_out,
            asked: RateLimit::with_pace(Self::ASKED_EVERY, Self::ASKED_AT_ONCE),
        }
    }

    pub fn passes(&self) -> Option<&PassSettings> {
        self.passes.as_ref()
    }

    pub fn serves_signed_out(&self) -> bool {
        self.signed_out.is_some()
    }

    pub fn admits(&self, subject: &PassSubject) -> bool {
        let asker = match subject {
            PassSubject::Account { account, .. } => format!("account:{}", account.uuid()),
            PassSubject::Installation(id) => format!("installation:{}", id.as_str()),
        };
        self.asked.admit(asker, Instant::now())
    }

    // What is left to a network, or why nothing is said of it.
    pub fn allowance(
        &self,
        client: Option<ClientAddress>,
        purpose: NetworkUse,
        now: EpochMillis,
        otherwise: &'static str,
    ) -> Result<NetworkAllowance, ApiError> {
        let settings = self.signed_out.as_ref().ok_or(ApiError::ai_unavailable(otherwise))?;
        let (most, code) = match purpose {
            NetworkUse::Installing => (settings.installations_a_day, "invalid_client_address"),
            NetworkUse::AskingForPass => (settings.passes_an_hour, "invalid_request"),
        };
        let client = client.ok_or(ApiError::refused(StatusCode::BAD_REQUEST, code, otherwise))?;

        Ok(settings.networks.allowance(client.ip(), purpose, most, now))
    }
}
