use std::collections::BTreeMap;

use device_kit::acts::Held;
use product_gym::ids::{MovementId, RoutineId, WorkoutId};
use product_gym::movement::Seeds;
use product_gym::plan::Plan;
use product_gym::proposal::{ProposalSource, RoutineIntent};
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::values::Name;
use sync_core::stamp::Stamp;
use sync_replica::queries::binding::BindingQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::errors::{ReadError, Unreadable};
use crate::proposals::decision::{ProposalName, ProposalStanding};
use crate::proposals::held::HeldProposals;
use crate::proposals::lines::{ChangeBlock, ProposedLines, Sides};
use crate::proposals::routine::StandingRoutineProposal;
use crate::proposals::sent::SentDecision;
use crate::proposals::workout::StandingWorkoutProposal;
use crate::records::GymScope;

// What a proposal would change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProposalTarget {
    // By the name the routine had as it was proposed, or the one it has. None where it is gone and nobody kept it.
    Routine {
        id: RoutineId,
        name: Option<Name>,
        is_removal: bool,
    },
    Workout(WorkoutId),
}

// A proposal as its card and its sheet show it.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposalCard {
    name: ProposalName,
    target: ProposalTarget,
    standing: ProposalStanding,
    sent: Option<SentDecision>,
    // The movement that was logged since, where that is what left it behind.
    logged_since: Option<MovementId>,
    summary: String,
    source: ProposalSource,
    // None until the account has it.
    made_at: Option<EpochMillis>,
    settled_at: Option<EpochMillis>,
    // When the routine it removes was last done, none where nobody can say or it never was.
    last_done_at: Option<EpochMillis>,
    change_count: Option<u32>,
    blocks: Vec<ChangeBlock>,
    unchanged: usize,
}

impl ProposalCard {
    pub fn of_routine(standing: &StandingRoutineProposal) -> ProposalCard {
        let proposed = standing.proposed();
        let proposal = proposed.proposal();
        let is_removal = proposed.intent() == RoutineIntent::Remove;
        let waited_on = standing.routine().filter(|_| proposal.is_pending());
        let base_name = proposed.base_name().or(waited_on.map(Routine::name)).cloned();

        let (blocks, unchanged) = match is_removal {
            true => (Vec::new(), 0),
            false => {
                let names = Sides::new(base_name.clone(), Some(proposed.name().clone()));
                let base = waited_on.map(Routine::entries);
                ProposedLines::new(proposal.changes()).blocks(base, names)
            }
        };
        let counted = waited_on.map(|routine| proposed.change_count_over(routine));

        ProposalCard {
            name: ProposalName::Routine(proposed.id().clone()),
            target: ProposalTarget::Routine {
                id: proposed.routine().clone(),
                name: base_name.or(standing.routine().map(Routine::name).cloned()),
                is_removal,
            },
            standing: standing.standing(),
            sent: None,
            logged_since: None,
            summary: proposal.summary().to_owned(),
            source: proposal.source().clone(),
            made_at: None,
            settled_at: proposal.settled_at(),
            last_done_at: None,
            change_count: proposal.change_count().or(counted),
            blocks,
            unchanged,
        }
    }

    pub fn of_workout(standing: &StandingWorkoutProposal) -> ProposalCard {
        let proposed = standing.proposed();
        let proposal = proposed.proposal();
        let base = standing.plan().filter(|_| proposal.is_pending()).map(Plan::entries);
        let (blocks, unchanged) = ProposedLines::new(proposal.changes()).blocks(base, None);
        let counted = base.map(|base| proposal.changes().change_count(base));

        ProposalCard {
            name: ProposalName::Workout(proposed.id().clone()),
            target: ProposalTarget::Workout(proposed.workout().clone()),
            standing: standing.standing(),
            sent: None,
            logged_since: standing.logged_since(),
            summary: proposal.summary().to_owned(),
            source: proposal.source().clone(),
            made_at: None,
            settled_at: proposal.settled_at(),
            last_done_at: None,
            change_count: proposal.change_count().or(counted),
            blocks,
            unchanged,
        }
    }

    pub fn with_made_at(self, made_at: Option<EpochMillis>) -> ProposalCard {
        ProposalCard { made_at, ..self }
    }

    // Why it was not applied is told until it is decided some other way.
    pub fn with_sent(self, sent: Option<SentDecision>) -> ProposalCard {
        let is_decided = match self.standing {
            ProposalStanding::Decided(_) => true,
            ProposalStanding::Waiting | ProposalStanding::Outdated(_) => false,
        };
        let sent = sent.filter(|sent| match sent {
            SentDecision::Unanswered(_) => true,
            SentDecision::NotApplied(_) => !is_decided,
        });

        ProposalCard { sent, ..self }
    }

