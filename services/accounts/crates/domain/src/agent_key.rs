use uuid::Uuid;

use crate::account::AccountId;
use crate::clock::EpochMillis;
use crate::secrets::Digest;
use crate::tool_scope::ToolScope;
use crate::version::Version;

// A key by the name its person and the product services know it, which opens nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentKeyId(Uuid);

impl AgentKeyId {
    pub fn new(id: Uuid) -> Self {
        Self(id)
    }

    pub fn uuid(self) -> Uuid {
        self.0
    }
}

// What a person calls a key, by which they tell it from their others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyName(String);

impl KeyName {
    pub const MOST_BYTES: usize = 60;
    const UNNAMED: &str = "MCP key";

    pub fn new(typed: &str) -> Self {
        let shown: String = typed.chars().filter(|letter| !letter.is_control()).collect();
        let name = shown.trim();
        if name.is_empty() {
            return Self(Self::UNNAMED.to_owned());
        }

        Self(name[..name.floor_char_boundary(Self::MOST_BYTES)].to_owned())
    }

    pub fn stored(name: String) -> Self {
        Self(name)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// A secret a person hands an agent themselves, which acts as their account until they take it back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentKey {
    id: AgentKeyId,
    digest: Digest,
    account: AccountId,
    name: KeyName,
    scope: ToolScope,
    created_at: EpochMillis,
    last_used_at: Option<EpochMillis>,
    expires_at: Option<EpochMillis>,
    version: Version,
}

impl AgentKey {
    // It opens every tool of today, so a product that joins later stays closed to it.
    pub fn new(
        id: AgentKeyId,
        digest: Digest,
        account: AccountId,
        name: KeyName,
        now: EpochMillis,
    ) -> Self {
        Self {
            id,
            digest,
            account,
            name,
            scope: ToolScope::every(),
            created_at: now,
            last_used_at: None,
            expires_at: None,
            version: Version::NEW,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stored(
        id: AgentKeyId,
        digest: Digest,
        account: AccountId,
        name: KeyName,
        scope: ToolScope,
        created_at: EpochMillis,
        last_used_at: Option<EpochMillis>,
        expires_at: Option<EpochMillis>,
        version: Version,
    ) -> Self {
        Self {
            id,
            digest,
            account,
            name,
            scope,
            created_at,
            last_used_at,
            expires_at,
            version,
        }
    }

    pub fn id(&self) -> AgentKeyId {
        self.id
    }

    pub fn digest(&self) -> &Digest {
        &self.digest
    }

    pub fn account(&self) -> AccountId {
        self.account
    }

    pub fn name(&self) -> &KeyName {
        &self.name
    }

    pub fn scope(&self) -> &ToolScope {
        &self.scope
    }

    pub fn created_at(&self) -> EpochMillis {
        self.created_at
    }

    pub fn last_used_at(&self) -> Option<EpochMillis> {
        self.last_used_at
    }

    pub fn expires_at(&self) -> Option<EpochMillis> {
        self.expires_at
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn is_live(&self, now: EpochMillis) -> bool {
        self.expires_at.is_none_or(|expires_at| now < expires_at)
    }

    // None where this is still the use noted last.
    pub fn used(&self, now: EpochMillis) -> Option<Self> {
        let is_same_use =
            self.last_used_at.is_some_and(|last| now < last.after(EpochMillis::ONE_USE));
        (!is_same_use).then(|| Self {
            last_used_at: Some(now),
            ..self.clone()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_goes_by_what_its_person_typed_as_far_as_it_can_be_shown() {
        let named = |typed: &str| KeyName::new(typed).as_str().to_owned();

        assert_eq!(named("  My laptop \n"), "My laptop");
        assert_eq!(named("My\u{0}\u{1b} laptop"), "My laptop");
        assert_eq!(named(" \t "), "MCP key");
        assert_eq!(named(&"é".repeat(40)), "é".repeat(30));
        assert_eq!(
            named(&format!("a{}", "é".repeat(40))),
            format!("a{}", "é".repeat(29))
        );
    }
}
