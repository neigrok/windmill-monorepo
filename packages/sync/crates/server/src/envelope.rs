use std::str;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::AccountId;
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::limits::TRANSIENT_RETRY;
use sync_core::number::Number;

use crate::errors::{CredentialsFault, PushRequestError};
use crate::ports::principal::{Credentials, Principal, SessionToken, Sessions};
use crate::ports::store::Epoch;

// A request as its door read it: its version, every header line in order as bytes, and its body up to the bound.
pub struct Received<'r> {
    schema: Option<&'r str>,
    headers: &'r [(&'r str, &'r [u8])],
    body: &'r [u8],
}

impl<'r> Received<'r> {
    pub fn new(
        schema: Option<&'r str>,
        headers: &'r [(&'r str, &'r [u8])],
        body: &'r [u8],
    ) -> Self {
        Self {
            schema,
            headers,
            body,
        }
    }

    pub fn headers(&self) -> &'r [(&'r str, &'r [u8])] {
        self.headers
    }

    pub fn body(&self) -> &'r [u8] {
        self.body
    }

    // The version, then whom the credential serves, both decided before anything is read.
    pub async fn envelope<C: Credentials>(
        &self,
        registry: &Registry,
        credentials: &C,
    ) -> Result<Envelope, CredentialsFault> {
        if let Err(code) = self.check_version(registry.min_version()) {
            return Ok(Envelope::Refused(code));
        }

        let sent = SentCredentials::new(self.headers);
        let Some(principal) = sent.resolve(credentials).await? else {
            return Ok(Envelope::Refused(ErrorCode::Unauthenticated));
        };
        Ok(Envelope::Served(principal))
    }

    // A JSON safe integer, or `malformed`; below `min_schema`, a negative one included, `upgrade-required`.
    pub fn check_version(&self, min_schema: u64) -> Result<(), ErrorCode> {
        let Some(version) = self.schema else {
            return Err(ErrorCode::Malformed);
        };
        let digits = version.strip_prefix('-').unwrap_or(version);
        let integer = match digits.as_bytes() {
            [b'0'] => true,
            [b'1'..=b'9', rest @ ..] => rest.iter().all(u8::is_ascii_digit),
            _ => false,
        };
        if !integer {
            return Err(ErrorCode::Malformed);
        }

        let safe =
            digits.parse::<u64>().ok().filter(|magnitude| *magnitude <= Number::MAX_SAFE_COUNT);
        let Some(magnitude) = safe else {
            return Err(ErrorCode::Malformed);
        };
        let negative = digits.len() < version.len() && magnitude > 0;
        if negative || magnitude < min_schema {
            return Err(ErrorCode::UpgradeRequired);
        }
        Ok(())
    }
}

// What a request's version and credential make of it: served as its principal, or refused with a code.
#[derive(Debug, PartialEq, Eq)]
pub enum Envelope {
    Served(Principal),
    Refused(ErrorCode),
}

impl Envelope {
    pub fn principal(self) -> Result<Principal, ErrorCode> {
        match self {
            Self::Served(principal) => Ok(principal),
            Self::Refused(code) => Err(code),
        }
    }

    // A push is never served anonymous: one with no credential is refused as one whose credential serves no one.
    pub fn sessions(self) -> Result<Sessions, ErrorCode> {
        match self.principal()? {
            Principal::Account(sessions) => Ok(sessions),
            Principal::Anonymous => Err(ErrorCode::Unauthenticated),
        }
    }
}

// Every Authorization header and session cookie; another shape, two of a kind or non-UTF-8 resolves to no one.
#[derive(Debug, PartialEq, Eq)]
pub enum SentCredentials {
    None,
    Unresolvable,
    Bearer(Box<str>),
    Cookie(Box<str>),
    Both { cookie: Box<str>, bearer: Box<str> },
}

impl SentCredentials {
    pub const SESSION_COOKIE: &str = "wm_session";
    const BEARER: &[u8] = b"bearer ";
    const TOKEN_MARKS: &[u8] = b"-._~+/";

