use std::fmt;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, RequestId};
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::Json;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_server::admission::result::Admitted;
use sync_server::engine::Engine;
use sync_server::envelope::Answer;
use sync_server::errors::{ActionFault, AdmitError, CallError};
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::inverse::Inverses;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::product::{Commands, Elsewhere, Origin, Projection, Rules};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::Store;

// One intent from its origin: a replica's at the serverNow read for it, the server's as a call of one.
#[derive(Clone, Copy)]
pub struct SentIntent<'i> {
    caller: &'i AccountId,
    origin: &'i Origin,
    intent: &'i Json,
}

// Why the engine gave an intent no answer, by its origin.
#[derive(Debug, PartialEq)]
pub enum Unanswered {
    Replica(AdmitError),
    Server(CallError),
}

impl<'i> SentIntent<'i> {
    pub fn new(caller: &'i AccountId, origin: &'i Origin, intent: &'i Json) -> Self {
        Self {
            caller,
            origin,
            intent,
        }
    }

    pub async fn admit<S, R, C, I, E, P, Rt>(
        self,
        engine: &Engine<S, R, C, I, E, P, Rt>,
    ) -> Result<Admitted, Unanswered>
    where
        S: Store,
        R: Rules<S::ProductStorage>,
        C: Commands<S::ProductStorage>,
        I: Inverses<S::ProductStorage>,
        E: Elsewhere<S::ProductStorage>,
        P: Projection<S::ProductStorage>,
        Rt: Runtime,
    {
        match self.origin {
            Origin::Replica { replica, n } => {
                let server_now = engine.clock().server_now();
                let admitted = engine.admit(self.caller, replica, *n, self.intent, server_now);
                admitted.await.map_err(Unanswered::Replica)
            }
            Origin::Server { request } => {
                let request = request.as_ref().map(RequestId::as_str);
                let admits = InOrder::new(FixedIntent::new(self.intent));
                let called = engine.call(self.caller, request, "admit", self.intent, &admits);
                called.await.map_err(Unanswered::Server)
            }
        }
    }
}

impl fmt::Display for Unanswered {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Replica(error) => write!(formatter, "{error}"),
            Self::Server(error) => write!(formatter, "{error}"),
        }
    }
}

// A request as a vector's input or a script's line writes it: whom it is served as, by a credential that
// resolves or not, the registry version it carries where it names one, when it is served, and its body,
// `jcs(request)`.
#[derive(Clone, Debug, PartialEq)]
pub struct SentRequest<'j> {
    account: Option<&'j str>,
    unresolved: bool,
    schema: Option<&'j str>,
    server_now: EpochMs,
    body: Option<Canonical>,
}

impl<'j> SentRequest<'j> {
    const BEARER: &'static [u8] = b"Bearer corpus-session";
    const TOKEN: &'static str = "corpus-session";
    const UNHELD_BEARER: &'static [u8] = b"Bearer corpus-unheld";

    // `{account, credential?, schema?, serverNow|serverTime, request?}`, or what it lacks.
    pub fn new(entry: &'j Json) -> Result<Self, &'static str> {
        let account = match entry.get("account") {
            Some(Json::String(account)) => Some(&**account),
            Some(Json::Null) | None => None,
            Some(Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_)) => {
                return Err("account is neither a string nor null");
            }
        };
        let unresolved = match entry.get("credential").map(Json::as_str) {
            None => false,
            Some(Some("unresolved")) => true,
            Some(_) => return Err("credential is not 'unresolved'"),
        };
        let schema = match entry.get("schema") {
            None => None,
            Some(Json::String(schema)) => Some(&**schema),
            Some(
                Json::Null | Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_),
            ) => {
                return Err("schema is not a string");
            }
        };
        let time = entry.get("serverNow").or_else(|| entry.get("serverTime"));
        let Some(server_now) = time.and_then(EpochMs::parse) else {
            return Err("the request's time is not a safe count");
        };

        Ok(Self {
            account,
            unresolved,
            schema,
            server_now,
            body: entry.get("request").map(Canonical::new),
        })
    }

    pub fn server_now(&self) -> EpochMs {
        self.server_now
    }

    // The registry version it carries, or the server's own where it names none.
    pub fn schema<'v>(&'v self, own: &'v str) -> &'v str {
        self.schema.unwrap_or(own)
    }

    pub fn body(&self) -> &[u8] {
        self.body.as_ref().map_or(&[], |body| body.as_str().as_bytes())
    }

    // A served account is a live session's. An account id outside the account form is no session's: the
    // account service issues none, so its credential, like an unresolved one, resolves to no one.
    pub fn credentials(&self) -> Result<MemoryCredentials, &'static str> {
        let clock = Arc::new(MemoryClock::new(self.server_now));
        let credentials = MemoryCredentials::new(clock);
        let Some(account) = self.account.and_then(|account| AccountId::new(account).ok()) else {
            return Ok(credentials);
        };

        let Some(expires_at) = EpochMs::new(self.server_now.get() + 1) else {
            return Err("the request's time leaves no session alive past it");
        };
        let session = Session::new(SessionId::new("s_corpus"), account, expires_at);
        Ok(credentials.with_session(Self::TOKEN, session))
    }

    // The account's bearer token, nothing for anonymous, and for an unresolved credential, whoever
    // the entry names, a token no session holds.
    pub fn headers(&self) -> Vec<(&'static str, &'static [u8])> {
        match (self.account, self.unresolved) {
            (None, false) => vec![],
            (Some(_), false) => vec![("Authorization", Self::BEARER)],
            (Some(_) | None, true) => vec![("Authorization", Self::UNHELD_BEARER)],
        }
    }

    // The answer as the corpus writes one, `{body, status}`, or its fault, or why its body is not canonical.
    pub fn response(answer: Result<Answer, ActionFault>) -> Result<Json, &'static str> {
        let answer = match answer {
            Ok(answer) => answer,
            Err(fault) => return Ok(Json::String(format!("fault: {fault}").into())),
        };
        if let Err(error) = Canonical::parse(answer.body().as_str().as_bytes()) {
            return Ok(Json::String(format!("a body {error}").into()));
        }

        let mut response = ObjectWriter::new();
        response.canonical("body", answer.body());
        response.count("status", u64::from(answer.status().get()));
        let response = response.finish();
        Json::parse(response.as_str().as_bytes()).map_err(|_| "the answer is not JSON")
    }
}
