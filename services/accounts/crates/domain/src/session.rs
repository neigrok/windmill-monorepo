use std::time::Duration;

use uuid::Uuid;

use crate::account::AccountId;
use crate::clock::EpochMillis;
use crate::owed::ProductService;
use crate::secrets::Digest;
use crate::version::Version;

// A session by the name its person and the product services know it, which opens nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionId(Uuid);

impl SessionId {
    pub fn new(id: Uuid) -> Self {
        Self(id)
    }

    pub fn uuid(self) -> Uuid {
        self.0
    }
}

// The device as its requests name it. An empty name tells nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserAgent(String);

impl UserAgent {
    pub fn new(name: String) -> Self {
        Self(name)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// A copy of a product's records on one device, by the name it pushes under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplicaId(String);

impl ReplicaId {
    pub fn parse(sent: &str) -> Option<Self> {
        let digits = sent.strip_prefix("rp_")?;
        let is_named = digits.len() == 32
            && digits.bytes().all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'));
        is_named.then(|| Self(sent.to_owned()))
    }

    pub fn stored(id: String) -> Self {
        Self(id)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// The replica a session last pushed each product for, none before its first push.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionReplicas {
    pub roadmap: Option<ReplicaId>,
    pub gym: Option<ReplicaId>,
    pub journal: Option<ReplicaId>,
}

// One device's stay in an account, for 90 days from its last use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    id: SessionId,
    digest: Digest,
    account: AccountId,
    user_agent: UserAgent,
    created_at: EpochMillis,
    last_seen_at: EpochMillis,
    expires_at: EpochMillis,
    replicas: SessionReplicas,
    version: Version,
}

impl Session {
    pub const LIFETIME: Duration = Duration::from_secs(90 * 24 * 60 * 60);

    pub fn new(
        id: SessionId,
        digest: Digest,
        account: AccountId,
        user_agent: UserAgent,
        now: EpochMillis,
    ) -> Self {
        Self {
            id,
            digest,
            account,
            user_agent,
            created_at: now,
            last_seen_at: now,
            expires_at: now.after(Self::LIFETIME),
            replicas: SessionReplicas::default(),
            version: Version::NEW,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stored(
        id: SessionId,
        digest: Digest,
        account: AccountId,
        user_agent: UserAgent,
        created_at: EpochMillis,
        last_seen_at: EpochMillis,
        expires_at: EpochMillis,
        replicas: SessionReplicas,
        version: Version,
    ) -> Self {
        Self {
            id,
            digest,
            account,
            user_agent,
            created_at,
            last_seen_at,
            expires_at,
            replicas,
            version,
        }
    }

    pub fn id(&self) -> SessionId {
        self.id
    }

    pub fn digest(&self) -> &Digest {
        &self.digest
    }

    pub fn account(&self) -> AccountId {
        self.account
    }

    pub fn user_agent(&self) -> &UserAgent {
        &self.user_agent
    }

    pub fn created_at(&self) -> EpochMillis {
        self.created_at
    }

    pub fn last_seen_at(&self) -> EpochMillis {
        self.last_seen_at
    }

    pub fn expires_at(&self) -> EpochMillis {
        self.expires_at
    }

    pub fn replicas(&self) -> &SessionReplicas {
        &self.replicas
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn is_live(&self, now: EpochMillis) -> bool {
        now < self.expires_at
    }

    // None where it pushed for that replica before.
    pub fn pushed(&self, service: ProductService, replica: &ReplicaId) -> Option<Self> {
        let mut replicas = self.replicas.clone();
        let kept = match service {
            ProductService::Roadmap => &mut replicas.roadmap,
            ProductService::Gym => &mut replicas.gym,
            ProductService::Journal => &mut replicas.journal,
        };
        if kept.as_ref() == Some(replica) {
            return None;
        }

        *kept = Some(replica.clone());
        Some(Self {
            replicas,
            ..self.clone()
        })
    }

    // None where this use changes nothing: the session is rolled forward already and the device goes by the same name.
    pub fn used(&self, user_agent: &UserAgent, now: EpochMillis) -> Option<Self> {
        let is_renamed = !user_agent.0.is_empty() && *user_agent != self.user_agent;
        let is_same_use = now < self.last_seen_at.after(EpochMillis::ONE_USE)
            && self.expires_at >= now.before(EpochMillis::ONE_USE).after(Self::LIFETIME);
        if is_same_use && !is_renamed {
            return None;
        }

        Some(Self {
            user_agent: if is_renamed {
                user_agent.clone()
            } else {
                self.user_agent.clone()
            },
            last_seen_at: now,
            expires_at: now.after(Self::LIFETIME),
            ..self.clone()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_use_rolls_a_session_forward_once_a_minute_or_when_its_device_is_renamed() {
        let start = EpochMillis::new(1_000_000);
        let phone = UserAgent::new("Phone".to_owned());
        let unnamed = UserAgent::new(String::new());
        let session = Session::new(
            SessionId::new(Uuid::from_u128(1)),
            Digest::new("john-phone"),
            AccountId::new(Uuid::from_u128(2)),
            phone.clone(),
            start,
        );
        let soon = start.after(Duration::from_secs(59));
        let later = start.after(Duration::from_secs(60));

        let used_later = session.used(&unnamed, later).unwrap();
        let renamed = session.used(&UserAgent::new("Phone 2".to_owned()), soon).unwrap();

        assert_eq!(session.used(&phone, soon), None);
        assert_eq!(session.used(&unnamed, soon), None);
        assert_eq!(
            (
                used_later.user_agent.as_str(),
                used_later.last_seen_at,
                used_later.expires_at
            ),
            ("Phone", later, later.after(Session::LIFETIME))
        );
        assert_eq!(
            (renamed.user_agent.as_str(), renamed.expires_at),
            ("Phone 2", soon.after(Session::LIFETIME))
        );
        assert!(!session.is_live(start.after(Session::LIFETIME)));
    }
}
