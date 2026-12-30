use std::error::Error;
use std::fmt;
use std::future::Future;

use crate::account::Email;
use crate::secrets::{SignInCode, Token};

// What a mail says of the roadmap its link brings a copy of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkDescription {
    pub title: String,
    pub meta: String,
}

// What a sign-in mail carries: a link for a browser, or the six digits an app asks for. Never both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Letter {
    Link(Token),
    ForkLink(Token, ForkDescription),
    Code(SignInCode),
}

pub trait Postman: Send + Sync {
    fn deliver(
        &self,
        to: &Email,
        letter: &Letter,
    ) -> impl Future<Output = Result<(), Undelivered>> + Send;
}

// Why the mail service took no letter. Its own words are never kept, since they quote the address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undelivered {
    NoKey,
    Unanswered,
    Refused { status: u16 },
}

impl fmt::Display for Undelivered {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoKey => formatter.write_str("no mail is sent while RESEND_API_KEY is not set"),
            Self::Unanswered => formatter.write_str("the mail service did not answer"),
            Self::Refused { status } => write!(formatter, "the mail service answered {status}"),
        }
    }
}

impl Error for Undelivered {}
