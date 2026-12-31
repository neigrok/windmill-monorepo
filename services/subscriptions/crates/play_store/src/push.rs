use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use domain::StoreTransactionId;
use reqwest::Url;
use serde::Deserialize;

use crate::google_keys::{GoogleKeys, KeyFailure};
use crate::purchase::{PurchaseToken, WINDMILL_PACKAGE};

// Google writes its own name either way.
const ISSUERS: [&str; 2] = ["https://accounts.google.com", "accounts.google.com"];

// Google numbers its messages; a longer id than this is none of its.
const MESSAGE_ID_MAX_LENGTH: usize = 128;

// What tells our own subscription's messages from anybody else's: whom Google writes to, as whom it signs in, and the
// subscription it sends for. The deployment sets all three, since none of them is the app's (§8a).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushIdentity {
    pub audience: String,
    pub service_account: String,
    pub subscription: String,
}

// §5.1 step 2 for Google Play. Google signs no message; it signs in with a token of its own at each delivery, so what
// proves a message is who brought it.
pub struct PushVerifier {
    identity: PushIdentity,
    keys: GoogleKeys,
}

// One message as our subscription delivered it: Google's own id for it, and what it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub subject: Subject,
}

// A message says that something changed, never how it stands now: a reading of the purchase says that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    Purchase {
        token: PurchaseToken,
    },
    // Google gave the money of one order back, which may be an earlier one than the purchase's latest.
    GivenBack {
        token: PurchaseToken,
        order: StoreTransactionId,
    },
    // The console's own message, sent to see that the way works.
    Test,
    Unsupported(UnsupportedSubject),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnsupportedSubject {
    OneTimeProduct,
    Unknown,
}

impl UnsupportedSubject {
    pub fn code(self) -> &'static str {
        match self {
            UnsupportedSubject::OneTimeProduct => "play_one_time_product",
            UnsupportedSubject::Unknown => "play_unknown_type",
        }
    }
}

// Why a delivery is not our subscription's, as a code the log may carry; the answer names none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Token,
    Algorithm,
    UnknownKey,
    Signature,
    Issuer,
    Audience,
    ServiceAccount,
    Expired,
    Body,
    Subscription,
    Package,
}

