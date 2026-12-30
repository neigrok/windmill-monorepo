use device_kit::service_call::{CallFault, ServiceAnswer};
use sync_core::json::Json;

use crate::account_call::ProviderRefusal;

// Who else than its mail opens an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Google,
    Apple,
}

// Apple's door, whose address a person may have hidden from us.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleMethod {
    email: String,
    is_hidden: bool,
}

impl AppleMethod {
    pub fn email(&self) -> &str {
        &self.email
    }

    pub fn is_hidden(&self) -> bool {
        self.is_hidden
    }
}

// How the account that is signed in is opened. Its mail always does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInMethods {
    email: String,
    google: Option<String>,
    apple: Option<AppleMethod>,
}

impl SignInMethods {
    // What the account answered about itself. A kind that this build does not know is passed over.
    pub fn heard(answer: ServiceAnswer<'_>) -> Result<SignInMethods, CallFault> {
        let read = answer.done(200).and_then(|me| SignInMethods::parse(&me));

        read.ok_or_else(|| answer.fault())
    }

    pub fn email(&self) -> &str {
        &self.email
    }

    pub fn google(&self) -> Option<&str> {
        self.google.as_deref()
    }

    pub fn apple(&self) -> Option<&AppleMethod> {
        self.apple.as_ref()
    }

    fn parse(me: &Json) -> Option<SignInMethods> {
        let mut email = None;
        let mut google = None;
        let mut apple = None;

        for method in me.get("signInMethods")?.as_array()? {
            let address = || Some(method.get("email")?.as_str()?.to_owned());
            match method.get("kind")?.as_str()? {
                "email" => email = Some(address()?),
                "google" => google = Some(address()?),
                "apple" => {
                    apple = Some(AppleMethod {
                        email: address()?,
                        is_hidden: method.get("relay").and_then(Json::as_bool)?,
                    });
                }
                _ => {}
            }
        }

        Some(SignInMethods {
            email: email?,
            google,
            apple,
        })
    }
}

// What came of taking a provider's door away. One that is not there is gone, as was asked.
pub fn hear_removal(answer: ServiceAnswer<'_>) -> Result<(), (ProviderRefusal, CallFault)> {
    let refusal = match answer.status() {
        Some(204 | 404) => return Ok(()),
        Some(401) => ProviderRefusal::SignedOut,
        Some(_) | None => ProviderRefusal::common(answer).unwrap_or(ProviderRefusal::NotNow),
    };

    Err((refusal, answer.fault()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(status: u16, body: &str) -> Result<SignInMethods, CallFault> {
        SignInMethods::heard(ServiceAnswer::new(Some((status, body.as_bytes()))))
    }

    #[test]
    fn each_method_of_the_account_is_read_with_its_address() {
        let me = r#"{"user":{"id":"John Doe"},"signInMethods":[
            {"kind":"email","email":"john@example.com"},
            {"kind":"google","email":"john@google.example"},
            {"kind":"passkey"},
            {"kind":"apple","email":"hidden@apple.example","relay":true}]}"#;
        let methods = heard(200, me).unwrap();
        assert_eq!(methods.email(), "john@example.com");
        assert_eq!(methods.google(), Some("john@google.example"));
        let apple = methods.apple().map(|apple| (apple.email(), apple.is_hidden()));
        assert_eq!(apple, Some(("hidden@apple.example", true)));

        let alone = r#"{"signInMethods":[{"kind":"email","email":"john@example.com"}]}"#;
        let methods = heard(200, alone).unwrap();
        assert_eq!((methods.google(), methods.apple()), (None, None));
    }

    #[test]
    fn an_account_that_does_not_say_how_it_is_opened_is_not_guessed_at() {
        let unread = Err(CallFault::Unreadable);
        assert_eq!(heard(200, "<html>"), unread);
        assert_eq!(heard(200, r#"{"signInMethods":[]}"#), unread);
        let unhidden = r#"{"signInMethods":[{"kind":"email","email":"john@example.com"},{"kind":"apple","email":"john@example.com"}]}"#;
        assert_eq!(heard(200, unhidden), unread);

        assert_eq!(heard(401, "{}"), Err(CallFault::Refused));
        let none = SignInMethods::heard(ServiceAnswer::new(None));
        assert_eq!(none, Err(CallFault::NoAnswer));
    }

    #[test]
    fn a_door_that_is_not_there_is_gone_as_was_asked() {
        let removed = |status: u16| hear_removal(ServiceAnswer::new(Some((status, b"{}"))));
        assert_eq!([204, 404].map(removed), [Ok(()), Ok(())]);

        let refused = [401, 426, 503, 400, 200].map(removed);
        let refused = refused.map(|removed| removed.unwrap_err());
        assert_eq!(
            refused,
            [
                (ProviderRefusal::SignedOut, CallFault::Refused),
                (ProviderRefusal::NewerAppAlone, CallFault::Refused),
                (ProviderRefusal::NotNow, CallFault::Refused),
                (ProviderRefusal::NotNow, CallFault::Refused),
                (ProviderRefusal::NotNow, CallFault::Unreadable),
            ]
        );
        let none = hear_removal(ServiceAnswer::new(None));
        assert_eq!(none, Err((ProviderRefusal::NoAnswer, CallFault::NoAnswer)));
    }
}
