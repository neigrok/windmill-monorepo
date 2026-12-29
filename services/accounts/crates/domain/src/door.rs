use crate::account::Email;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Apple,
    Google,
}

impl Provider {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "apple" => Some(Self::Apple),
            "google" => Some(Self::Google),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Apple => "apple",
            Self::Google => "google",
        }
    }
}

// A provider's identity that opens an account beside its mail, with the address it came in on, which opens nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Door {
    provider: Provider,
    email: Email,
    is_relay: bool,
}

impl Door {
    // Where Apple's Hide My Email sends a person's mail on from.
    const RELAY: &str = "@privaterelay.appleid.com";

    pub fn stored(provider: Provider, email: Email, is_relay: bool) -> Self {
        Self {
            is_relay: is_relay || email.as_str().ends_with(Self::RELAY),
            provider,
            email,
        }
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }

    pub fn email(&self) -> &Email {
        &self.email
    }

    pub fn is_relay(&self) -> bool {
        self.is_relay
    }
}