    // ASCII case-folded names, space and tab trimmed; `Bearer` takes an RFC 6750 b64token, a cookie its raw value.
    pub fn new(headers: &[(&str, &[u8])]) -> Self {
        let (bearers, cookies) = Self::read(headers);

        match (bearers.as_slice(), cookies.as_slice()) {
            ([], []) => Self::None,
            ([Some(bearer)], []) => Self::Bearer(Box::from(*bearer)),
            ([], [Some(cookie)]) => Self::Cookie(Box::from(*cookie)),
            ([Some(bearer)], [Some(cookie)]) => Self::Both {
                cookie: Box::from(*cookie),
                bearer: Box::from(*bearer),
            },
            (_, _) => Self::Unresolvable,
        }
    }

    // Every token sent, even among credentials that together resolve to no one: a sign-out ends the session of each.
    pub fn tokens<'h>(headers: &[(&str, &'h [u8])]) -> Vec<&'h str> {
        let (bearers, cookies) = Self::read(headers);
        bearers.into_iter().chain(cookies).flatten().collect()
    }

    // The bearers and the session cookies in the order sent, none where one's shape carries no token.
    fn read<'h>(headers: &[(&str, &'h [u8])]) -> (Vec<Option<&'h str>>, Vec<Option<&'h str>>) {
        let mut bearers = Vec::new();
        let mut cookies = Vec::new();

        for &(name, value) in headers {
            let value = Self::trimmed(value);
            if name.eq_ignore_ascii_case("authorization") {
                let scheme = value.get(..Self::BEARER.len());
                let token = value.get(Self::BEARER.len()..).unwrap_or_default();
                let marks = token
                    .iter()
                    .take_while(|byte| {
                        byte.is_ascii_alphanumeric() || Self::TOKEN_MARKS.contains(byte)
                    })
                    .count();
                let (_, padding) = token.split_at(marks);
                let bearer = scheme.is_some_and(|scheme| scheme.eq_ignore_ascii_case(Self::BEARER))
                    && marks > 0
                    && padding.iter().all(|&byte| byte == b'=');
                bearers.push(str::from_utf8(token).ok().filter(|_| bearer));
            }
            if !name.eq_ignore_ascii_case("cookie") {
                continue;
            }

            for piece in value.split(|&byte| byte == b';') {
                let mut parts = piece.splitn(2, |&byte| byte == b'=');
                let cookie = Self::trimmed(parts.next().unwrap_or_default());
                let token = Self::trimmed(parts.next().unwrap_or_default());
                if cookie != Self::SESSION_COOKIE.as_bytes() {
                    continue;
                }
                cookies.push(str::from_utf8(token).ok().filter(|token| !token.is_empty()));
            }
        }

        (bearers, cookies)
    }

    // Anonymous with none sent; else the account its sessions all sign in; else none, a 401.
    pub async fn resolve<C: Credentials>(
        &self,
        credentials: &C,
    ) -> Result<Option<Principal>, CredentialsFault> {
        let (served, beside) = match self {
            Self::None => return Ok(Some(Principal::Anonymous)),
            Self::Unresolvable => return Ok(None),
            Self::Bearer(token) | Self::Cookie(token) => (token, None),
            Self::Both { cookie, bearer } => (cookie, Some(bearer)),
        };

        let Some(session) = credentials.resolve(&SessionToken::new(served)).await? else {
            return Ok(None);
        };
        let sessions = Sessions::new(session);
        let Some(beside) = beside else {
            return Ok(Some(Principal::Account(sessions)));
        };

        let Some(beside) = credentials.resolve(&SessionToken::new(beside)).await? else {
            return Ok(None);
        };
        Ok(sessions.with_beside(beside).map(Principal::Account))
    }

    // Space and tab are the only whitespace around field values (RFC 9110) and cookie names and values (RFC 6265).
    fn trimmed(mut value: &[u8]) -> &[u8] {
        while let [b' ' | b'\t', rest @ ..] = value {
            value = rest;
        }
        while let [rest @ .., b' ' | b'\t'] = value {
            value = rest;
        }
        value
    }
}

