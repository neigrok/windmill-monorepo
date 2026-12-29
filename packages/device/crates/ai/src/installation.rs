use std::fmt;

use crate::doors::{DoorAnswer, DoorFault, DoorRequest};
use crate::refusals::PassRefusal;

// What stands for this phone where nobody is signed in. The backend gives one, and the phone keeps it for good.
#[derive(Clone, PartialEq, Eq)]
pub struct InstallationCredential(Box<str>);

impl InstallationCredential {
    const LENGTH: usize = 43;

    pub fn request() -> DoorRequest {
        DoorRequest::new("/v1/ai/installations", "{}".to_owned())
    }

    // The one that was given. It belongs to no account yet.
    pub fn given(answer: DoorAnswer<'_>) -> Result<InstallationCredential, DoorFault> {
        let given = answer.done(201)?;
        let credential = given.get("credential").and_then(|credential| credential.as_str());
        let is_bound = given.get("bound").and_then(|bound| bound.as_bool());

        let whole = |credential: &&str| {
            credential.len() == InstallationCredential::LENGTH
                && credential.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        };
        match (credential.filter(whole), is_bound) {
            (Some(credential), Some(false)) => Ok(InstallationCredential(credential.into())),
            (Some(_) | None, _) => Err(DoorFault::Refused(PassRefusal::Unreadable)),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// It is a secret of the phone's.
impl fmt::Debug for InstallationCredential {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("InstallationCredential")
    }
}

// Telling the backend that the phone's installation is of an account, so that what was asked signed out counts for that account.
pub struct Binding;

impl Binding {
    pub fn request() -> DoorRequest {
        DoorRequest::new("/v1/ai/installations/bind", "{}".to_owned())
    }

    // That there is nothing more to tell: it is bound now, or was before, or the backend knows no such installation.
    pub fn settled(answer: DoorAnswer<'_>) -> Result<(), DoorFault> {
        match (answer.status(), answer.code().as_deref()) {
            (409, Some("installation_bound")) | (401, Some("invalid_installation")) => {
                return Ok(());
            }
            _ => {}
        }

        let bound = answer.done(200)?;
        if bound.get("bound").and_then(|bound| bound.as_bool()) != Some(true) {
            return Err(DoorFault::Refused(PassRefusal::Unreadable));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installation_is_taken_whole_and_belonging_to_nobody_or_not_at_all() {
        let credential = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM-_01";
        let given = |credential: &str, bound: &str| {
            let body =
                format!(r#"{{"allowance":null,"bound":{bound},"credential":"{credential}"}}"#);
            let given = InstallationCredential::given(DoorAnswer::new(201, body.as_bytes()));
            given.map(|given| given.as_str().to_owned())
        };
        assert_eq!(given(credential, "false"), Ok(credential.to_owned()));

        let unreadable = Err(DoorFault::Refused(PassRefusal::Unreadable));
        assert_eq!(given(credential, "true"), unreadable);
        assert_eq!(given(&credential[1..], "false"), unreadable);
        assert_eq!(given(&credential.replace('-', "+"), "false"), unreadable);
        assert_eq!(given("", "false"), unreadable);
    }

    #[test]
    fn every_reason_the_door_gives_for_no_installation_is_one_of_a_pass() {
        let refused = |status: u16, code: &str| {
            let body = format!(r#"{{"error":"No.","code":"{code}"}}"#);
            InstallationCredential::given(DoorAnswer::new(status, body.as_bytes())).unwrap_err()
        };

        let answers = [
            (429, "installation_rate_limited", PassRefusal::RateLimited),
            (
                503,
                "anonymous_ai_unavailable",
                PassRefusal::AnonymousAiUnavailable,
            ),
            (503, "ai_accounting_unavailable", PassRefusal::Unavailable),
            (503, "unavailable", PassRefusal::Unavailable),
            (400, "invalid_client_address", PassRefusal::InvalidRequest),
            (400, "invalid_request", PassRefusal::InvalidRequest),
            (404, "", PassRefusal::NotFound),
        ];
        for (status, code, refusal) in answers {
            assert_eq!(refused(status, code), DoorFault::Refused(refusal), "{code}");
        }
    }

    #[test]
    fn what_is_bound_or_was_or_is_unknown_is_settled_and_anything_else_is_told_again() {
        let told =
            |status: u16, body: &str| Binding::settled(DoorAnswer::new(status, body.as_bytes()));

        assert_eq!(told(200, r#"{"allowance":null,"bound":true}"#), Ok(()));
        assert_eq!(
            told(409, r#"{"error":"No.","code":"installation_bound"}"#),
            Ok(())
        );
        assert_eq!(
            told(401, r#"{"error":"No.","code":"invalid_installation"}"#),
            Ok(())
        );

        let refused = |refusal: PassRefusal| Err(DoorFault::Refused(refusal));
        assert_eq!(
            told(200, r#"{"bound":false}"#),
            refused(PassRefusal::Unreadable)
        );
        let ended = r#"{"error":"No.","code":"unauthenticated"}"#;
        assert_eq!(told(401, ended), refused(PassRefusal::Unauthenticated));
        let busy = r#"{"error":"No.","code":"ai_accounting_unavailable"}"#;
        assert_eq!(told(503, busy), refused(PassRefusal::Unavailable));
    }
}
