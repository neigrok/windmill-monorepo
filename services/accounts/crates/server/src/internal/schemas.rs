use domain::account::Owners;
use domain::credential::{Audience, Credential};
use domain::owed::ProductService;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Deserialize)]
pub struct SentTokenIn {
    pub token: String,
    pub audience: AudienceIn,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudienceIn {
    App,
    Mcp,
}

impl From<AudienceIn> for Audience {
    fn from(audience: AudienceIn) -> Self {
        match audience {
            AudienceIn::App => Self::App,
            AudienceIn::Mcp => Self::Mcp,
        }
    }
}

#[derive(Deserialize)]
pub struct ReplicaIn {
    pub replica: String,
}

#[derive(Deserialize)]
pub struct BackgroundPassIn {
    pub account: String,
    pub feature: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundPassOut {
    pub pass: String,
    pub expires_at: i64,
}

#[derive(Serialize)]
pub struct RefusalOut {
    pub code: &'static str,
}

#[derive(Serialize)]
pub struct HealthOut {
    pub status: &'static str,
}

#[derive(Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CredentialOut {
    Unknown,
    Session {
        id: Uuid,
        account: Uuid,
        expires_at: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<bool>,
    },
    McpKey {
        id: Uuid,
        account: Uuid,
        #[serde(skip_serializing_if = "Option::is_none")]
        expires_at: Option<i64>,
        grants: Vec<String>,
        name: String,
    },
    OauthToken {
        id: Uuid,
        account: Uuid,
        expires_at: i64,
        grants: Vec<String>,
        name: String,
    },
}

impl CredentialOut {
    // A service is told the grants on its own product, and journal alone whether the person is an owner.
    pub fn new(credential: &Credential, asker: ProductService, owners: &Owners) -> Self {
        match credential {
            Credential::Session(signed_in) => Self::Session {
                id: signed_in.session().id().uuid(),
                account: signed_in.account().id().uuid(),
                expires_at: signed_in.session().expires_at().get(),
                owner: match asker {
                    ProductService::Journal => Some(owners.contains(signed_in.account().email())),
                    ProductService::Roadmap | ProductService::Gym => None,
                },
            },
            Credential::Key(key) => Self::McpKey {
                id: key.id().uuid(),
                account: key.account().uuid(),
                expires_at: key.expires_at().map(|expires_at| expires_at.get()),
                grants: key.scope().words_on(asker),
                name: key.name().as_str().to_owned(),
            },
            Credential::Access(access) => Self::OauthToken {
                id: access.connection().uuid(),
                account: access.account().uuid(),
                expires_at: access.expires_at().get(),
                grants: access.scope().words_on(asker),
                name: access.name().to_owned(),
            },
        }
    }
}
