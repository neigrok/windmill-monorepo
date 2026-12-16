use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::jcs::ObjectWriter;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_memory::store::finished;
use sync_server::envelope::{ErrorCode, Received, SentCredentials};
use sync_server::ports::principal::{Principal, Session, SessionId};

use crate::corpus::{CorpusFile, Vector};
use crate::errors::CorpusError;
use crate::names::EntryName;

// `envelope/credentials.json`: the principal a request's headers serve, given each live session's
// token, as `{principal: {account}}`, with `credential: 'unresolved'` when they serve no one.
pub fn credentials(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let headers = headers(file, vector)?;
        let sessions = sessions(file, vector)?;

        let sent = SentCredentials::new(&headers);
        let Ok(resolved) = finished(sent.resolve(&sessions)) else {
            return Err(file.malformed(vector, "memory credentials faulted"));
        };

        let mut answer = ObjectWriter::new();
        let mut principal = answer.object("principal");
        match &resolved {
            Some(Principal::Account(sessions)) => {
                principal.str("account", sessions.account().as_str())
            }
            Some(Principal::Anonymous) => principal.str_or_null("account", None),
            None => {
                principal.str_or_null("account", None);
                principal.str("credential", "unresolved");
            }
        }
        let answer = answer.finish();

        let answer = Json::parse(answer.as_str().as_bytes());
        let answer = answer.map_err(|_| file.malformed(vector, "the answer is not JSON"))?;
        answers.push((vector.name().clone(), answer));
    }

    Ok(answers)
}

// `envelope/versions.json`: what a request carrying `version` answers under `minSchema`, as `{refusal}`,
// null when it is served.
pub fn versions(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let version = match vector.input().get("version") {
            Some(Json::String(version)) => Some(&**version),
            Some(Json::Null) => None,
            Some(Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_)) | None => {
                return Err(file.malformed(vector, "version is neither a string nor null"));
            }
        };
        let min_schema = vector.input().get("minSchema").and_then(Json::as_number);
        let Some(min_schema) = min_schema.and_then(Number::safe_count) else {
            return Err(file.malformed(vector, "minSchema is not a safe count"));
        };

        let refusal = Received::new(version, &[], &[]).check_version(min_schema).err();

        let mut answer = ObjectWriter::new();
        answer.str_or_null("refusal", refusal.map(ErrorCode::name));
        let answer = answer.finish();

        let answer = Json::parse(answer.as_str().as_bytes());
        let answer = answer.map_err(|_| file.malformed(vector, "the answer is not JSON"))?;
        answers.push((vector.name().clone(), answer));
    }

    Ok(answers)
}

// `envelope/bodies.json`: whether a body is malformed as an endpoint reads JSON, as `{malformed}`.
pub fn bodies(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let Some(body) = vector.input().get("body").and_then(Json::as_str) else {
            return Err(file.malformed(vector, "body is not a string"));
        };

        let mut answer = ObjectWriter::new();
        answer.bool("malformed", Json::parse(body.as_bytes()).is_err());
        let answer = answer.finish();

        let answer = Json::parse(answer.as_str().as_bytes());
        let answer = answer.map_err(|_| file.malformed(vector, "the answer is not JSON"))?;
        answers.push((vector.name().clone(), answer));
    }

    Ok(answers)
}

// A vector's header lines, as its request sends them.
pub fn headers<'v>(
    file: &CorpusFile,
    vector: &'v Vector,
) -> Result<Vec<(&'v str, &'v [u8])>, CorpusError> {
    let lines = vector.input().get("headers").and_then(Json::as_array);
    let Some(lines) = lines else {
        return Err(file.malformed(vector, "headers is not an array"));
    };

    let mut headers = Vec::with_capacity(lines.len());
    for line in lines {
        let Some([name, value]) = line.as_array() else {
            return Err(file.malformed(vector, "a header is not [name, value]"));
        };
        let (Some(name), Some(value)) = (name.as_str(), value.as_str()) else {
            return Err(file.malformed(vector, "a header's name or value is not a string"));
        };
        headers.push((name, value.as_bytes()));
    }
    Ok(headers)
}

// Each token's session, alive past the one instant the vector is read at.
pub fn sessions(file: &CorpusFile, vector: &Vector) -> Result<MemoryCredentials, CorpusError> {
    let sessions = vector.input().get("sessions").and_then(Json::as_object);
    let Some(sessions) = sessions else {
        return Err(file.malformed(vector, "sessions is not an object"));
    };

    let now = EpochMs::ZERO;
    let Some(expires_at) = EpochMs::new(1) else {
        unreachable!("1 is a safe count");
    };
    let mut credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(now)));
    for (token, account) in sessions.members() {
        let account = account.as_str().and_then(|account| AccountId::new(account).ok());
        let Some(account) = account else {
            return Err(file.malformed(vector, "a session's account is no account id"));
        };
        let session = Session::new(SessionId::new(token), account, expires_at);
        credentials = credentials.with_session(token, session);
    }
    Ok(credentials)
}
