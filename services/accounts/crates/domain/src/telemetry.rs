use std::future::Future;
use std::time::Duration;

use crate::account::AccountId;
use crate::clock::EpochMillis;
use crate::ledger::Milestone;

// What an app mints to tell its own sittings apart. It names no person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionKey(String);

impl SessionKey {
    const LONGEST: usize = 64;
    // The keys the service's own events go by, under which no app may tell of anything.
    const OURS: &str = "windmill-backend";
    pub const OUR_SUBSCRIPTIONS: &str = "subscription-";

    pub fn parse(key: &str) -> Option<Self> {
        let is_whole = (1..=Self::LONGEST).contains(&key.len())
            && key.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        is_whole.then(|| Self(key.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_ours(&self) -> bool {
        self.0 == Self::OURS || self.0.starts_with(Self::OUR_SUBSCRIPTIONS)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Android,
    Ios,
    Web,
}

impl Platform {
    pub const ALL: [Self; 3] = [Self::Android, Self::Ios, Self::Web];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|platform| platform.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Android => "android",
            Self::Ios => "ios",
            Self::Web => "web",
        }
    }
}

// Something a person did in an app, as the app tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppEvent {
    id: Option<SessionKey>,
    name: String,
    happened_at: EpochMillis,
    // One flat JSON object, as it is stored.
    properties: String,
}

impl AppEvent {
    const LONGEST_NAME: usize = 64;
    const MOST_PROPERTY_BYTES: usize = 1024;
    // Told by the service alone, beside its milestones.
    const OURS: &str = "ai_spend";

    // None where it is no event of an app's: its name is misspelled or one of ours, or it says too much.
    pub fn new(
        id: Option<SessionKey>,
        name: String,
        happened_at: EpochMillis,
        properties: String,
    ) -> Option<Self> {
        let is_name = (1..=Self::LONGEST_NAME).contains(&name.len())
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
        let is_ours =
            name == Self::OURS || Milestone::ALL.iter().any(|ours| ours.recorded_as() == name);
        let is_short = properties.len() <= Self::MOST_PROPERTY_BYTES;

        (is_name && !is_ours && is_short).then_some(Self {
            id,
            name,
            happened_at,
            properties,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn happened_at(&self) -> EpochMillis {
        self.happened_at
    }

    pub fn properties(&self) -> &str {
        &self.properties
    }
}

// The events one sitting of an app sent together, and who was signed in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventBatch {
    session: SessionKey,
    account: Option<AccountId>,
    events: Vec<AppEvent>,
}

impl EventBatch {
    pub const MOST_EVENTS: usize = 50;
    // What one sitting may tell in a day.
    pub const MOST_A_DAY: i64 = 2_000;

    pub fn new(session: SessionKey, account: Option<AccountId>, events: Vec<AppEvent>) -> Self {
        Self {
            session,
            account,
            events,
        }
    }

    pub fn session(&self) -> &SessionKey {
        &self.session
    }

    pub fn account(&self) -> Option<AccountId> {
        self.account
    }

    pub fn events(&self) -> &[AppEvent] {
        &self.events
    }

    // As the product analytics are told. An event the app sends again goes by the same id.
    pub fn told(&self) -> Vec<ToldEvent> {
        let session = self.session.as_str();
        let told = self.events.iter().enumerate().map(|(place, event)| {
            let id = match &event.id {
                Some(id) => format!("{session}:{}", id.as_str()),
                None => {
                    let happened_at = event.happened_at.get();
                    format!("{session}::{happened_at}:{}:{place}", event.name)
                }
            };
            ToldEvent {
                id,
                device: Some(session.to_owned()),
                account: self.account,
                name: event.name.clone(),
                happened_at: event.happened_at,
                properties: event.properties.clone(),
            }
        });
        told.collect()
    }
}

// One event as it leaves for the product analytics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToldEvent {
    // The analytics count one event once by it.
    pub id: String,
    pub device: Option<String>,
    pub account: Option<AccountId>,
    pub name: String,
    pub happened_at: EpochMillis,
    pub properties: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hearing {
    Heard,
    // It would be refused again as it is.
    Refused(u16),
    // A word for what kept the answer.
    Unanswered(&'static str),
}

impl Hearing {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Heard => "heard",
            Self::Refused(_) => "refused",
            Self::Unanswered(_) => "unanswered",
        }
    }
}

// Where product analytics are kept, outside.
pub trait Analytics: Send + Sync {
    fn tell(&self, events: &[ToldEvent]) -> impl Future<Output = Hearing> + Send;
}

// An event of the service's own that analytics have not heard. Only it is told again, for no app has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntoldEvent {
    key: String,
    event: ToldEvent,
    attempts: i32,
    heard_at: Option<EpochMillis>,
    next_at: Option<EpochMillis>,
}

impl UntoldEvent {
    const AWAY_WAIT: Duration = Duration::from_secs(2 * 60);
    const LONGEST_AWAY_WAIT: Duration = Duration::from_secs(60 * 60);
    const REFUSED_WAIT: Duration = Duration::from_secs(60 * 60);
    const LONGEST_REFUSED_WAIT: Duration = Duration::from_secs(24 * 60 * 60);
    // An outage of a few minutes raises nothing.
    const QUIET_ATTEMPTS: i32 = 3;

