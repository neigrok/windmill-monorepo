use std::future::Future;
use std::time::Duration;

use uuid::Uuid;

use crate::account::AccountId;
use crate::clock::EpochMillis;
use crate::mail::ForkDescription;
use crate::owed::ProductService;
use crate::sign_in::ForkSource;
use crate::version::Version;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    PutAccount,
    PutEchoes,
    RevokeCredential,
    EraseAccount,
    PlantSignupFork,
}

impl CallKind {
    pub const ALL: [Self; 5] = [
        Self::PutAccount,
        Self::PutEchoes,
        Self::RevokeCredential,
        Self::EraseAccount,
        Self::PlantSignupFork,
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::PutAccount => "put-account",
            Self::PutEchoes => "put-echoes",
            Self::RevokeCredential => "revoke-credential",
            Self::EraseAccount => "erase-account",
            Self::PlantSignupFork => "plant-signup-fork",
        }
    }

    // The whole exchange's. An erasure takes three acts for each tree, and a sign-in waits for a plant.
    pub fn deadline(self) -> Duration {
        match self {
            Self::PutAccount | Self::PutEchoes | Self::RevokeCredential => Duration::from_secs(2),
            Self::PlantSignupFork => Duration::from_secs(5),
            Self::EraseAccount => Duration::from_secs(30),
        }
    }
}

// What a service's calls wait in, each lane at a pace of its own, so none waits behind a slower kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Prompt,
    Plants,
    Erasures,
}

impl Lane {
    pub const ALL: [Self; 3] = [Self::Prompt, Self::Plants, Self::Erasures];

    pub fn kinds(self) -> &'static [CallKind] {
        match self {
            Self::Prompt => &[
                CallKind::PutAccount,
                CallKind::PutEchoes,
                CallKind::RevokeCredential,
            ],
            Self::Plants => &[CallKind::PlantSignupFork],
            Self::Erasures => &[CallKind::EraseAccount],
        }
    }
}

// What a service's door said, as far as a call goes by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DoorAnswer {
    Answered {
        status: u16,
        code: Option<String>,
        // The copy a plant made.
        tree: Option<String>,
    },
    // No whole answer came in time, by a word for what kept it.
    Unanswered(&'static str),
}

impl DoorAnswer {
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Answered { code, .. } => code.as_deref(),
            Self::Unanswered(_) => None,
        }
    }

    pub fn word(&self) -> String {
        match self {
            Self::Answered { status, .. } => status.to_string(),
            Self::Unanswered(fault) => (*fault).to_owned(),
        }
    }
}

// The product services' own doors, which take each call twice as once.
pub trait ProductDoors: Send + Sync {
    fn call(&self, call: &OwedCall) -> impl Future<Output = DoorAnswer> + Send;

    // What a mail says of a roadmap. None where it stands open to nobody, or nothing came in time.
    fn describe(&self, source: &ForkSource)
    -> impl Future<Output = Option<ForkDescription>> + Send;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Done,
    // The service is away for now, and the call stays owed.
    Transient,
    // The same, for an answer that no healthy service gives.
    Fault,
    // Asked again it would answer the same, so the call waits for a person.
    Stopped,
}

// What becomes of a call by its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settlement {
    Forgotten,
    Kept(OwedCall),
}

// One change of ours that one product service is still to hear of. It is told until it answers that it has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwedCall {
    id: i64,
    service: ProductService,
    kind: CallKind,
    target: String,
    body: String,
    attempts: i32,
    // None where it waits for no time.
    next_at: Option<EpochMillis>,
    last_outcome: String,
    // Whether its service has heard of an end that others are still to hear of.
    is_acknowledged: bool,
    version: Version,
}

impl OwedCall {
    // A claim outlasts the exchange by this, so a call whose teller died is due again soon after.
    const LEASE_SLACK: Duration = Duration::from_secs(10);
    const FIRST_WAIT: Duration = Duration::from_secs(1);
    const LONGEST_WAIT: Duration = Duration::from_secs(300);

    #[allow(clippy::too_many_arguments)]
    pub fn stored(
        id: i64,
        service: ProductService,
        kind: CallKind,
        target: String,
        body: String,
        attempts: i32,
        next_at: Option<EpochMillis>,
        last_outcome: String,
        is_acknowledged: bool,
        version: Version,
    ) -> Self {
        Self {
            id,
            service,
            kind,
            target,
            body,
            attempts,
            next_at,
            last_outcome,
            is_acknowledged,
            version,
        }
    }

    pub fn plant_target(account: AccountId, source: &ForkSource) -> String {
        format!("{}/{}", account.uuid(), source.as_str())
    }

    pub fn id(&self) -> i64 {
        self.id
    }

    pub fn service(&self) -> ProductService {
        self.service
    }

