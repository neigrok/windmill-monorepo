use device_kit::service_call::{CallFault, CallMethod, Secret, ServiceAnswer, ServiceCall};
use sync_core::id::AccountId;
use sync_core::json::{Json, ObjectBuilder};

use crate::person::Person;
use crate::restore_key::KeyAnswer;
use crate::sign_in_methods::Provider;

// The session that a door opened, for whose account the phone keeps its credential.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedSession {
    pub person: Person,
    pub credential: Secret,
}

impl OpenedSession {
    // Some accounts have no name.
    pub(crate) fn parse(opened: &Json) -> Option<OpenedSession> {
        let user = opened.get("user")?;
        let shown = |name: &str| user.get(name).and_then(Json::as_str).unwrap_or_default();
        let credential = opened.get("session")?.as_str().filter(|session| !session.is_empty())?;

        let account = AccountId::new(user.get("id")?.as_str()?).ok()?;
        Some(OpenedSession {
            person: Person::new(account, shown("name"), shown("email")),
            credential: Secret::new(credential),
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
    ReadSubscription,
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
    // The public half of the key that opens the account on its person's next phone, to be kept beside this session.
    KeepRestoreKey(KeyAnswer),
    MintRestoreChallenge,
    // What that key signed, on the next phone.
    SendRestoreSignature(KeyAnswer),
    // What a person tells us of an answer of Coach's. They may be signed out.
    ReportAnswer(Secret),
}

impl AccountCall {
    pub fn request(&self) -> ServiceCall {
        let get = |path| ServiceCall::new(CallMethod::Get, path);
        let post = |path| ServiceCall::new(CallMethod::Post, path);
        let put = |path| ServiceCall::new(CallMethod::Put, path);
        let delete = |path| ServiceCall::new(CallMethod::Delete, path);
        let fields = ObjectBuilder::new();

        match self {
            AccountCall::ReadMethods => get("/v1/me"),
            AccountCall::RemoveMethod(Provider::Google) => delete("/v1/me/sign-in-methods/google"),
            AccountCall::RemoveMethod(Provider::Apple) => delete("/v1/me/sign-in-methods/apple"),
            AccountCall::CloseAccount(account) => {
                delete("/v1/me").with_body(&fields.str("account", account.as_str()).object())
            }
            AccountCall::ReadSubscription => get("/v1/subscription"),
            AccountCall::MintGoogleNonce => post("/v1/auth/google/nonce"),
            AccountCall::SendGoogleStatement(statement) => {
                let sent = fields.str("identityToken", statement.as_str());
                post("/v1/auth/google/native").with_body(&sent.object())
            }
            AccountCall::SendAppleReturn { code, verifier } => {
                let sent =
                    fields.str("returnCode", code.as_str()).str("verifier", verifier.as_str());
                post("/v1/auth/apple/browser").with_body(&sent.object())
            }
            AccountCall::CreateAppleAccount(ticket) => {
                let sent = fields.str("appleTicket", ticket.as_str());
                post("/v1/auth/apple/create").with_body(&sent.object())
            }
            AccountCall::ProveAppleAccount {
                email,
                code,
                ticket,
            } => {
                let sent = fields
                    .str("email", email.as_str())
                    .str("code", code.as_str())
                    .str("appleTicket", ticket.as_str())
                    .str("sessionTransport", "bearer");
                post("/v1/auth/verify-code").with_body(&sent.object())
            }
            AccountCall::KeepRestoreKey(made) => put("/v1/me/restore-key").with_text(made.body()),
            AccountCall::MintRestoreChallenge => post("/v1/auth/restore/challenge"),
            AccountCall::SendRestoreSignature(signed) => {
                post("/v1/auth/restore").with_text(signed.body())
            }
            // What a report of an answer is called there, which lets it be long.
            AccountCall::ReportAnswer(report) => {
                let sent = fields.str("context", "coach-answer").str("message", report.as_str());
                post("/v1/feedback").with_body(&sent.object())
            }
        }
    }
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

impl ProviderRefusal {
    // What any door may refuse alike, and none where the refusal is of one door.
    pub(crate) fn common(answer: ServiceAnswer<'_>) -> Option<ProviderRefusal> {
        match answer.status() {
            None => Some(ProviderRefusal::NoAnswer),
            Some(426) => Some(ProviderRefusal::NewerAppAlone),
            Some(429 | 500..) => Some(ProviderRefusal::NotNow),
            Some(_) => None,
        }
    }
}

// Whether a report was taken, whatever it is of.
pub fn hear_report(answer: ServiceAnswer<'_>) -> Result<(), CallFault> {
    match answer.status() {
        Some(202) => Ok(()),
        Some(_) | None => Err(answer.fault()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_of_an_answer_goes_as_one_and_counts_as_taken_only_where_our_service_says_so() {
        let call = AccountCall::ReportAnswer(Secret::new("Question:\nBig question"));
        let request = call.request();
        let body = r#"{"context":"coach-answer","message":"Question:\nBig question"}"#;
        assert_eq!(
            (request.method(), request.path(), request.body()),
            (CallMethod::Post, "/v1/feedback", Some(body))
        );
        assert_eq!(format!("{call:?}"), "ReportAnswer(Secret)");
        assert_eq!(
            format!("{request:?}"),
            "ServiceCall { method: Post, path: Secret, body: Some(Secret) }"
        );

        let heard =
            [Some(202), Some(200), Some(400), Some(503), None].map(|status: Option<u16>| {
                hear_report(ServiceAnswer::new(
                    status.map(|status| (status, b"{}".as_slice())),
                ))
            });
        let refused = Err(CallFault::Refused);
        assert_eq!(
            heard,
            [
                Ok(()),
                Err(CallFault::Unreadable),
                refused,
                refused,
                Err(CallFault::NoAnswer)
            ]
        );
    }
}
