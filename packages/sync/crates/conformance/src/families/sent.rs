use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::Json;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_server::envelope::Answer;
use sync_server::errors::ActionFault;
use sync_server::ports::principal::{Session, SessionId};

// A request as a vector's input or a script's line writes it: whom it is served as, by a credential that
// resolves or not, when it is served, and its body, `jcs(request)`.
#[derive(Clone, Debug, PartialEq)]
pub struct SentRequest<'j> {
    account: Option<&'j str>,
    unresolved: bool,
    server_now: EpochMs,
    body: Option<Canonical>,
}

impl<'j> SentRequest<'j> {
    const BEARER: &'static [u8] = b"Bearer corpus-session";
    const TOKEN: &'static str = "corpus-session";
    const UNHELD_BEARER: &'static [u8] = b"Bearer corpus-unheld";

    // `{account, credential?, serverNow|serverTime, request?}`, or what it lacks.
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
        let time = entry.get("serverNow").or_else(|| entry.get("serverTime"));
        let Some(server_now) = time.and_then(EpochMs::parse) else {
            return Err("the request's time is not a safe count");
        };

        Ok(Self {
            account,
            unresolved,
            server_now,
            body: entry.get("request").map(Canonical::new),
        })
    }

    pub fn server_now(&self) -> EpochMs {
        self.server_now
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

    // The answer as the corpus writes a response, `{body, status}`, or the fault that gave none.
    pub fn response(answer: Result<Answer, ActionFault>) -> Result<Json, &'static str> {
        let answer = match answer {
            Ok(answer) => answer,
            Err(fault) => return Ok(Json::String(format!("fault: {fault}").into())),
        };

        let mut response = ObjectWriter::new();
        response.canonical("body", answer.body());
        response.count("status", u64::from(answer.status().get()));
        let response = response.finish();
        Json::parse(response.as_str().as_bytes()).map_err(|_| "the answer is not JSON")
    }
}
