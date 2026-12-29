use std::time::Duration;

use crate::clock::EpochMillis;
use crate::door::Identity;
use crate::secrets::Digest;
use crate::version::Version;

// How far a walk has come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WalkStage {
    // The person is at Apple's page.
    Away,
    // Apple's answer came and is being proven, and no second one is heard.
    Heard,
    // Whom Apple named, kept for the app that brings this code.
    Proven { code: Digest, identity: Identity },
}

// A sign-in at Apple's page in a browser. Only the app that began it holds the verifier, so nobody else can end it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleWalk {
    state: Digest,
    verifier: Digest,
    nonce: Digest,
    stage: WalkStage,
    expires_at: EpochMillis,
    version: Version,
}

impl AppleWalk {
    pub const LIFETIME: Duration = Duration::from_secs(15 * 60);

    pub fn new(state: Digest, verifier: Digest, nonce: Digest, now: EpochMillis) -> Self {
        Self {
            state,
            verifier,
            nonce,
            stage: WalkStage::Away,
            expires_at: now.after(Self::LIFETIME),
            version: Version::NEW,
        }
    }

    pub fn stored(
        state: Digest,
        verifier: Digest,
        nonce: Digest,
        stage: WalkStage,
        expires_at: EpochMillis,
        version: Version,
    ) -> Self {
        Self {
            state,
            verifier,
            nonce,
            stage,
            expires_at,
            version,
        }
    }

    pub fn state(&self) -> &Digest {
        &self.state
    }

    pub fn verifier(&self) -> &Digest {
        &self.verifier
    }

    // What Apple signs into its statement for this walk alone.
    pub fn nonce(&self) -> &Digest {
        &self.nonce
    }

    pub fn stage(&self) -> &WalkStage {
        &self.stage
    }

    pub fn expires_at(&self) -> EpochMillis {
        self.expires_at
    }

    pub fn version(&self) -> Version {
        self.version
    }

    // None where an answer was heard already, or came too late.
    pub fn heard(self, now: EpochMillis) -> Option<Self> {
        let is_awaited = self.stage == WalkStage::Away && now < self.expires_at;
        is_awaited.then_some(Self {
            stage: WalkStage::Heard,
            ..self
        })
    }

    // None unless an answer was heard and nobody is named yet.
    pub fn proven(self, code: Digest, identity: Identity, now: EpochMillis) -> Option<Self> {
        let is_awaited = self.stage == WalkStage::Heard && now < self.expires_at;
        is_awaited.then_some(Self {
            stage: WalkStage::Proven { code, identity },
            ..self
        })
    }

    // Whom Apple named, told to who holds the verifier and to nobody else.
    pub fn identity(&self, verifier: &Digest, now: EpochMillis) -> Option<&Identity> {
        let is_open = *verifier == self.verifier && now < self.expires_at;
        match &self.stage {
            WalkStage::Proven { identity, .. } if is_open => Some(identity),
            WalkStage::Proven { .. } | WalkStage::Away | WalkStage::Heard => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::door::{Provider, Subject};

    #[test]
    fn a_walk_hears_one_answer_in_time_and_names_its_person_to_the_verifiers_holder_alone() {
        let start = EpochMillis::new(1_000);
        let late = start.after(AppleWalk::LIFETIME);
        let john = Identity {
            provider: Provider::Apple,
            subject: Subject::parse("john-apple").unwrap(),
            address: None,
            name: None,
            refresh_token: None,
        };
        let begun = AppleWalk::new(
            Digest::new("state"),
            Digest::new("verifier"),
            Digest::new("nonce"),
            start,
        );

        let heard = begun.clone().heard(start).unwrap();
        let proven = heard.clone().proven(Digest::new("code"), john.clone(), start).unwrap();

        assert_eq!(begun.clone().heard(late), None);
        assert_eq!(heard.clone().heard(start), None);
        assert_eq!(proven.clone().heard(start), None);
        assert_eq!(begun.proven(Digest::new("code"), john.clone(), start), None);
        assert_eq!(heard.identity(&Digest::new("verifier"), start), None);
        assert_eq!(heard.proven(Digest::new("code"), john.clone(), late), None);
        assert_eq!(
            proven.identity(&Digest::new("verifier"), start),
            Some(&john)
        );
        assert_eq!(proven.identity(&Digest::new("another"), start), None);
        assert_eq!(proven.identity(&Digest::new("verifier"), late), None);
    }
}