    pub fn kind(&self) -> CallKind {
        self.kind
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    // Whose the call is, where its target is an account.
    pub fn account(&self) -> Option<AccountId> {
        match self.kind {
            CallKind::PutAccount | CallKind::PutEchoes | CallKind::EraseAccount => {
                Uuid::parse_str(&self.target).ok().map(AccountId::new)
            }
            CallKind::RevokeCredential | CallKind::PlantSignupFork => None,
        }
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    pub fn attempts(&self) -> i32 {
        self.attempts
    }

    pub fn next_at(&self) -> Option<EpochMillis> {
        self.next_at
    }

    pub fn last_outcome(&self) -> &str {
        &self.last_outcome
    }

    pub fn is_acknowledged(&self) -> bool {
        self.is_acknowledged
    }

    pub fn version(&self) -> Version {
        self.version
    }

    // A row is owed at NEW, so one that still stands there was taken by nobody.
    pub fn is_untouched(&self) -> bool {
        self.version.is_new()
    }

    // Due again only once the claim has run out.
    pub fn claimed(self, now: EpochMillis) -> Self {
        Self {
            next_at: Some(now.after(self.kind.deadline()).after(Self::LEASE_SLACK)),
            ..self
        }
    }

    // As its row stands once it was saved.
    pub fn as_saved(self) -> Self {
        Self {
            version: self.version.next(),
            ..self
        }
    }

    pub fn verdict(&self, answer: &DoorAnswer) -> Verdict {
        let status = match answer {
            DoorAnswer::Answered { status, .. } => *status,
            DoorAnswer::Unanswered(_) => return Verdict::Transient,
        };

        match (self.kind, status) {
            (_, 503) => Verdict::Transient,
            (CallKind::PutAccount | CallKind::PutEchoes, 204 | 410) => Verdict::Done,
            (CallKind::EraseAccount | CallKind::RevokeCredential, 204) => Verdict::Done,
            // The service has decided about the plant, whichever way.
            (CallKind::PlantSignupFork, 200 | 400 | 404 | 409) => Verdict::Done,
            (CallKind::PutAccount | CallKind::PutEchoes | CallKind::EraseAccount, 400) => {
                Verdict::Stopped
            }
            (_, _) => Verdict::Fault,
        }
    }

    pub fn settle(self, answer: &DoorAnswer, now: EpochMillis) -> Settlement {
        let attempted = Self {
            attempts: self.attempts.saturating_add(1),
            last_outcome: answer.word(),
            ..self.clone()
        };

        let doublings = u32::try_from(self.attempts).unwrap_or_default().min(9);
        let wait = (Self::FIRST_WAIT * 2_u32.pow(doublings)).min(Self::LONGEST_WAIT);

        match self.verdict(answer) {
            Verdict::Done => match self.kind {
                CallKind::PutAccount | CallKind::PutEchoes | CallKind::PlantSignupFork => {
                    Settlement::Forgotten
                }
                CallKind::EraseAccount | CallKind::RevokeCredential => Settlement::Kept(Self {
                    is_acknowledged: true,
                    next_at: None,
                    ..attempted
                }),
            },
            Verdict::Transient | Verdict::Fault => Settlement::Kept(Self {
                next_at: Some(now.after(wait)),
                ..attempted
            }),
            Verdict::Stopped => Settlement::Kept(Self {
                next_at: None,
                ..attempted
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owed(kind: CallKind, attempts: i32) -> OwedCall {
        OwedCall::stored(
            1,
            ProductService::Roadmap,
            kind,
            "john".to_owned(),
            String::new(),
            attempts,
            Some(EpochMillis::new(0)),
            String::new(),
            false,
            Version::new(3),
        )
    }

    fn answered(status: u16) -> DoorAnswer {
        DoorAnswer::Answered {
            status,
            code: None,
            tree: None,
        }
    }

    #[test]
    fn each_kind_ends_by_its_own_answers_and_waits_out_a_service_that_is_away() {
        let ended_by = |verdict: Verdict| {
            CallKind::ALL.map(|kind| {
                let statuses = [200, 204, 400, 404, 409, 410, 500, 503];
                let ended = statuses
                    .into_iter()
                    .filter(|status| owed(kind, 0).verdict(&answered(*status)) == verdict);
                (kind.name(), ended.collect::<Vec<u16>>())
            })
        };

        assert_eq!(
            ended_by(Verdict::Done),
            [
                ("put-account", vec![204, 410]),
                ("put-echoes", vec![204, 410]),
                ("revoke-credential", vec![204]),
                ("erase-account", vec![204]),
                ("plant-signup-fork", vec![200, 400, 404, 409]),
            ]
        );
        assert_eq!(
            ended_by(Verdict::Stopped).map(|(_, statuses)| statuses),
            [vec![400], vec![400], vec![], vec![400], vec![]]
        );
        assert_eq!(
            ended_by(Verdict::Transient).map(|(_, statuses)| statuses),
            CallKind::ALL.map(|_| vec![503])
        );
    }

    #[test]
    fn a_call_waits_twice_as_long_each_time_and_an_end_stands_until_all_have_heard() {
        let now = EpochMillis::new(1_000_000);
        let timeout = DoorAnswer::Unanswered("timeout");
        let wait = |attempts: i32| match owed(CallKind::PutAccount, attempts).settle(&timeout, now)
        {
            Settlement::Kept(call) => (call.next_at.unwrap().get() - now.get()) / 1_000,
            Settlement::Forgotten => panic!("an unanswered call stays owed"),
        };
        let revoked = owed(CallKind::RevokeCredential, 0).settle(&answered(204), now);
        let claimed = owed(CallKind::EraseAccount, 0).claimed(now);

        assert_eq!([0, 1, 2, 8, 9, 1_000].map(wait), [1, 2, 4, 256, 300, 300]);
        assert_eq!(
            owed(CallKind::PutAccount, 4).settle(&answered(204), now),
            Settlement::Forgotten
        );
        let Settlement::Kept(revoked) = revoked else {
            panic!("an end stands until every service has heard of it");
        };
        assert_eq!((revoked.is_acknowledged, revoked.next_at), (true, None));
        assert_eq!(claimed.next_at, Some(now.after(Duration::from_secs(40))));
    }
}
