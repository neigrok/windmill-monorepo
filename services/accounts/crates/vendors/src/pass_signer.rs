use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use domain::ai_pass::{PassClaims, PassPlan, PassSubject};
use serde::Serialize;
use uuid::Uuid;

// Whose AI service takes the passes. Each refuses the other's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassEnvironment {
    Production,
    Development,
}

impl PassEnvironment {
    pub const ALL: [Self; 2] = [Self::Production, Self::Development];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|environment| environment.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Production => "production",
            Self::Development => "development",
        }
    }
}

// Signs passes with Ed25519: `wm-pass.v1.<key id>.<claims>.<signature>`, which the AI service proves by the public key alone.
pub struct PassSigner {
    key: Ed25519KeyPair,
    key_id: String,
    environment: PassEnvironment,
}

impl PassSigner {
    // The public key of RFC 8032's first test, whose seed anyone can read.
    const PUBLISHED_KEY: &str = "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo";
    const TEST_ID: &str = "test-";
    const LONGEST_ID: usize = 32;

    // None unless the seed is 32 bytes in unpadded base64url. A key made for tests has a test's id and signs nothing for production.
    pub fn new(seed: &str, key_id: &str, environment: PassEnvironment) -> Option<Self> {
        let is_id = (1..=Self::LONGEST_ID).contains(&key_id.len())
            && key_id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        let seed = BASE64_URL_SAFE_NO_PAD.decode(seed).ok()?;
        let key = Ed25519KeyPair::from_seed_unchecked(&seed).ok()?;

        let is_published =
            BASE64_URL_SAFE_NO_PAD.encode(key.public_key().as_ref()) == Self::PUBLISHED_KEY;
        let is_test = key_id.starts_with(Self::TEST_ID);
        let is_fit = match environment {
            PassEnvironment::Production => !is_published && !is_test,
            PassEnvironment::Development => is_test || !is_published,
        };
        (is_id && is_fit).then(|| Self {
            key,
            key_id: key_id.to_owned(),
            environment,
        })
    }

    pub fn sign(&self, claims: &PassClaims) -> String {
        let claims = ClaimsOut::new(claims, self.environment);
        let Ok(claims) = serde_json::to_vec(&claims) else {
            unreachable!("claims are plain words and numbers");
        };

        let signed = format!(
            "wm-pass.v1.{}.{}",
            self.key_id,
            BASE64_URL_SAFE_NO_PAD.encode(claims)
        );
        let signature = BASE64_URL_SAFE_NO_PAD.encode(self.key.sign(signed.as_bytes()));
        format!("{signed}.{signature}")
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClaimsOut<'c> {
    aud: &'static str,
    env: &'static str,
    iat: i64,
    exp: i64,
    sub: SubjectOut<'c>,
    #[serde(skip_serializing_if = "Option::is_none")]
    plan: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner_grant: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    installation: Option<&'c str>,
    client: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum SubjectOut<'c> {
    Account(Uuid),
    Installation(&'c str),
}

impl<'c> ClaimsOut<'c> {
    fn new(claims: &'c PassClaims, environment: PassEnvironment) -> Self {
        let (sub, plan, installation) = match claims.subject() {
            PassSubject::Account {
                account,
                plan,
                installation,
            } => (
                SubjectOut::Account(account.uuid()),
                Some(*plan),
                installation.as_ref(),
            ),
            PassSubject::Installation(id) => (SubjectOut::Installation(id.as_str()), None, None),
        };

        Self {
            aud: "ai",
            env: environment.name(),
            iat: claims.issued_at().get(),
            exp: claims.expires_at().get(),
            sub,
            plan: plan.map(|plan| match plan {
                PassPlan::None => "none",
                PassPlan::One | PassPlan::OwnerGranted => "one",
            }),
            owner_grant: (plan == Some(PassPlan::OwnerGranted)).then_some(true),
            installation: installation.map(|id| id.as_str()),
            client: claims.client().name(),
        }
    }
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
    use domain::account::AccountId;
    use domain::ai_pass::PassClient;
    use domain::clock::EpochMillis;
    use domain::installation::InstallationId;
    use domain::secrets::Digest;
    use serde_json::{Value, json};

    use super::*;

    fn vectors() -> Value {
        let file = include_str!("../../../../../packages/api-contract/ai/passes/vectors.json");
        serde_json::from_str(file).unwrap()
    }

    #[test]
    fn a_pass_says_what_its_bearer_holds_and_is_proven_by_the_contracts_key() {
        let vectors = vectors();
        let word = |key: &str| vectors[key].as_str().unwrap();
        let signer = PassSigner::new(
            word("privateSeed"),
            word("kid"),
            PassEnvironment::Development,
        )
        .unwrap();
        let device = InstallationId::new(&Digest::stored("aa".to_owned()));
        let john = AccountId::new(Uuid::from_u128(1));
        let said = |subject: PassSubject, client: PassClient| {
            let claims = PassClaims::new(subject, client, EpochMillis::new(1_800_000_000_000));
            let pass = signer.sign(&claims);

            let (signed, signature) = pass.rsplit_once('.').unwrap();
            let public = BASE64_URL_SAFE_NO_PAD.decode(word("publicKey")).unwrap();
            let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).unwrap();
            UnparsedPublicKey::new(&ED25519, public).verify(signed.as_bytes(), &signature).unwrap();
            let claims = signed.strip_prefix("wm-pass.v1.test-rfc8032.").unwrap();
            let claims = BASE64_URL_SAFE_NO_PAD.decode(claims).unwrap();
            serde_json::from_slice::<Value>(&claims).unwrap()
        };

        let owner = PassSubject::Account {
            account: john,
            plan: PassPlan::OwnerGranted,
            installation: Some(device.clone()),
        };
        assert_eq!(
            said(owner, PassClient::Ios),
            json!({"aud": "ai", "env": "development", "iat": 1_800_000_000_000_i64, "exp": 1_800_000_600_000_i64,
                   "sub": {"account": john.uuid()}, "plan": "one", "ownerGrant": true,
                   "installation": "installation_aa", "client": "ios"})
        );
        assert_eq!(
            said(PassSubject::Installation(device), PassClient::Android),
            json!({"aud": "ai", "env": "development", "iat": 1_800_000_000_000_i64, "exp": 1_800_000_600_000_i64,
                   "sub": {"installation": "installation_aa"}, "client": "android"})
        );
    }

    #[test]
    fn a_key_anyone_can_read_signs_for_no_production() {
        let vectors = vectors();
        let published = vectors["privateSeed"].as_str().unwrap();
        let own = "A".repeat(43);
        let is_taken = |seed: &str, id: &str, environment: PassEnvironment| {
            PassSigner::new(seed, id, environment).is_some()
        };

        assert!(is_taken(&own, "key-1", PassEnvironment::Production));
        assert!(is_taken(published, "test-1", PassEnvironment::Development));
        assert!(!is_taken(published, "key-1", PassEnvironment::Production));
        assert!(!is_taken(published, "key-1", PassEnvironment::Development));
        assert!(!is_taken(&own, "test-1", PassEnvironment::Production));
        assert!(!is_taken(&own, "Key.1", PassEnvironment::Production));
        assert!(!is_taken("short", "key-1", PassEnvironment::Production));
    }
}