impl Refusal {
    pub fn code(self) -> &'static str {
        match self {
            Refusal::Token => "play_token",
            Refusal::Algorithm => "play_algorithm",
            Refusal::UnknownKey => "play_unknown_key",
            Refusal::Signature => "play_signature",
            Refusal::Issuer => "play_issuer",
            Refusal::Audience => "play_audience",
            Refusal::ServiceAccount => "play_service_account",
            Refusal::Expired => "play_expired",
            Refusal::Body => "play_body",
            Refusal::Subscription => "play_subscription",
            Refusal::Package => "play_package",
        }
    }

    // Whether Google's signature held: what follows it is a deployment that is not set up as it should be, rather than
    // a stranger at the door.
    pub fn after_signature(self) -> bool {
        match self {
            Refusal::Token | Refusal::Algorithm | Refusal::UnknownKey | Refusal::Signature => false,
            Refusal::Issuer
            | Refusal::Audience
            | Refusal::ServiceAccount
            | Refusal::Expired
            | Refusal::Body
            | Refusal::Subscription
            | Refusal::Package => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unproven {
    Refused(Refusal),
    // Google's keys could not be read, so nobody knows yet: the message has to come again.
    KeysUnreachable,
}

impl PushVerifier {
    pub fn new(identity: PushIdentity, keys_url: Url) -> PushVerifier {
        PushVerifier {
            identity,
            keys: GoogleKeys::new(keys_url),
        }
    }

    // The token first and whole, then the message: a stranger's body is not read.
    pub async fn verify(
        &self,
        bearer: Option<&str>,
        body: &str,
        now: SystemTime,
    ) -> Result<Message, Unproven> {
        let refused = |refusal| Err(Unproven::Refused(refusal));
        let Some(token) = bearer else {
            return refused(Refusal::Token);
        };
        let mut parts = token.split('.');
        let (Some(header_part), Some(claims_part), Some(signature_part), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return refused(Refusal::Token);
        };
        let header = URL_SAFE_NO_PAD
            .decode(header_part)
            .ok()
            .and_then(|json| serde_json::from_slice::<Header>(&json).ok());
        let claims = URL_SAFE_NO_PAD
            .decode(claims_part)
            .ok()
            .and_then(|json| serde_json::from_slice::<Claims>(&json).ok());
        let signature = URL_SAFE_NO_PAD.decode(signature_part).ok();
        let (Some(header), Some(claims), Some(signature)) = (header, claims, signature) else {
            return refused(Refusal::Token);
        };
        if header.alg != "RS256" {
            return refused(Refusal::Algorithm);
        }

        let signed = &token[..header_part.len() + 1 + claims_part.len()];
        self.keys
            .verify(&header.kid, signed.as_bytes(), &signature, now)
            .await
            .map_err(|failure| match failure {
                KeyFailure::Unknown => Unproven::Refused(Refusal::UnknownKey),
                KeyFailure::Signature => Unproven::Refused(Refusal::Signature),
                KeyFailure::Unreachable => Unproven::KeysUnreachable,
            })?;

        if !ISSUERS.contains(&claims.iss.as_str()) {
            return refused(Refusal::Issuer);
        }
        if claims.aud != self.identity.audience {
            return refused(Refusal::Audience);
        }
        if claims.email != self.identity.service_account || !claims.email_verified {
            return refused(Refusal::ServiceAccount);
        }
        let seconds = now
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        if claims.exp <= seconds {
            return refused(Refusal::Expired);
        }

        let (message, subscription) = read(body).map_err(Unproven::Refused)?;
        if subscription != self.identity.subscription {
            return refused(Refusal::Subscription);
        }
        Ok(message)
    }
}

impl Message {
    // A message the inbox keeps, whose proof held when it was kept: the token that brought it is long over.
    pub fn kept(body: &str) -> Result<Message, Refusal> {
        read(body).map(|(message, _)| message)
    }
}

// What Google Pub/Sub posts, and Google Play's own notification inside it.
fn read(body: &str) -> Result<(Message, String), Refusal> {
    let delivery: Delivery = serde_json::from_str(body).map_err(|_| Refusal::Body)?;
    let id = delivery.message.message_id;
    if id.is_empty()
        || id.len() > MESSAGE_ID_MAX_LENGTH
        || !id.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(Refusal::Body);
    }
    let notification: DeveloperNotification = STANDARD
        .decode(&delivery.message.data)
        .ok()
        .and_then(|json| serde_json::from_slice(&json).ok())
        .ok_or(Refusal::Body)?;
    if notification.package_name != WINDMILL_PACKAGE {
        return Err(Refusal::Package);
    }

    let subject = match notification {
        DeveloperNotification {
            subscription_notification: Some(changed),
            ..
        } => Subject::Purchase {
            token: changed.purchase_token,
        },
        DeveloperNotification {
            voided_purchase_notification: Some(voided),
            ..
        } if voided.product_type == VoidedPurchase::SUBSCRIPTION => Subject::GivenBack {
            token: voided.purchase_token,
            order: StoreTransactionId::new(voided.order_id),
        },
        DeveloperNotification {
            test_notification: Some(_),
            ..
        } => Subject::Test,
        DeveloperNotification {
            one_time_product_notification: Some(_),
            ..
        }
        | DeveloperNotification {
            voided_purchase_notification: Some(_),
            ..
        } => Subject::Unsupported(UnsupportedSubject::OneTimeProduct),
        DeveloperNotification { .. } => Subject::Unsupported(UnsupportedSubject::Unknown),
    };
    Ok((Message { id, subject }, delivery.subscription))
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    kid: String,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    email_verified: bool,
    exp: u64,
}

#[derive(Deserialize)]
struct Delivery {
    message: PubsubMessage,
    subscription: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PubsubMessage {
    message_id: String,
    data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeveloperNotification {
    package_name: String,
    subscription_notification: Option<ChangedPurchase>,
    voided_purchase_notification: Option<VoidedPurchase>,
    one_time_product_notification: Option<serde_json::Value>,
    test_notification: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChangedPurchase {
    purchase_token: PurchaseToken,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VoidedPurchase {
    purchase_token: PurchaseToken,
    order_id: String,
    product_type: i64,
}

impl VoidedPurchase {
    const SUBSCRIPTION: i64 = 1;
}
