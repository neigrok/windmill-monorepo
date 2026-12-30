use std::sync::Arc;

use device_gym::proposals::board::{ProposalBoard, ProposalCard, ProposalTarget};
use device_gym::proposals::decision::{ProposalName, ProposalStanding};
use device_gym::proposals::lines::{ChangeBlock, ChangeKind, ChangedValue, Sides};
use device_gym::proposals::sent::{NotApplied, SentDecision};
use device_kit::acts::Held;
use product_gym::ids::{MovementId, RoutineId, RoutineProposalId, WorkoutProposalId};
use product_gym::plan::SetTarget;
use product_gym::proposal::{Door, Outdated, Verdict};
use product_gym::values::{HeldLoad, Name, RestSeconds, TargetReps};

use crate::device::Device;
use crate::gym::{GymAnswerOut, PlanSet};
use crate::turn::{FailureOut, TurnOut};
use crate::workout::EpochOut;

#[uniffi::export]
impl Device {
    // What Coach and the person's agents asked to change.
    pub fn gym_proposals(&self) -> GymProposalsReadOut {
        let (proposals, turn) = self.0.gym_proposals();

        GymProposalsReadOut {
            proposals: proposals.map(|held| Arc::new(HeldGymProposals(held))),
            turn: TurnOut::from(&turn),
        }
    }

    pub fn decide_gym_proposal(
        &self,
        proposals: Arc<HeldGymProposals>,
        proposal: GymProposalName,
        verdict: ProposalVerdict,
    ) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.decide_proposal", || {
            let proposal = proposal.name()?;
            let verdict = Verdict::from(verdict);

            Some(self.0.decide_gym_proposal(&proposals.0, proposal, verdict))
        })
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "GymProposalsRead")]
pub struct GymProposalsReadOut {
    // None where they could not be read.
    pub proposals: Option<Arc<HeldGymProposals>>,
    pub turn: TurnOut,
}

// Every proposal the phone holds at one moment, each beside what it would change.
#[derive(uniffi::Object)]
pub struct HeldGymProposals(Held<ProposalBoard>);

#[uniffi::export]
impl HeldGymProposals {
    // Whether every proposal is here. Until it is, nobody can say that there is none, or that one is gone.
    pub fn is_whole(&self) -> Result<bool, FailureOut> {
        FailureOut::or_read("gym.proposals_are_whole", || self.0.shown().is_whole())
    }

    pub fn count(&self) -> Result<u32, FailureOut> {
        FailureOut::or_read("gym.proposal_count", || self.0.shown().all().len() as u32)
    }

    // What there is of the proposals asked for, the newest first.
    pub fn window(&self, first: u32, count: u32) -> Result<Vec<ProposalOut>, FailureOut> {
        FailureOut::or_read("gym.proposal_window", || {
            let cards = self.0.shown().all().iter().skip(first as usize).take(count as usize);

            cards.map(ProposalOut::from).collect()
        })
    }

    pub fn find(&self, proposal: GymProposalName) -> Result<Option<ProposalOut>, FailureOut> {
        FailureOut::or_read("gym.proposal", || {
            self.0.shown().find(&proposal.name()?).map(ProposalOut::from)
        })
    }

