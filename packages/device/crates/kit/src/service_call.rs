use std::fmt;

use sync_core::jcs::Canonical;
use sync_core::json::Json;

// What a phone holds for a person and prints nowhere: the credential of a session, what a provider says of who somebody is, or what they wrote to us.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallMethod {
    Get,
    Post,
    Put,
    Delete,
}

// One call to a door of a service, whole but for the credential. It prints neither where it goes nor what it says, since either may be a person's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceCall {
    method: CallMethod,
    path: Secret,
    body: Option<Secret>,
}

impl ServiceCall {
    // What is posted or put without words has an empty body.
    pub fn new(method: CallMethod, path: &str) -> ServiceCall {
        let body = match method {
            CallMethod::Post | CallMethod::Put => Some(Secret::new("")),
            CallMethod::Get | CallMethod::Delete => None,
        };

        ServiceCall {
            method,
            path: Secret::new(path),
            body,
        }
    }

    pub fn with_body(self, body: &Json) -> ServiceCall {
        ServiceCall {
            body: Some(Secret::new(Canonical::new(body).as_str())),
            ..self
        }
    }

    // One that was written before.
    pub fn with_text(self, body: &Secret) -> ServiceCall {
        ServiceCall {
            body: Some(body.clone()),
            ..self
        }
    }

    pub fn method(&self) -> CallMethod {
        self.method
    }

    pub fn path(&self) -> &str {
        self.path.as_str()
    }

    pub fn body(&self) -> Option<&str> {
        self.body.as_ref().map(Secret::as_str)
    }
}

// What came of a call that there is to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallFault {
    NoAnswer,
    Refused,
    Unreadable,
}

// What a door answered, with its status and its whole body, or that nothing came.
#[derive(Clone, Copy)]
pub struct ServiceAnswer<'a>(Option<(u16, &'a [u8])>);

impl<'a> ServiceAnswer<'a> {
    pub fn new(answer: Option<(u16, &'a [u8])>) -> ServiceAnswer<'a> {
        ServiceAnswer(answer)
    }

    pub fn status(self) -> Option<u16> {
        self.0.map(|(status, _)| status)
    }

    // The body of an answer that did what was asked.
    pub fn done(self, status: u16) -> Option<Json> {
        match self.0 {
            Some((answered, body)) if answered == status => Json::parse(body).ok(),
            Some(_) | None => None,
        }
    }

    // Whether it is this refusal. A code counts with its own status alone.
    pub fn is_refused(self, status: u16, code: &str) -> bool {
        self.done(status)
            .is_some_and(|refused| refused.get("code").and_then(Json::as_str) == Some(code))
    }

    // Why it did not do what was asked, for an answer that did not.
    pub fn fault(self) -> CallFault {
        match self.status() {
            None => CallFault::NoAnswer,
            Some(200..=299) => CallFault::Unreadable,
            Some(_) => CallFault::Refused,
        }
    }

    // Whether only a newer build can do or read it, for an answer that did not do what was asked.
    pub fn needs_newer_app(self) -> bool {
        self.fault() == CallFault::Unreadable || self.status() == Some(426)
    }
}
