use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::ids::TreeId;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::input::CallInput;
use crate::coach::proposals::change::Change;
use crate::coach::proposals::fold::ProposalFold;
use crate::coach::proposals::sent_change::SentChange;
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::standing::StandingRoadmaps;
use crate::coach::turn_reads::TurnReads;

// A set of changes to one of the person's roadmaps, which nobody but the person applies.
pub struct ProposeRoadmapChange<'c> {
    named: &'c str,
    changes: Vec<SentChange<'c>>,
}

impl<'c> ProposeRoadmapChange<'c> {
    pub const NAME: &'static str = "propose_roadmap_change";
    // As many as the record keeps.
    pub const MAX_CHANGES: usize = 100;

    pub fn new(input: &'c Json) -> Result<ProposeRoadmapChange<'c>, CoachRefusal> {
        let changes = input.get("changes").and_then(Json::as_array);

        Ok(ProposeRoadmapChange {
            named: CallInput::new(input).text("treeId")?,
            changes: changes.ok_or(CallInput::malformed())?.iter().map(SentChange::new).collect(),
        })
    }

    // `proposed` are the roadmaps that the turn has proposed about already.
    pub fn answer<'s>(
        &self,
        roadmaps: &'s StandingRoadmaps,
        about: Option<TreeId>,
        reads: &'s TurnReads,
        proposed: &BTreeSet<TreeId>,
    ) -> Result<ProposedChange<'c, 's>, CoachRefusal> {
        let refused = |code| CoachRefusal::naming(code, self.named);
        if proposed.iter().any(|tree| tree.text() == self.named) {
            return Err(refused(RefusalCode::OneProposal));
        }
        let roadmap = roadmaps.open(self.named, about)?;
        if !roadmap.copy().is_own() {
            return Err(refused(RefusalCode::NotOwner));
        }
        if self.changes.len() > ProposeRoadmapChange::MAX_CHANGES {
            let over = CoachRefusal::new(RefusalCode::OverLimit);
            return Err(over.with_place(ProposeRoadmapChange::MAX_CHANGES));
        }

        let leaving = roadmap.copy().leaving();
        let mut fold = ProposalFold::new(roadmaps, roadmap.tree(), Some(reads))?;
        let mut given: BTreeSet<&str> = BTreeSet::new();
        for (at, change) in self.changes.iter().enumerate() {
            let named = change.steps_named().into_iter();
            let mut named = named.filter(|step| leaving.iter().any(|gone| gone.as_str() == *step));
            let not_ready =
                named.next().map(|step| CoachRefusal::naming(RefusalCode::RoadmapNotReady, step));
            if let Some(refusal) = not_ready.or(change.refusal(&given)) {
                return Err(refusal.with_place(at));
            }

            given.extend(change.refs());
            let folded = Change::new(&change.recorded(&BTreeMap::new()));
            let folded = folded.and_then(|change| fold.with(&change));
            fold = folded.map_err(|refusal| refusal.with_place(at))?;
        }

        Ok(ProposedChange {
            changes: self.changes.clone(),
            fold,
        })
    }
}

// What a proposal's record keeps of a set, and what the model is told of it.
#[derive(Clone)]
pub struct MintedProposal {
    changes: Json,
    base: Json,
    result: Json,
}

impl MintedProposal {
    pub fn new(changes: Json, base: Json, result: Json) -> MintedProposal {
        MintedProposal {
            changes,
            base,
            result,
        }
    }

    pub fn changes(&self) -> &Json {
        &self.changes
    }

    pub fn base(&self) -> &Json {
        &self.base
    }

    pub fn result(&self) -> &Json {
        &self.result
    }
}

// A set that the roadmap takes, before its proposal, its steps and its kinds have ids.
pub struct ProposedChange<'c, 's> {
    changes: Vec<SentChange<'c>>,
    fold: ProposalFold<'s>,
}

impl ProposedChange<'_, '_> {
    pub const MAX_CHANGES_BYTES: usize = 65_536;
    pub const MAX_BASE_BYTES: usize = 262_144;

    // The names it gives new steps and new kinds, each with whether it is a kind's, in the order they are to have ids.
    pub fn refs(&self) -> Vec<(&str, bool)> {
        let refs = self.changes.iter().flat_map(|change| {
            let is_kind = change.adds_kind();
            change.refs().into_iter().map(move |name| (name, is_kind))
        });

        refs.collect()
    }

    // Every new step and kind under its id, by which the record goes from then on.
    pub fn minted(
        &self,
        proposal: &str,
        ids: &BTreeMap<String, String>,
    ) -> Result<MintedProposal, CoachRefusal> {
        let changes = self.changes.iter().map(|change| change.recorded(ids));
        let changes = Json::Array(changes.collect());
        let base = self.fold.base().iter().map(|part| part.clone().with_minted(ids).json());
        let base = Json::Array(base.collect());
        let bytes = |list: &Json| Canonical::new(list).as_str().len();
        let is_over = bytes(&changes) > ProposedChange::MAX_CHANGES_BYTES
            || bytes(&base) > ProposedChange::MAX_BASE_BYTES;
        if is_over {
            return Err(CoachRefusal::new(RefusalCode::OverLimit));
        }

        let removes = self.fold.removals().iter().map(|removal| {
            let step = removal.step().as_str();
            removal.json(ids.get(step).map_or(step, String::as_str))
        });
        let result = ObjectBuilder::new()
            .str("proposalId", proposal)
            .json("removes", Json::Array(removes.collect()));
        Ok(MintedProposal::new(changes, base, result.object()))
    }
}