// The closed list of error codes an endpoint answers in its envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    Malformed,
    Unauthenticated,
    AccountMismatch,
    ReplicaForeign,
    ReplicaForked,
    Gap,
    RequestTooLarge,
    UpgradeRequired,
    Unavailable,
}

impl ErrorCode {
    pub fn status(self) -> HttpStatus {
        match self {
            Self::Malformed => HttpStatus(400),
            Self::Unauthenticated => HttpStatus(401),
            Self::AccountMismatch | Self::ReplicaForeign | Self::ReplicaForked | Self::Gap => {
                HttpStatus(409)
            }
            Self::RequestTooLarge => HttpStatus(413),
            Self::UpgradeRequired => HttpStatus(426),
            Self::Unavailable => HttpStatus(503),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::Unauthenticated => "unauthenticated",
            Self::AccountMismatch => "account-mismatch",
            Self::ReplicaForeign => "replica-foreign",
            Self::ReplicaForked => "replica-forked",
            Self::Gap => "gap",
            Self::RequestTooLarge => "request-too-large",
            Self::UpgradeRequired => "upgrade-required",
            Self::Unavailable => "unavailable",
        }
    }

    // How long its client waits before it sends the request again; of the rest, none is sent again as is.
    pub fn retry_after(self) -> Option<Duration> {
        match self {
            Self::Unavailable => Some(TRANSIENT_RETRY),
            Self::Malformed
            | Self::Unauthenticated
            | Self::AccountMismatch
            | Self::ReplicaForeign
            | Self::ReplicaForked
            | Self::Gap
            | Self::RequestTooLarge
            | Self::UpgradeRequired => None,
        }
    }
}

impl From<PushRequestError> for ErrorCode {
    fn from(error: PushRequestError) -> Self {
        match error {
            PushRequestError::TooManyIntents { .. } => Self::RequestTooLarge,
            PushRequestError::NotJson(_)
            | PushRequestError::NotAPush
            | PushRequestError::NotAReplica
            | PushRequestError::NotAnAccount
            | PushRequestError::NotAnAck
            | PushRequestError::NotIntents
            | PushRequestError::NotAnIntent { .. } => Self::Malformed,
        }
    }
}

// The HTTP status an answer carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpStatus(u16);

impl HttpStatus {
    pub const OK: Self = Self(200);

    pub fn get(self) -> u16 {
        self.0
    }
}

// An endpoint's answer: the code it is refused with, if it is, and its body written once, in jcs order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    refusal: Option<ErrorCode>,
    body: Canonical,
}

impl Answer {
    pub fn ok(body: Canonical) -> Self {
        Self {
            refusal: None,
            body,
        }
    }

    // Refused before anyone was served, by version or credential: a 401 carries `as: null`, the rest no `as`.
    pub fn refused(code: ErrorCode, epoch: &Epoch, server_time: EpochMs) -> Self {
        let mut body = ObjectWriter::new();
        match code {
            ErrorCode::Unauthenticated => body.null("as"),
            ErrorCode::Malformed
            | ErrorCode::AccountMismatch
            | ErrorCode::ReplicaForeign
            | ErrorCode::ReplicaForked
            | ErrorCode::Gap
            | ErrorCode::RequestTooLarge
            | ErrorCode::UpgradeRequired
            | ErrorCode::Unavailable => {}
        }
        body.str("epoch", epoch.as_str());
        body.str("error", code.name());
        if let Some(after) = code.retry_after() {
            body.millis("retryAfterMs", after);
        }
        body.count("serverTime", server_time.get());

        Self {
            refusal: Some(code),
            body: body.finish(),
        }
    }