    // The newest that waits on a routine, which its row in the list tells of.
    pub fn waiting_on(&self, routine: String) -> Result<Option<ProposalOut>, FailureOut> {
        FailureOut::or_read("gym.proposal_waiting_on", || {
            let routine = RoutineId::new(&routine).ok()?;

            self.0.shown().waiting_on(&routine).map(ProposalOut::from)
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum GymProposalName {
    Routine { id: String },
    Workout { id: String },
}

impl From<&ProposalName> for GymProposalName {
    fn from(name: &ProposalName) -> Self {
        let id = name.text().to_owned();

        match name {
            ProposalName::Routine(_) => GymProposalName::Routine { id },
            ProposalName::Workout(_) => GymProposalName::Workout { id },
        }
    }
}

impl GymProposalName {
    fn name(&self) -> Option<ProposalName> {
        match self {
            GymProposalName::Routine { id } => {
                RoutineProposalId::new(id).ok().map(ProposalName::Routine)
            }
            GymProposalName::Workout { id } => {
                WorkoutProposalId::new(id).ok().map(ProposalName::Workout)
            }
        }
    }
}

// What a person says to a proposal.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "GymVerdict")]
pub enum ProposalVerdict {
    Apply,
    Dismiss,
}

impl From<ProposalVerdict> for Verdict {
    fn from(verdict: ProposalVerdict) -> Self {
        match verdict {
            ProposalVerdict::Apply => Verdict::Apply,
            ProposalVerdict::Dismiss => Verdict::Dismiss,
        }
    }
}

impl From<Verdict> for ProposalVerdict {
    fn from(verdict: Verdict) -> Self {
        match verdict {
            Verdict::Apply => ProposalVerdict::Apply,
            Verdict::Dismiss => ProposalVerdict::Dismiss,
        }
    }
}

// A proposal as its card and its sheet show it.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "GymProposal")]
pub struct ProposalOut {
    pub name: GymProposalName,
    pub target: GymProposalTarget,
    pub standing: GymProposalStanding,
    // What the account makes of what was said to it on this phone, for as long as that is not done.
    pub sent: Option<GymSentDecision>,
    // The movement that was logged since, where that is what left it behind.
    pub logged_since: Option<String>,
    pub summary: String,
    // Whether Coach made it, and not an agent the person connected.
    pub is_coach_s: bool,
    // The name such an agent goes by, where it gave one.
    pub agent: Option<String>,
    // The conversation it was made in, none where that is gone.
    pub thread: Option<String>,
    // When the account took it, none until it has.
    pub made_at_ms: Option<i64>,
    pub settled_at_ms: Option<i64>,
    // When the routine it removes was last done, none where nobody can say or it never was.
    pub last_done_at_ms: Option<i64>,
    // None where it was decided before anybody counted them.
    pub change_count: Option<u32>,
    pub changes: Vec<GymChange>,
    // How many movements it leaves as they are.
    pub unchanged: u32,
}

impl From<&ProposalCard> for ProposalOut {
    fn from(card: &ProposalCard) -> Self {
        let source = card.source();

        ProposalOut {
            name: GymProposalName::from(card.name()),
            target: GymProposalTarget::from(card.target()),
            standing: GymProposalStanding::from(card.standing()),
            sent: card.sent().map(GymSentDecision::from),
            logged_since: card.logged_since().map(|id| id.as_str().to_owned()),
            summary: card.summary().to_owned(),
            is_coach_s: match source.door() {
                Door::Ask => true,
                Door::Mcp => false,
            },
            agent: source.agent().map(str::to_owned),
            thread: source.thread().map(|thread| thread.as_str().to_owned()),
            made_at_ms: card.made_at().map(EpochOut::millis),
            settled_at_ms: card.settled_at().map(EpochOut::millis),
            last_done_at_ms: card.last_done_at().map(EpochOut::millis),
            change_count: card.change_count(),
            changes: card.blocks().iter().map(GymChange::from).collect(),
            unchanged: card.unchanged() as u32,
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum GymProposalTarget {
    Routine {
        id: String,
        // As it was called when it was proposed, or as it is. None where it is gone and nobody kept it.
        name: Option<String>,
        is_removal: bool,
    },
    Workout {
        id: String,
    },
}

impl From<&ProposalTarget> for GymProposalTarget {
    fn from(target: &ProposalTarget) -> Self {
        match target {
            ProposalTarget::Routine {
                id,
                name,
                is_removal,
            } => GymProposalTarget::Routine {
                id: id.as_str().to_owned(),
                name: name.as_ref().map(|name| name.as_str().to_owned()),
                is_removal: *is_removal,
            },
            ProposalTarget::Workout(id) => GymProposalTarget::Workout {
                id: id.as_str().to_owned(),
            },
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum GymProposalStanding {
    Waiting,
    Decided { verdict: ProposalVerdict },
    // It can no longer be applied, and why.
    Outdated { why: OutdatedBy },
}

impl From<ProposalStanding> for GymProposalStanding {
    fn from(standing: ProposalStanding) -> Self {
        match standing {
            ProposalStanding::Waiting => GymProposalStanding::Waiting,
            ProposalStanding::Decided(verdict) => GymProposalStanding::Decided {
                verdict: ProposalVerdict::from(verdict),
            },
            ProposalStanding::Outdated(outdated) => GymProposalStanding::Outdated {
                why: OutdatedBy::from(outdated),
            },
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum GymSentDecision {
    // The account has yet to answer it.
    Unanswered { verdict: ProposalVerdict },
    // It was applied here, and the account would not have it.
    NotApplied { why: GymNotApplied },
}

impl From<SentDecision> for GymSentDecision {
    fn from(sent: SentDecision) -> Self {
        match sent {
            SentDecision::Unanswered(verdict) => GymSentDecision::Unanswered {
                verdict: ProposalVerdict::from(verdict),
            },
            SentDecision::NotApplied(why) => GymSentDecision::NotApplied {
                why: GymNotApplied::from(why),
            },
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum GymNotApplied {
    Outdated { by: OutdatedBy },
    // It was answered on another device before.
    Settled,
    RoutineGone,
    // A fault of ours, for which a person can only try again.
    Other,
}

impl From<NotApplied> for GymNotApplied {
    fn from(why: NotApplied) -> Self {
        match why {
            NotApplied::Outdated(outdated) => GymNotApplied::Outdated {
                by: OutdatedBy::from(outdated),
            },
            NotApplied::Settled => GymNotApplied::Settled,
            NotApplied::RoutineGone => GymNotApplied::RoutineGone,
            NotApplied::Other => GymNotApplied::Other,
        }
    }
}

// What left a proposal behind.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "GymOutdatedBy")]
pub enum OutdatedBy {
    // Another version of it.
    Replaced,
    RoutineChanged,
    // A proposal over the same that was applied.
    Superseded,
    WorkoutFinished,
    WorkoutChanged,
    // The workout went on to what it would change.
    WorkoutMoved,
}

impl From<Outdated> for OutdatedBy {
    fn from(outdated: Outdated) -> Self {
        match outdated {
            Outdated::Replaced => OutdatedBy::Replaced,
            Outdated::RoutineChanged => OutdatedBy::RoutineChanged,
            Outdated::Superseded => OutdatedBy::Superseded,
            Outdated::WorkoutFinished => OutdatedBy::WorkoutFinished,
            Outdated::WorkoutChanged => OutdatedBy::WorkoutChanged,
            Outdated::WorkoutMoved => OutdatedBy::WorkoutMoved,
        }
    }
}

// One change of a proposal's: a new name, which is of no movement, or what becomes of one.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct GymChange {
    pub kind: GymChangeKind,
    pub movement: Option<String>,
    pub values: Vec<GymChangedValue>,
}

impl From<&ChangeBlock> for GymChange {
    fn from(block: &ChangeBlock) -> Self {
        GymChange {
            kind: GymChangeKind::from(block.kind()),
            movement: block.movement().map(MovementId::as_str).map(str::to_owned),
            values: block.values().iter().map(GymChangedValue::from).collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum GymChangeKind {
    Renamed,
    Moved,
    Retargeted,
    Removed,
    Added,
}

impl From<ChangeKind> for GymChangeKind {
    fn from(kind: ChangeKind) -> Self {
        match kind {
            ChangeKind::Renamed => GymChangeKind::Renamed,
            ChangeKind::Moved => GymChangeKind::Moved,
            ChangeKind::Retargeted => GymChangeKind::Retargeted,
            ChangeKind::Removed => GymChangeKind::Removed,
            ChangeKind::Added => GymChangeKind::Added,
        }
    }
}

// Which sides of a change there are: what is new had nothing before, and what is gone has nothing after.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum GymSides {
    Changed,
    Same,
    New,
    Gone,
}

impl<T> From<&Sides<T>> for GymSides {
    fn from(sides: &Sides<T>) -> Self {
        match sides {
            Sides::Changed { .. } => GymSides::Changed,
            Sides::Same(_) => GymSides::Same,
            Sides::New(_) => GymSides::New,
            Sides::Gone(_) => GymSides::Gone,
        }
    }
}

// One line of a change. A side that `sides` says is there may still be none: reps that are none are as many as go, a load that is none is last time's, and a rest that is none is the phone's own. Places and sets are counted from none.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum GymChangedValue {
    Name {
        sides: GymSides,
        before: Option<String>,
        after: Option<String>,
    },
    Place {
        sides: GymSides,
        before: Option<u32>,
        after: Option<u32>,
    },
    SetCount {
        sides: GymSides,
        before: Option<u32>,
        after: Option<u32>,
    },
    Reps {
        sides: GymSides,
        before: Option<u32>,
        after: Option<u32>,
    },
    LoadKg {
        sides: GymSides,
        before: Option<f64>,
        after: Option<f64>,
    },
    // Where one side asks for nothing: no sets at all.
    Target {
        sides: GymSides,
        before: Option<Vec<PlanSet>>,
        after: Option<Vec<PlanSet>>,
    },
    Set {
        number: u32,
        sides: GymSides,
        before: Option<PlanSet>,
        after: Option<PlanSet>,
    },
    RestSeconds {
        sides: GymSides,
        before: Option<u32>,
        after: Option<u32>,
    },
}

impl From<&ChangedValue> for GymChangedValue {
    fn from(value: &ChangedValue) -> Self {
        let name = |name: &Name| name.as_str().to_owned();
        let count = |count: &usize| *count as u32;
        let reps = |reps: &Option<TargetReps>| reps.map(TargetReps::count);
        let load = |load: &Option<HeldLoad>| load.map(HeldLoad::kg);
        let sets = |sets: &Vec<SetTarget>| sets.iter().map(PlanSet::from).collect();
        let rest = |rest: &Option<RestSeconds>| rest.map(RestSeconds::count);

        match value {
            ChangedValue::Name(sides) => GymChangedValue::Name {
                sides: GymSides::from(sides),
                before: sides.before().map(name),
                after: sides.after().map(name),
            },
            ChangedValue::Place(sides) => GymChangedValue::Place {
                sides: GymSides::from(sides),
                before: sides.before().map(count),
                after: sides.after().map(count),
            },
            ChangedValue::SetCount(sides) => GymChangedValue::SetCount {
                sides: GymSides::from(sides),
                before: sides.before().map(count),
                after: sides.after().map(count),
            },
            ChangedValue::Reps(sides) => GymChangedValue::Reps {
                sides: GymSides::from(sides),
                before: sides.before().and_then(reps),
                after: sides.after().and_then(reps),
            },
            ChangedValue::Load(sides) => GymChangedValue::LoadKg {
                sides: GymSides::from(sides),
                before: sides.before().and_then(load),
                after: sides.after().and_then(load),
            },
            ChangedValue::Target(sides) => GymChangedValue::Target {
                sides: GymSides::from(sides),
                before: sides.before().map(sets),
                after: sides.after().map(sets),
            },
            ChangedValue::Set { number, target } => GymChangedValue::Set {
                number: count(number),
                sides: GymSides::from(target),
                before: target.before().map(PlanSet::from),
                after: target.after().map(PlanSet::from),
            },
            ChangedValue::Rest(sides) => GymChangedValue::RestSeconds {
                sides: GymSides::from(sides),
                before: sides.before().and_then(rest),
                after: sides.after().and_then(rest),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use device_kit::draft::{Draft, RecordWrite};
    use sync_core::id::RecordId;
    use sync_core::json::Json;

    use super::*;
    use crate::gym::{GymEndOut, GymRefusalOut, PlanLine, TypedRoutineIn};
    use crate::testing::Folder;

    #[test]
    fn proposals_are_read_in_windows_and_a_word_said_to_one_stands() {
        let folder = Folder::new("proposals");
        let device = folder.device();
        let squats = PlanLine {
            movement: "back-squat".to_owned(),
            sets: None,
            rest_seconds: None,
        };
        let routine = TypedRoutineIn {
            id: "big-routine".to_owned(),
            is_new: true,
            name: "Big day".to_owned(),
            lines: vec![squats],
            movements: vec![],
        };
        let saved = device.save_routine(device.gym().gym.unwrap(), routine);
        assert_eq!(saved.end, GymEndOut::Done);

        let text = |text: &str| Json::String(text.into());
        let proposal = |id: &str, door: &str| {
            RecordWrite::create("proposal", RecordId::named(id))
                .with_value("routineId", text("big-routine"))
                .with_value("intent", text("remove"))
                .with_value("proposedName", text("Big day"))
                .with_value("summary", text("Fewer days"))
                .with_value("changes", Json::Array([].into()))
                .with_value("door", text(door))
        };
        let first = proposal("first-proposal", "ask");
        let second = proposal("second-proposal", "mcp");
        folder.plant(Draft::new().with(first).with(second));

        let board = device.gym_proposals().proposals.unwrap();
        let window = |first: u32, count: u32| -> Vec<bool> {
            let shown = board.window(first, count).unwrap();
            shown.into_iter().map(|proposal| proposal.is_coach_s).collect()
        };
        let all = window(0, 5);
        assert_eq!(
            (all.len(), all.contains(&true), all.contains(&false)),
            (2, true, true)
        );
        assert_eq!([window(0, 1), window(1, 5)].concat(), all);
        assert_eq!(window(2, 5), Vec::<bool>::new());

        let name = |id: &str| GymProposalName::Routine { id: id.to_owned() };
        let coach_s = board.find(name("first-proposal")).unwrap().unwrap();
        assert!(coach_s.is_coach_s);
        let waiting = board.waiting_on("big-routine".to_owned()).unwrap().unwrap();
        let decide = |verdict: ProposalVerdict| {
            let GymProposalName::Routine { id } = &waiting.name else {
                panic!("it is a routine's");
            };
            device.decide_gym_proposal(board.clone(), name(id), verdict).end
        };
        assert_eq!(decide(ProposalVerdict::Dismiss), GymEndOut::Done);
        let settled = GymRefusalOut::ProposalSettled {
            verdict: ProposalVerdict::Dismiss,
        };
        assert_eq!(
            decide(ProposalVerdict::Apply),
            GymEndOut::Refused { refusal: settled }
        );

        // No account has taken it, and no workout of its routine was ever done.
        let board = device.gym_proposals().proposals.unwrap();
        let settled = board.find(waiting.name).unwrap().unwrap();
        assert!(settled.settled_at_ms.is_some());
        assert_eq!((settled.made_at_ms, settled.last_done_at_ms), (None, None));
    }

    #[test]
    fn what_left_a_proposal_behind_keeps_its_name() {
        let outdated = [
            Outdated::Replaced,
            Outdated::RoutineChanged,
            Outdated::Superseded,
            Outdated::WorkoutFinished,
            Outdated::WorkoutChanged,
            Outdated::WorkoutMoved,
        ];

        for outdated in outdated {
            let told = OutdatedBy::from(outdated);
            assert_eq!(format!("{told:?}"), format!("{outdated:?}"));
        }
    }

    #[test]
    fn each_side_of_a_change_that_is_there_crosses_even_where_it_leaves_the_target_open() {
        let reps = |sides: Sides<Option<u32>>| {
            let count = |reps: &Option<u32>| reps.map(|reps| TargetReps::new(reps.into()).unwrap());
            GymChangedValue::from(&ChangedValue::Reps(sides.map(count)))
        };
        let told =
            |sides: GymSides, before: Option<u32>, after: Option<u32>| GymChangedValue::Reps {
                sides,
                before,
                after,
            };

        assert_eq!(
            reps(Sides::Changed {
                from: Some(5),
                to: None
            }),
            told(GymSides::Changed, Some(5), None)
        );
        assert_eq!(
            reps(Sides::Same(Some(5))),
            told(GymSides::Same, Some(5), Some(5))
        );
        assert_eq!(reps(Sides::New(None)), told(GymSides::New, None, None));
        assert_eq!(
            reps(Sides::Gone(Some(5))),
            told(GymSides::Gone, Some(5), None)
        );
    }

    #[test]
    fn every_line_of_a_change_crosses_with_what_was_first() {
        let set = |reps: i64, kg: f64| {
            let reps = TargetReps::new(reps).unwrap();
            SetTarget::new(Some(reps), Some(HeldLoad::new(kg).unwrap()))
        };
        let shown = |reps: u32, kg: f64| PlanSet {
            reps: Some(reps),
            load_kg: Some(kg),
        };
        let count = |from: usize, to: usize| Sides::Changed { from, to };
        let rest = |seconds: i64| Some(RestSeconds::new(seconds).unwrap());

        let values = [
            ChangedValue::Name(Sides::Changed {
                from: Name::new("Big day"),
                to: Name::new("Small day"),
            }),
            ChangedValue::Place(count(0, 2)),
            ChangedValue::SetCount(count(3, 4)),
            ChangedValue::Load(Sides::Changed {
                from: Some(HeldLoad::new(80.0).unwrap()),
                to: None,
            }),
            ChangedValue::Target(Sides::Changed {
                from: vec![],
                to: vec![set(5, 80.0), set(3, 90.0)],
            }),
            ChangedValue::Set {
                number: 1,
                target: Sides::Changed {
                    from: set(5, 80.0),
                    to: set(3, 90.0),
                },
            },
            ChangedValue::Rest(Sides::Changed {
                from: rest(60),
                to: rest(90),
            }),
        ];

        assert_eq!(
            values.each_ref().map(GymChangedValue::from),
            [
                GymChangedValue::Name {
                    sides: GymSides::Changed,
                    before: Some("Big day".to_owned()),
                    after: Some("Small day".to_owned()),
                },
                GymChangedValue::Place {
                    sides: GymSides::Changed,
                    before: Some(0),
                    after: Some(2),
                },
                GymChangedValue::SetCount {
                    sides: GymSides::Changed,
                    before: Some(3),
                    after: Some(4),
                },
                GymChangedValue::LoadKg {
                    sides: GymSides::Changed,
                    before: Some(80.0),
                    after: None,
                },
                GymChangedValue::Target {
                    sides: GymSides::Changed,
                    before: Some(vec![]),
                    after: Some(vec![shown(5, 80.0), shown(3, 90.0)]),
                },
                GymChangedValue::Set {
                    number: 1,
                    sides: GymSides::Changed,
                    before: Some(shown(5, 80.0)),
                    after: Some(shown(3, 90.0)),
                },
                GymChangedValue::RestSeconds {
                    sides: GymSides::Changed,
                    before: Some(60),
                    after: Some(90),
                },
            ]
        );
    }

    #[test]
    fn a_proposal_s_name_comes_back_from_kotlin_as_it_went() {
        let names = [
            ProposalName::Routine(RoutineProposalId::new("big-proposal").unwrap()),
            ProposalName::Workout(WorkoutProposalId::new("big-proposal").unwrap()),
        ];

        for name in names {
            assert_eq!(GymProposalName::from(&name).name(), Some(name));
        }
        let blank = GymProposalName::Routine { id: String::new() };
        assert_eq!(blank.name(), None);
    }
}
