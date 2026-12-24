use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::num::NonZeroU16;

use axum::http::HeaderValue;
use sync_core::limits::ByteCount;
use url::{Host, Url};

// The environment as the process was given it: one set empty is unset, one not UTF-8 refused, never altered.
pub struct Variables(BTreeMap<OsString, OsString>);

impl Variables {
    pub fn new(variables: BTreeMap<OsString, OsString>) -> Self {
        Self(variables)
    }

    pub fn optional(&self, name: &str) -> Result<Option<&str>, VariableError> {
        let Some(value) = self.0.get(OsStr::new(name)) else {
            return Ok(None);
        };

        let value = value.to_str().ok_or_else(|| VariableError::NotUnicode(name.to_owned()))?;
        Ok(Some(value).filter(|value| !value.is_empty()))
    }

    pub fn required(&self, name: &str) -> Result<&str, VariableError> {
        self.optional(name)?.ok_or_else(|| VariableError::Missing(name.to_owned()))
    }

    // A count above 0, or `default` where the variable is unset.
    pub fn count(&self, name: &str, default: NonZeroU16) -> Result<NonZeroU16, VariableError> {
        let Some(value) = self.optional(name)? else {
            return Ok(default);
        };

        value.parse().map_err(|_| VariableError::NotACount(name.to_owned()))
    }

    pub fn mebibytes(&self, name: &str, default: NonZeroU16) -> Result<ByteCount, VariableError> {
        let mebibytes = self.count(name, default)?;
        Ok(ByteCount::new(usize::from(mebibytes.get()) * 1_048_576))
    }

    // Where a service beside this one listens, under which this one names the doors it asks.
    pub fn service_url(&self, name: &str) -> Result<Url, VariableError> {
        Self::parsed_service_url(name, self.required(name)?)
    }

    // The same of one part of a variable that lists several.
    pub fn parsed_service_url(name: &str, value: &str) -> Result<Url, VariableError> {
        let refused = || VariableError::NotAServiceUrl(name.to_owned());

        let url = Url::parse(value).map_err(|_| refused())?;
        let is_listener = matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none()
            && url.username().is_empty()
            && url.password().is_none();
        if !is_listener {
            return Err(refused());
        }

        Ok(url)
    }
}

// A variable the process cannot start by, named with what it must hold. No value is repeated: some are secrets.
#[derive(Debug)]
pub enum VariableError {
    Missing(String),
    NotUnicode(String),
    NotAListenAddress { variable: String, such_as: String },
    NotACount(String),
    NotAnOrigin(String),
    NotAServiceUrl(String),
    NotADsn(String),
}

impl fmt::Display for VariableError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(variable) => write!(formatter, "{variable} is not set"),
            Self::NotUnicode(variable) => {
                write!(formatter, "{variable} holds bytes that are not UTF-8")
            }
            Self::NotAListenAddress { variable, such_as } => {
                write!(
                    formatter,
                    "{variable} is not a host and a port, such as {such_as}"
                )
            }
            Self::NotACount(variable) => {
                write!(formatter, "{variable} is not a whole number above 0")
            }
            Self::NotAnOrigin(variable) => write!(
                formatter,
                "{variable} names something other than an origin as a browser sends it: a scheme, a lowercase \
                 host and a port at most, such as https://windmill.works"
            ),
            Self::NotAServiceUrl(variable) => write!(
                formatter,
                "{variable} is not a service beside this one as http or https, a host and a port at most, such \
                 as http://server:8081"
            ),
            Self::NotADsn(variable) => write!(formatter, "{variable} is not a Sentry DSN"),
        }
    }
}

impl Error for VariableError {}

// Where a listener binds, a host and a port: its host is an IP, or a name on the container's network, resolved as it binds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenAddress(String);

impl ListenAddress {
    // None where the value is no host and port.
    pub fn new(value: &str) -> Option<Self> {
        let (host, port) = value.rsplit_once(':')?;
        Host::parse(host).ok()?;
        port.parse::<u16>().ok()?;

        Some(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// An origin spelled as a browser spells its own, held as its text and as the header value that names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebOrigin {
    text: String,
    header: HeaderValue,
}

impl WebOrigin {
    // Refused unless the value, its trailing slash aside, is the origin's own serialization.
    pub fn new(variable: &str, value: &str) -> Result<Self, VariableError> {
        let refused = || VariableError::NotAnOrigin(variable.to_owned());

        let named = value.trim_end_matches('/');
        let url = Url::parse(named).map_err(|_| refused())?;
        if url.origin().ascii_serialization() != named {
            return Err(refused());
        }
        let header = HeaderValue::from_str(named).map_err(|_| refused())?;

        Ok(Self {
            text: named.to_owned(),
            header,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn header(&self) -> &HeaderValue {
        &self.header
    }
}