    // Refused once served as `served`: `{as, epoch, error, retryAfterMs?, serverTime}`.
    pub fn error(
        code: ErrorCode,
        served: Option<&AccountId>,
        epoch: &Epoch,
        server_time: EpochMs,
    ) -> Self {
        let mut body = ObjectWriter::new();
        body.str_or_null("as", served.map(AccountId::as_str));
        body.str("epoch", epoch.as_str());
        body.str("error", code.name());
        if let Some(after) = code.retry_after() {
            body.millis("retryAfterMs", after);
        }
        body.count("serverTime", server_time.get());

        Self {
            refusal: Some(code),
            body: body.finish(),
        }
    }

    pub fn refusal(&self) -> Option<ErrorCode> {
        self.refusal
    }

    pub fn status(&self) -> HttpStatus {
        self.refusal.map_or(HttpStatus::OK, ErrorCode::status)
    }

    pub fn body(&self) -> &Canonical {
        &self.body
    }

    pub fn into_body(self) -> Canonical {
        self.body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_resolve_only_as_one_bearer_b64token_and_one_session_cookie_naming_one_account() {
        let requests: [&[(&str, &str)]; 11] = [
            &[("Accept", "application/json")],
            &[("authorization", " Bearer john-phone==\t")],
            &[("Cookie", "theme=dark;\t wm_session = john-web ")],
            &[
                ("Authorization", "bEARER john-phone"),
                ("Cookie", "wm_session=john-web"),
            ],
            &[("Authorization", "Bearer  john-phone")],
            &[("Authorization", "Bearer john\u{a0}phone")],
            &[("Authorization", "Bearer john=phone")],
            &[("Authorization", "Basic am9objpkb2U=")],
            &[("Cookie", "wm_session=john-web; wm_session=john-web")],
            &[("Cookie", "wm_session")],
            &[("Coo\u{212a}ie", "wm_session=john-web")],
        ];

        let sent = requests.map(|request| {
            let lines: Vec<(&str, &[u8])> =
                request.iter().map(|&(name, value)| (name, value.as_bytes())).collect();
            SentCredentials::new(&lines)
        });

        assert_eq!(
            sent,
            [
                SentCredentials::None,
                SentCredentials::Bearer("john-phone==".into()),
                SentCredentials::Cookie("john-web".into()),
                SentCredentials::Both {
                    cookie: "john-web".into(),
                    bearer: "john-phone".into()
                },
                SentCredentials::Unresolvable,
                SentCredentials::Unresolvable,
                SentCredentials::Unresolvable,
                SentCredentials::Unresolvable,
                SentCredentials::Unresolvable,
                SentCredentials::Unresolvable,
                SentCredentials::None,
            ]
        );
    }

    #[test]
    fn every_token_is_told_even_where_two_cookies_resolve_to_no_one() {
        let headers: [(&str, &[u8]); 2] = [
            (
                "Cookie",
                b"wm_session=john-web; wm_session=john-old; wm_session",
            ),
            ("Authorization", b"Bearer john-phone"),
        ];

        assert_eq!(
            SentCredentials::new(&headers),
            SentCredentials::Unresolvable
        );
        assert_eq!(
            SentCredentials::tokens(&headers),
            ["john-phone", "john-web", "john-old"]
        );
    }

    #[test]
    fn a_credential_that_is_not_utf8_resolves_to_no_one_and_is_never_taken_for_none() {
        let requests: [&[(&str, &[u8])]; 3] = [
            &[("Authorization", b"Bearer john-\xffphone".as_slice())],
            &[("Cookie", b"wm_session=john-\xffweb".as_slice())],
            &[("Cookie", b"theme=\xff; wm_session=john-web".as_slice())],
        ];

        let sent = requests.map(SentCredentials::new);

        assert_eq!(
            sent,
            [
                SentCredentials::Unresolvable,
                SentCredentials::Unresolvable,
                SentCredentials::Cookie("john-web".into()),
            ]
        );
    }
}
