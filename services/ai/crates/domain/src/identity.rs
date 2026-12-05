use crate::{StaticCode, codes::labels};

#[derive(Clone, PartialEq, Eq)]
pub enum Principal {
    Installation(String),
    Account(String),
}

impl Principal {
    pub fn valid_id(id: &str) -> bool {
        !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
    }

    pub fn new(kind: &str, id: String) -> Result<Self, StaticCode> {
        if !Self::valid_id(&id) {
            return Err(StaticCode::InvalidRequest);
        }
        match kind {
            "installation" => Ok(Self::Installation(id)),
            "account" => Ok(Self::Account(id)),
            _ => Err(StaticCode::InvalidRequest),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Installation(_) => "installation",
            Self::Account(_) => "account",
        }
    }
    pub fn id(&self) -> &str {
        match self {
            Self::Installation(id) | Self::Account(id) => id,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct CallerId(String);

impl CallerId {
    pub fn new(value: String) -> Result<Self, StaticCode> {
        if !(22..=64).contains(&value.len())
            || !value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return Err(StaticCode::InvalidRequest);
        }
        Ok(Self(value))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Attempt(String);

impl Attempt {
    pub fn new(token: String) -> Self {
        Self(token)
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    None,
    One,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    Ios,
    Android,
    Web,
    Server,
}

labels!(Plan, Plan::None => "none", Plan::One => "one");
labels!(Client, Client::Ios => "ios", Client::Android => "android", Client::Web => "web", Client::Server => "server");

#[derive(Clone)]
pub struct Identity {
    pub principal: Principal,
    pub plan: Plan,
    pub owner_grant: bool,
    pub installation: Option<String>,
    pub client: Client,
}

impl Identity {
    pub fn background(&self) -> bool {
        self.client == Client::Server
    }

    pub fn binding(&self) -> Result<Option<&str>, StaticCode> {
        let (Some(_), Some(installation)) = (self.person_account(), &self.installation) else {
            return Ok(None);
        };
        Principal::new("installation", installation.clone())?;
        Ok(Some(installation))
    }

    pub fn owner_grant_account(&self) -> Option<&str> {
        self.person_account()
            .filter(|_| self.owner_grant && self.plan == Plan::One)
    }

    fn person_account(&self) -> Option<&str> {
        match &self.principal {
            Principal::Account(account) if !self.background() => Some(account),
            _ => None,
        }
    }

    pub fn named_principals(&self) -> Vec<Principal> {
        match (&self.principal, &self.installation) {
            (Principal::Account(_), Some(installation)) => vec![
                self.principal.clone(),
                Principal::Installation(installation.clone()),
            ],
            _ => vec![self.principal.clone()],
        }
    }
}
