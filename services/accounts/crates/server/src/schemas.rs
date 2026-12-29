use axum::body::Bytes;
use axum::extract::{FromRequest, Request};
use axum::response::{IntoResponse, Response};
use domain::account::Account;
use domain::door::{Door, Provider};
use domain::session::{Session, SessionId};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// A body its door reads by fields that may be missing: one that is not what the door takes has none of them.
pub struct Fields<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned + Default> FromRequest<S> for Fields<T> {
    type Rejection = Response;

    async fn from_request(request: Request, state: &S) -> Result<Self, Response> {
        let body = Bytes::from_request(request, state).await;
        let body = body.map_err(IntoResponse::into_response)?;

        Ok(Self(serde_json::from_slice(&body).unwrap_or_default()))
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MagicLinkIn {
    pub email: Option<String>,
    pub fork_of: Option<String>,
    pub door: Option<String>,
}

#[derive(Serialize)]
pub struct MailSentOut {
    pub status: &'static str,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyIn {
    pub token: Option<String>,
    pub session_transport: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyCodeIn {
    pub email: Option<String>,
    pub code: Option<String>,
    pub apple_ticket: Option<String>,
    pub session_transport: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleCodeIn {
    pub authorization_code: Option<String>,
    // Apple tells a name once, at a person's first sign-in here.
    pub name: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleTokenIn {
    pub identity_token: Option<String>,
    pub nonce: Option<String>,
    pub authorization_code: Option<String>,
    pub name: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketIn {
    pub apple_ticket: Option<String>,
}

#[derive(Default, Deserialize)]
pub struct RenameIn {
    pub name: Option<String>,
}

#[derive(Serialize)]
pub struct UserOut {
    id: Uuid,
    email: String,
    name: String,
}

impl From<&Account> for UserOut {
    fn from(account: &Account) -> Self {
        Self {
            id: account.id().uuid(),
            email: account.email().as_str().to_owned(),
            name: account.name().as_str().to_owned(),
        }
    }
}

#[derive(Serialize)]
pub struct AccountOut {
    pub user: UserOut,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedInOut {
    pub user: UserOut,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apple_attached: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleSignInOut {
    pub user: UserOut,
    pub session: String,
    pub created: bool,
    pub private_email: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketOut {
    pub apple_ticket: String,
    pub expires_at: i64,
}

#[derive(Serialize)]
pub struct AttachedOut {
    pub user: UserOut,
    pub attached: bool,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SignInMethodOut {
    Email { email: String },
    Google { email: String },
    Apple { email: String, relay: bool },
}

impl From<Door> for SignInMethodOut {
    fn from(door: Door) -> Self {
        let email = door.address().email().as_str().to_owned();
        match door.provider() {
            Provider::Google => Self::Google { email },
            Provider::Apple => Self::Apple {
                email,
                relay: door.address().is_relay(),
            },
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeOut {
    user: UserOut,
    sign_in_methods: Vec<SignInMethodOut>,
    session: Uuid,
    roadmap_replica: Option<String>,
    gym_replica: Option<String>,
    journal_replica: Option<String>,
}

impl MeOut {
    // The mail opens every account, so it leads the list.
    pub fn new(account: &Account, session: &Session, doors: Vec<Door>) -> Self {
        let mail = SignInMethodOut::Email {
            email: account.email().as_str().to_owned(),
        };
        let replicas = session.replicas().clone();

        Self {
            user: UserOut::from(account),
            sign_in_methods: [mail]
                .into_iter()
                .chain(doors.into_iter().map(SignInMethodOut::from))
                .collect(),
            session: session.id().uuid(),
            roadmap_replica: replicas.roadmap,
            gym_replica: replicas.gym,
            journal_replica: replicas.journal,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOut {
    id: Uuid,
    user_agent: String,
    last_seen_ms: i64,
    created_ms: i64,
    current: bool,
}

impl SessionOut {
    pub fn new(session: &Session, current: SessionId) -> Self {
        Self {
            id: session.id().uuid(),
            user_agent: session.user_agent().as_str().to_owned(),
            last_seen_ms: session.last_seen_at().get(),
            created_ms: session.created_at().get(),
            current: session.id() == current,
        }
    }
}

#[derive(Serialize)]
pub struct SessionsOut {
    pub sessions: Vec<SessionOut>,
}