    pub fn stored(key: String, event: ToldEvent, attempts: i32) -> Self {
        Self {
            key,
            event,
            attempts,
            heard_at: None,
            next_at: None,
        }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn event(&self) -> &ToldEvent {
        &self.event
    }

    // Each attempt is counted, so of two that end at once one is written.
    pub fn attempts(&self) -> i32 {
        self.attempts
    }

    pub fn heard_at(&self) -> Option<EpochMillis> {
        self.heard_at
    }

    pub fn next_at(&self) -> Option<EpochMillis> {
        self.next_at
    }

    pub fn answered(self, hearing: Hearing, now: EpochMillis) -> Self {
        let (first, longest) = match hearing {
            Hearing::Heard => {
                return Self {
                    attempts: self.attempts.saturating_add(1),
                    heard_at: Some(now),
                    ..self
                };
            }
            Hearing::Refused(_) => (Self::REFUSED_WAIT, Self::LONGEST_REFUSED_WAIT),
            Hearing::Unanswered(_) => (Self::AWAY_WAIT, Self::LONGEST_AWAY_WAIT),
        };

        let doublings = u32::try_from(self.attempts).unwrap_or_default().min(10);
        let wait = (first * 2_u32.pow(doublings)).min(longest);
        Self {
            attempts: self.attempts.saturating_add(1),
            next_at: Some(now.after(wait)),
            ..self
        }
    }

    // Whether that hearing, which came to this, is for a person to look at.
    pub fn is_to_report(&self, hearing: Hearing) -> bool {
        match hearing {
            Hearing::Heard => false,
            Hearing::Refused(_) => true,
            Hearing::Unanswered(_) => self.attempts >= Self::QUIET_ATTEMPTS,
        }
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn an_app_tells_of_its_own_events_and_under_its_own_key() {
        let event = |name: &str, properties: &str| {
            let at = EpochMillis::new(1_800_000_000_000);
            AppEvent::new(None, name.to_owned(), at, properties.to_owned())
        };

        assert!(event("gym_action", "{}").is_some());
        for name in [
            "",
            "Gym",
            "gym-action",
            "ai_spend",
            "subscription_started",
            &"a".repeat(65),
        ] {
            assert_eq!(event(name, "{}"), None);
        }
        assert_eq!(event("gym_action", &"a".repeat(1025)), None);

        let is_ours = |key: &str| SessionKey::parse(key).map(|key| key.is_ours());
        assert_eq!(is_ours("test-phone"), Some(false));
        assert_eq!(is_ours("windmill-backend"), Some(true));
        assert_eq!(is_ours("subscription-1"), Some(true));
        assert_eq!(is_ours("a key"), None);
    }

    #[test]
    fn an_event_sent_again_goes_by_the_same_id() {
        let at = EpochMillis::new(1_000);
        let event = |id: Option<&str>| {
            let id = id.and_then(SessionKey::parse);
            AppEvent::new(id, "gym_action".to_owned(), at, "{}".to_owned()).unwrap()
        };
        let phone = SessionKey::parse("test-phone").unwrap();
        let john = AccountId::new(Uuid::from_u128(1));
        let batch = EventBatch::new(
            phone,
            Some(john),
            vec![event(None), event(None), event(Some("tap-1"))],
        );

        let ids: Vec<String> = batch.told().into_iter().map(|told| told.id).collect();

        assert_eq!(
            ids,
            [
                "test-phone::1000:gym_action:0",
                "test-phone::1000:gym_action:1",
                "test-phone:tap-1"
            ]
        );
    }

    #[test]
    fn an_event_nobody_heard_waits_longer_each_time_and_a_refused_one_longest() {
        let now = EpochMillis::new(1_800_000_000_000);
        let event = ToldEvent {
            id: "renewal-1".to_owned(),
            device: None,
            account: Some(AccountId::new(Uuid::from_u128(1))),
            name: "subscription_renewed".to_owned(),
            happened_at: now,
            properties: "{}".to_owned(),
        };
        let mut untold = UntoldEvent::stored("renewal-1".to_owned(), event.clone(), 0);
        let away = Hearing::Unanswered("timeout");

        let mut minutes = Vec::new();
        let mut reported = Vec::new();
        for _ in 0..6 {
            untold = untold.answered(away, now);
            minutes.push((untold.next_at().unwrap().get() - now.get()) / 60_000);
            reported.push(untold.is_to_report(away));
        }

        assert_eq!(minutes, [2, 4, 8, 16, 32, 60]);
        assert_eq!(reported, [false, false, true, true, true, true]);
        let refused = UntoldEvent::stored("renewal-1".to_owned(), event, 0);
        let refused = refused.answered(Hearing::Refused(400), now);
        assert_eq!(
            refused.next_at(),
            Some(now.after(Duration::from_secs(3_600)))
        );
        assert!(refused.is_to_report(Hearing::Refused(400)));
        assert_eq!(refused.answered(Hearing::Heard, now).heard_at(), Some(now));
    }
}
