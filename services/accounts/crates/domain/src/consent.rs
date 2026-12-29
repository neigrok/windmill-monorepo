use std::time::Duration;

use base64::Engine as _;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use sha2::{Digest as _, Sha256};

use crate::account::AccountId;
use crate::agent_client::{AgentClient, ClientId, RedirectUri};
use crate::caller::SignedIn;
use crate::clock::EpochMillis;
use crate::secrets::Digest;
use crate::tool_scope::{McpResource, ToolScope};

// What an agent shows as it asks, the hash of a secret it keeps until it comes for its tokens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Challenge(String);

impl Challenge {
    const LETTERS: usize = 43;

    pub fn new(verifier: &str) -> Self {
        Self(BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verifier)))
    }

    // None unless it is spelled as a SHA-256 is, since no verifier would ever answer it.
    pub fn parse(sent: &str) -> Option<Self> {
        let is_spelled = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
        let is_whole = sent.len() == Self::LETTERS && sent.bytes().all(is_spelled);
        is_whole.then(|| Self(sent.to_owned()))
    }

    pub fn stored(challenge: String) -> Self {
        Self(challenge)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// What an agent asks its person for, as it was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsentRequest {
    pub client: String,
    pub redirect: String,
    pub response_type: String,
    pub challenge: String,
    pub challenge_method: String,
    pub resource: String,
    pub scope: String,
}

// Until the redirect is the client's, nothing is told there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsentRefused {
    UnknownClient,
    ForeignRedirect,
    ResponseType(RedirectUri),
    Challenge(RedirectUri),
    Resource(RedirectUri),
    Scope(RedirectUri),
}

// A request found whole, which a person may say yes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsentTerms {
    pub client: ClientId,
    pub redirect: RedirectUri,
    pub challenge: Challenge,
    pub scope: ToolScope,
}

impl ConsentRequest {
    pub const RESPONSE_TYPE: &str = "code";
    pub const CHALLENGE_METHOD: &str = "S256";

    pub fn terms(
        &self,
        client: Option<&AgentClient>,
        mcp: &McpResource,
    ) -> Result<ConsentTerms, ConsentRefused> {
        let client = client.ok_or(ConsentRefused::UnknownClient)?;
        let redirect = client.redirect(&self.redirect).ok_or(ConsentRefused::ForeignRedirect)?;
        if self.response_type != Self::RESPONSE_TYPE {
            return Err(ConsentRefused::ResponseType(redirect));
        }

        let challenge = Challenge::parse(&self.challenge)
            .filter(|_| self.challenge_method == Self::CHALLENGE_METHOD);
        let Some(challenge) = challenge else {
            return Err(ConsentRefused::Challenge(redirect));
        };
        if !mcp.is_asked_by(&self.resource) {
            return Err(ConsentRefused::Resource(redirect));
        }
        let Some(scope) = ToolScope::asked(&self.scope) else {
            return Err(ConsentRefused::Scope(redirect));
        };

        Ok(ConsentTerms {
            client: client.id().clone(),
            redirect,
            challenge,
            scope,
        })
    }
}

// How an agent comes for its tokens, as it was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeExchange {
    pub code: Digest,
    pub client: String,
    pub redirect: String,
    pub verifier: String,
}

// A person's yes, waiting for its agent. The first to bring the code spends it, and it ends with the session it was said in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Consent {
    code: Digest,
    client: ClientId,
    account: AccountId,
    session: Digest,
    redirect: String,
    challenge: Challenge,
    resource: String,
    scope: ToolScope,
    expires_at: EpochMillis,
}

impl Consent {
    pub const LIFETIME: Duration = Duration::from_secs(10 * 60);

