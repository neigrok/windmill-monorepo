use std::fmt;

use sync_core::id::AccountId;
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

// The session that a door opened, for whose account the phone keeps its credential.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedSession {
    pub account: AccountId,
    pub credential: Secret,
    pub name: String,
    pub email: String,
}

impl OpenedSession {
    // Some accounts have no name.
    pub(crate) fn parse(opened: &Json) -> Option<OpenedSession> {
        let user = opened.get("user")?;
        let shown = |name: &str| user.get(name).and_then(Json::as_str).unwrap_or_default();
        let credential = opened.get("session")?.as_str().filter(|session| !session.is_empty())?;

        Some(OpenedSession {
            account: AccountId::new(user.get("id")?.as_str()?).ok()?,
            credential: Secret::new(credential),
            name: shown("name").to_owned(),
            email: shown("email").to_owned(),
        })
    }
}

// One call to the account's own doors. The credential it goes with is not in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountCall {
    ReadMethods,
    RemoveMethod(Provider),
    // The account is named, so no session closes another than its own.
    CloseAccount(AccountId),
    MintGoogleNonce,
    SendGoogleStatement(Secret),
    // The code that Apple's walk brought back, with the verifier that never left the phone.
    SendAppleReturn {
        code: Secret,
        verifier: Secret,
    },
    // The ticket is what the service gives for somebody it does not know.
    CreateAppleAccount(Secret),
    // A code from the mail of an account that is there, which Apple shall open from now on.
    ProveAppleAccount {
        email: Secret,
        code: Secret,
        ticket: Secret,
    },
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
            AccountCall::RemoveMethod(_) | AccountCall::CloseAccount(_) => CallMethod::Delete,
            AccountCall::MintGoogleNonce
            | AccountCall::SendGoogleStatement(_)
            | AccountCall::SendAppleReturn { .. }
            | AccountCall::CreateAppleAccount(_)
            | AccountCall::ProveAppleAccount { .. } => CallMethod::Post,
        }
    }

    pub fn path(&self) -> &'static str {
        match self {
            AccountCall::ReadMethods | AccountCall::CloseAccount(_) => "/v1/me",
            AccountCall::RemoveMethod(Provider::Google) => "/v1/me/sign-in-methods/google",
            AccountCall::RemoveMethod(Provider::Apple) => "/v1/me/sign-in-methods/apple",
            AccountCall::MintGoogleNonce => "/v1/auth/google/nonce",
            AccountCall::SendGoogleStatement(_) => "/v1/auth/google/native",
            AccountCall::SendAppleReturn { .. } => "/v1/auth/apple/browser",
            AccountCall::CreateAppleAccount(_) => "/v1/auth/apple/create",
            AccountCall::ProveAppleAccount { .. } => "/v1/auth/verify-code",
        }
    }

    pub fn body(&self) -> Option<String> {
        let fields = ObjectBuilder::new();
        let sent = match self {
            AccountCall::ReadMethods | AccountCall::RemoveMethod(_) => return None,
            AccountCall::CloseAccount(account) => fields.str("account", account.as_str()),
            AccountCall::MintGoogleNonce => return Some(String::new()),
            AccountCall::SendGoogleStatement(statement) => {
                fields.str("identityToken", statement.as_str())
            }
            AccountCall::SendAppleReturn { code, verifier } => {
                fields.str("returnCode", code.as_str()).str("verifier", verifier.as_str())
            }
            AccountCall::CreateAppleAccount(ticket) => fields.str("appleTicket", ticket.as_str()),
            AccountCall::ProveAppleAccount {
                email,
                code,
                ticket,
            } => fields
                .str("email", email.as_str())
                .str("code", code.as_str())
                .str("appleTicket", ticket.as_str())
                .str("sessionTransport", "bearer"),
        };

        Some(Canonical::new(&sent.object()).into_string())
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
    // The phone has no way to the provider, as where no browser is on it, or nobody that Google knows. Nothing went wrong.
    NotOnPhone,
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