    pub fn with_last_done_at(self, last_done_at: Option<EpochMillis>) -> ProposalCard {
        ProposalCard {
            last_done_at,
            ..self
        }
    }

    pub fn name(&self) -> &ProposalName {
        &self.name
    }

    pub fn target(&self) -> &ProposalTarget {
        &self.target
    }

    pub fn standing(&self) -> ProposalStanding {
        self.standing
    }

    pub fn sent(&self) -> Option<SentDecision> {
        self.sent
    }

    pub fn logged_since(&self) -> Option<&MovementId> {
        self.logged_since.as_ref()
    }

    pub fn summary(&self) -> &str {
        &self.summary
    }

    pub fn source(&self) -> &ProposalSource {
        &self.source
    }

    pub fn made_at(&self) -> Option<EpochMillis> {
        self.made_at
    }

    pub fn settled_at(&self) -> Option<EpochMillis> {
        self.settled_at
    }

    pub fn last_done_at(&self) -> Option<EpochMillis> {
        self.last_done_at
    }

    // None where it was decided before anybody counted them.
    pub fn change_count(&self) -> Option<u32> {
        self.change_count
    }

    pub fn blocks(&self) -> &[ChangeBlock] {
        &self.blocks
    }

    // How many movements it leaves as they are.
    pub fn unchanged(&self) -> usize {
        self.unchanged
    }
}

// Every proposal the phone holds, the newest first.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposalBoard {
    cards: Vec<ProposalCard>,
    is_whole: bool,
}

impl ProposalBoard {
    pub fn shown(held: &HeldProposals, is_whole: bool) -> Result<ProposalBoard, Unreadable> {
        let routines = held.routine_proposals()?;
        let workouts = held.workout_proposals()?;

        // The whole log is read for removals alone, and only one that is all here says when a routine was last done.
        let removes = |standing: &StandingRoutineProposal| {
            standing.proposed().intent() == RoutineIntent::Remove
        };
        let last_done = match is_whole && routines.iter().any(removes) {
            true => held.last_done()?,
            false => BTreeMap::new(),
        };
        let routines = routines.iter().map(|standing| {
            let last_done_at = match removes(standing) {
                true => last_done.get(standing.proposed().routine()).copied(),
                false => None,
            };
            ProposalCard::of_routine(standing).with_last_done_at(last_done_at)
        });
        let workouts = workouts.iter().map(ProposalCard::of_workout);

        let dated = routines.chain(workouts).map(|card| {
            let made_at = held.made_at(card.name());
            let sent = held.sent().find(card.name());
            (
                held.born(card.name()),
                card.with_made_at(made_at).with_sent(sent),
            )
        });
        let mut dated: Vec<(Option<Stamp>, ProposalCard)> = dated.collect();
        dated.sort_by_key(|(born, _)| std::cmp::Reverse(*born));
        Ok(ProposalBoard {
            cards: dated.into_iter().map(|(_, card)| card).collect(),
            is_whole,
        })
    }

    // Whether every proposal is here. Until it is, one that is not found is not known to be gone.
    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    pub fn all(&self) -> &[ProposalCard] {
        &self.cards
    }

    pub fn find(&self, name: &ProposalName) -> Option<&ProposalCard> {
        self.cards.iter().find(|card| card.name() == name)
    }

    // The newest that waits on a routine, which its row in the list tells of.
    pub fn waiting_on(&self, routine: &RoutineId) -> Option<&ProposalCard> {
        self.cards.iter().find(|card| {
            let is_over = match card.target() {
                ProposalTarget::Routine { id, .. } => id == routine,
                ProposalTarget::Workout(_) => false,
            };
            is_over && card.standing() == ProposalStanding::Waiting
        })
    }
}

// The proposals as the phone holds them at a moment, with whose they are.
#[derive(Clone)]
pub struct ReadProposals<'s> {
    seeds: &'s Seeds,
    now: EpochMillis,
}

impl<'s> ReadProposals<'s> {
    pub fn new(seeds: &'s Seeds, now: EpochMillis) -> ReadProposals<'s> {
        ReadProposals { seeds, now }
    }

    fn board(&self, store: &mut LentStore<'_, '_>) -> Result<ProposalBoard, ReadError> {
        let held = HeldProposals::read(store, self.seeds, self.now)?;
        let is_whole = GymScope::new()?.is_whole(store)?;

        Ok(ProposalBoard::shown(&held, is_whole)?)
    }
}

impl ReadingFunction for ReadProposals<'_> {
    type Answer = Result<Held<ProposalBoard>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let binding = store.read(&BindingQuery)?;
        let board = self.board(store);

        ReadError::answered(board.map(|board| Held::new(binding, board)))
    }
}
