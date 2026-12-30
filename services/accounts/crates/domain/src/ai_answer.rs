use std::time::Duration;

use crate::account::AccountId;
use crate::clock::EpochMillis;
use crate::version::Version;

// What a person is asked about before it uses an AI service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiFeature {
    Coach,
    Talk,
    Echoes,
}

impl AiFeature {
    pub const ALL: [Self; 3] = [Self::Coach, Self::Talk, Self::Echoes];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|feature| feature.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Coach => "coach",
            Self::Talk => "talk",
            Self::Echoes => "echoes",
        }
    }
}

// Unasked is no answer at all, so it is none of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiAnswer {
    On,
    Off,
}

impl AiAnswer {
    pub const ALL: [Self; 2] = [Self::On, Self::Off];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|answer| answer.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
        }
    }
}

// An answer as a device sends it, with the time on its own clock at which it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GivenAnswer {
    pub feature: AiFeature,
    pub answer: AiAnswer,
    pub at: EpochMillis,
}

// The answer that stands about one feature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandingAnswer {
    account: AccountId,
    given: GivenAnswer,
    version: Version,
}

impl StandingAnswer {
    pub fn stored(account: AccountId, given: GivenAnswer, version: Version) -> Self {
        Self {
            account,
            given,
            version,
        }
    }

    pub fn account(&self) -> AccountId {
        self.account
    }

    pub fn feature(&self) -> AiFeature {
        self.given.feature
    }

    pub fn answer(&self) -> AiAnswer {
        self.given.answer
    }

    pub fn answered_at(&self) -> EpochMillis {
        self.given.at
    }

    pub fn version(&self) -> Version {
        self.version
    }
}

// All that an account has answered. A feature with no answer is unasked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiAnswers {
    account: AccountId,
    standing: Vec<StandingAnswer>,
}

impl AiAnswers {
    // One given further ahead of our clock than this counts as given now.
    const FURTHEST_AHEAD: Duration = Duration::from_secs(5 * 60);

    pub fn new(account: AccountId, standing: Vec<StandingAnswer>) -> Self {
        Self { account, standing }
    }

    pub fn find(&self, feature: AiFeature) -> Option<&StandingAnswer> {
        self.standing.iter().find(|standing| standing.feature() == feature)
    }

    // What a given answer leaves to be saved. None where one given no earlier stands: the last given wins, not the last sent.
    pub fn replacement(&self, given: GivenAnswer, now: EpochMillis) -> Option<StandingAnswer> {
        let is_ahead = given.at > now.after(Self::FURTHEST_AHEAD);
        let given = GivenAnswer {
            at: if is_ahead { now } else { given.at },
            ..given
        };

        let standing = self.find(given.feature);
        if standing.is_some_and(|standing| given.at <= standing.answered_at()) {
            return None;
        }
        Some(StandingAnswer {
            account: self.account,
            given,
            version: standing.map_or(Version::NEW, StandingAnswer::version),
        })
    }

    pub fn with(self, answer: StandingAnswer) -> Self {
        let others = self.standing.into_iter().filter(|other| other.feature() != answer.feature());
        Self {
            standing: others.chain([answer.clone()]).collect(),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn the_answer_given_last_stands_whichever_comes_last() {
        let now = EpochMillis::new(1_800_000_000_000);
        let given = |feature: AiFeature, answer: AiAnswer, at: i64| GivenAnswer {
            feature,
            answer,
            at: EpochMillis::new(at),
        };
        let john = AccountId::new(Uuid::from_u128(1));
        let unasked = AiAnswers::new(john, Vec::new());
        let on = given(AiFeature::Coach, AiAnswer::On, now.get() - 1_000);

        let first = unasked.replacement(on, now).unwrap();
        let asked = unasked.with(first.clone());
        let earlier = given(AiFeature::Coach, AiAnswer::Off, now.get() - 1_001);
        let later = given(AiFeature::Coach, AiAnswer::Off, now.get() + 300_000);
        let ahead = given(AiFeature::Coach, AiAnswer::Off, now.get() + 300_001);

        assert_eq!(
            (first.version(), asked.find(AiFeature::Talk)),
            (Version::NEW, None)
        );
        assert_eq!(asked.replacement(on, now), None);
        assert_eq!(asked.replacement(earlier, now), None);
        assert_eq!(
            asked.replacement(later, now).unwrap().answered_at(),
            later.at
        );
        assert_eq!(asked.replacement(ahead, now).unwrap().answered_at(), now);
        let off = asked.replacement(later, now).unwrap();
        assert_eq!(asked.with(off).standing.len(), 1);
    }
}