    pub fn new(
        code: Digest,
        terms: ConsentTerms,
        signed_in: &SignedIn,
        mcp: &McpResource,
        now: EpochMillis,
    ) -> Self {
        Self {
            code,
            client: terms.client,
            account: signed_in.account().id(),
            session: signed_in.session().digest().clone(),
            redirect: terms.redirect.as_str().to_owned(),
            challenge: terms.challenge,
            resource: mcp.uri().to_owned(),
            scope: terms.scope,
            expires_at: now.after(Self::LIFETIME),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stored(
        code: Digest,
        client: ClientId,
        account: AccountId,
        session: Digest,
        redirect: String,
        challenge: Challenge,
        resource: String,
        scope: ToolScope,
        expires_at: EpochMillis,
    ) -> Self {
        Self {
            code,
            client,
            account,
            session,
            redirect,
            challenge,
            resource,
            scope,
            expires_at,
        }
    }

    pub fn code(&self) -> &Digest {
        &self.code
    }

    pub fn client(&self) -> &ClientId {
        &self.client
    }

    pub fn account(&self) -> AccountId {
        self.account
    }

    pub fn session(&self) -> &Digest {
        &self.session
    }

    pub fn redirect(&self) -> &str {
        &self.redirect
    }

    pub fn challenge(&self) -> &Challenge {
        &self.challenge
    }

    pub fn resource(&self) -> &str {
        &self.resource
    }

    pub fn scope(&self) -> &ToolScope {
        &self.scope
    }

    pub fn expires_at(&self) -> EpochMillis {
        self.expires_at
    }

    pub fn is_answered_by(&self, exchange: &CodeExchange, now: EpochMillis) -> bool {
        now < self.expires_at
            && self.client.as_str() == exchange.client
            && self.redirect == exchange.redirect
            && self.challenge == Challenge::new(&exchange.verifier)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_client::ClientName;

    #[test]
    fn a_request_is_whole_or_refused_by_its_first_fault() {
        let redirects = ["https://app.example/cb".to_owned()];
        let id = ClientId::parse("claude").unwrap();
        let client = AgentClient::new(id.clone(), &redirects, ClientName::new("Claude")).unwrap();
        let mcp = McpResource::new("https://windmill.example/mcp".to_owned());
        let whole = ConsentRequest {
            client: "claude".to_owned(),
            redirect: "https://app.example/cb".to_owned(),
            response_type: "code".to_owned(),
            challenge: Challenge::new("a verifier").as_str().to_owned(),
            challenge_method: "S256".to_owned(),
            resource: String::new(),
            scope: "gym:read".to_owned(),
        };
        let redirect = RedirectUri::parse("https://app.example/cb").unwrap();

        let foreign = ConsentRequest {
            redirect: "https://evil.example/cb".to_owned(),
            ..whole.clone()
        };
        let token = ConsentRequest {
            response_type: "token".to_owned(),
            ..whole.clone()
        };
        let plain = ConsentRequest {
            challenge_method: "plain".to_owned(),
            ..whole.clone()
        };
        let unanswerable = ConsentRequest {
            challenge: "a verifier".to_owned(),
            ..whole.clone()
        };
        let elsewhere = ConsentRequest {
            resource: "https://evil.example/mcp".to_owned(),
            ..whole.clone()
        };
        let nothing = ConsentRequest {
            scope: "journal:read".to_owned(),
            ..whole.clone()
        };

        assert_eq!(whole.terms(None, &mcp), Err(ConsentRefused::UnknownClient));
        assert_eq!(
            [foreign, token, plain, unanswerable, elsewhere, nothing]
                .map(|request| request.terms(Some(&client), &mcp).unwrap_err()),
            [
                ConsentRefused::ForeignRedirect,
                ConsentRefused::ResponseType(redirect.clone()),
                ConsentRefused::Challenge(redirect.clone()),
                ConsentRefused::Challenge(redirect.clone()),
                ConsentRefused::Resource(redirect.clone()),
                ConsentRefused::Scope(redirect.clone()),
            ]
        );
        assert_eq!(
            whole.terms(Some(&client), &mcp),
            Ok(ConsentTerms {
                client: id,
                redirect,
                challenge: Challenge::new("a verifier"),
                scope: ToolScope::stored("gym:read"),
            })
        );
    }

    // The example of RFC 7636, appendix B.
    #[test]
    fn a_challenge_is_the_hash_of_its_verifier() {
        let challenge = Challenge::new("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(
            challenge.as_str(),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
