use std::fmt;

use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::sign_in_methods::Provider;

// What a phone holds for a person and tells nobody: the credential of a session, or what Google says of who somebody is.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Box<str>);

impl Secret {
    pub fn new(text: &str) -> Secret {
        Secret(text.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret")
    }
}

// One call to the account's own doors. The credential it goes with is not in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountCall {
    ReadMethods,
    RemoveMethod(Provider),
    MintGoogleNonce,
    SendGoogleStatement(Secret),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallMethod {
    Get,
    Post,
    Delete,
}

impl AccountCall {
    pub fn method(&self) -> CallMethod {
        match self {
            AccountCall::ReadMethods => CallMethod::Get,
            AccountCall::RemoveMethod(_) => CallMethod::Delete,
            AccountCall::MintGoogleNonce | AccountCall::SendGoogleStatement(_) => CallMethod::Post,
        }
    }

    pub fn path(&self) -> &'static str {
        match self {
            AccountCall::ReadMethods => "/v1/me",
            AccountCall::RemoveMethod(Provider::Google) => "/v1/me/sign-in-methods/google",
            AccountCall::RemoveMethod(Provider::Apple) => "/v1/me/sign-in-methods/apple",
            AccountCall::MintGoogleNonce => "/v1/auth/google/nonce",
            AccountCall::SendGoogleStatement(_) => "/v1/auth/google/native",
        }
    }

    pub fn body(&self) -> Option<String> {
        match self {
            AccountCall::ReadMethods | AccountCall::RemoveMethod(_) => None,
            AccountCall::MintGoogleNonce => Some(String::new()),
            AccountCall::SendGoogleStatement(statement) => {
                let sent = ObjectBuilder::new().str("identityToken", statement.as_str()).object();
                Some(Canonical::new(&sent).into_string())
            }
        }
    }
}

// What came of a call that there is to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallFault {
    NoAnswer,
    Refused,
    Unreadable,
}

// Why a door did not do what was asked, as a person is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderRefusal {
    // The provider said nothing that the account could use.
    ProviderFailed,
    // What the provider knows a person by opens another account.
    OpensAnother,
    // The session has ended, so the account is asked for first.
    SignedOut,
    NewerAppAlone,
    // The service was reached, and cannot do it now.
    NotNow,
    NoAnswer,
}

// What a door answered, with its status and its whole body, or that nothing came.
#[derive(Clone, Copy)]
pub struct AccountAnswer<'a>(Option<(u16, &'a [u8])>);

impl<'a> AccountAnswer<'a> {
    pub fn new(answer: Option<(u16, &'a [u8])>) -> AccountAnswer<'a> {
        AccountAnswer(answer)
    }

    pub fn status(self) -> Option<u16> {
        self.0.map(|(status, _)| status)
    }

    // The body of an answer that did what was asked.
    pub(crate) fn done(self, status: u16) -> Option<Json> {
        match self.0 {
            Some((answered, body)) if answered == status => Json::parse(body).ok(),
            Some(_) | None => None,
        }
    }

    // Whether it is this refusal. A code counts with its own status alone.
    pub(crate) fn is_refused(self, status: u16, code: &str) -> bool {
        self.done(status)
            .is_some_and(|refused| refused.get("code").and_then(Json::as_str) == Some(code))
    }

    // Why it did not do what was asked, for an answer that did not.
    pub(crate) fn fault(self) -> CallFault {
        match self.status() {
            None => CallFault::NoAnswer,
            Some(200..=299) => CallFault::Unreadable,
            Some(_) => CallFault::Refused,
        }
    }

    // What any door may refuse alike, and none where the refusal is of this door.
    pub(crate) fn common_refusal(self) -> Option<ProviderRefusal> {
        match self.status() {
            None => Some(ProviderRefusal::NoAnswer),
            Some(426) => Some(ProviderRefusal::NewerAppAlone),
            Some(429 | 500..) => Some(ProviderRefusal::NotNow),
            Some(_) => None,
        }
    }
}
