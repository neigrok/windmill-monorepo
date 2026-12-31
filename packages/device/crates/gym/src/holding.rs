use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::errors::{ReadError, Unreadable};
use crate::records::{GymScope, GymView};

// The kinds of record that a gym is told by, the one that says most first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldingKind {
    Workouts,
    Routines,
    WeighIns,
    Notes,
    OwnMovements,
}

impl HoldingKind {
    pub fn all() -> [HoldingKind; 5] {
        [
            HoldingKind::Workouts,
            HoldingKind::Routines,
            HoldingKind::WeighIns,
            HoldingKind::Notes,
            HoldingKind::OwnMovements,
        ]
    }

    fn type_name(self) -> &'static str {
        match self {
            HoldingKind::Workouts => GymScope::WORKOUT,
            HoldingKind::Routines => GymScope::ROUTINE,
            HoldingKind::WeighIns => GymScope::WEIGH_IN,
            HoldingKind::Notes => GymScope::NOTE,
            HoldingKind::OwnMovements => GymScope::OWN_MOVEMENT,
        }
    }
}

// A gym in one count: its workouts, or the first other kind of which it holds any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GymHolding {
    kind: HoldingKind,
    count: usize,
}

impl GymHolding {
    pub fn new(kind: HoldingKind, count: usize) -> GymHolding {
        GymHolding { kind, count }
    }

    // None of a gym that holds nothing a person would name.
    fn counted(gym: &GymView) -> Option<GymHolding> {
        let counted = HoldingKind::all().into_iter();
        let mut counted = counted.map(|kind| GymHolding::new(kind, gym.count(kind.type_name())));

        counted.find(|holding| holding.count > 0)
    }

    pub fn kind(&self) -> HoldingKind {
        self.kind
    }

    pub fn count(&self) -> usize {
        self.count
    }
}

#[derive(Clone)]
pub struct ReadHolding;

impl ReadingFunction for ReadHolding {
    type Answer = Result<Option<GymHolding>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let gym = GymView::drawn(store);

        ReadError::answered(gym.map(|gym| GymHolding::counted(&gym)))
    }
}
