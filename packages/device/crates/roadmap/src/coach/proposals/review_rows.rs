use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::ids::{KindId, StepId};
use product_roadmap::reads::graph::StepState;
use product_roadmap::records::{Kind, Life, Step};
use product_roadmap::roadmap::Roadmap;
use sync_core::json::Json;

use crate::coach::proposals::change::{Change, NewStep};
use crate::coach::proposals::review_row::{
    Follower, NamedStep, RemovalCost, ReviewRow, RowEffect, Touched,
};
use crate::coach::standing_roadmap::{KnownState, StandingRoadmap};

// The roadmap before a set of changes and after it.
#[derive(Clone, Copy)]
pub struct FoldedPair<'r> {
    before: &'r StandingRoadmap<'r>,
    after: &'r StandingRoadmap<'r>,
}

impl<'r> FoldedPair<'r> {
    pub fn new(before: &'r StandingRoadmap<'r>, after: &'r StandingRoadmap<'r>) -> FoldedPair<'r> {
        FoldedPair { before, after }
    }
}

// The changes of a record as a person reads them: a row for each step or kind they touch, in the order they first do.
pub struct ReviewRows {
    changes: Vec<Change>,
    step_labels: BTreeMap<StepId, String>,
    kind_labels: BTreeMap<KindId, String>,
    added: BTreeSet<StepId>,
}

impl ReviewRows {
    // One that this build does not know as a change is passed over.
    pub fn new(record: &[Json]) -> ReviewRows {
        let changes = record.iter().filter_map(|change| Change::new(change).ok());
        let mut rows = ReviewRows {
            changes: changes.collect(),
            step_labels: BTreeMap::new(),
            kind_labels: BTreeMap::new(),
            added: BTreeSet::new(),
        };

        for change in &rows.changes {
            for step in change.new_steps() {
                rows.added.insert(step.id().clone());
                rows.step_labels.insert(step.id().clone(), step.label().to_owned());
            }
            match change {
                Change::Rename { step, label }
                | Change::Merge {
                    kept: step,
                    label: Some(label),
                    ..
                } => {
                    rows.step_labels.insert(step.clone(), label.clone());
                }
                Change::AddKind { kind, label, .. } | Change::RenameKind { kind, label } => {
                    rows.kind_labels.insert(kind.clone(), label.clone());
                }
                Change::Merge { label: None, .. }
                | Change::AddStep { .. }
                | Change::RemoveStep(_)
                | Change::Describe { .. }
                | Change::SetKind { .. }
                | Change::Connect(_)
                | Change::Disconnect(_)
                | Change::Split { .. }
                | Change::SetProgress { .. }
                | Change::RecolorKind { .. } => {}
            }
        }
        rows
    }

    pub fn count(&self) -> usize {
        self.changes.iter().map(Touched::new).collect::<BTreeSet<Touched>>().len()
    }

    // Every step the changes name, those they add among them.
    pub fn steps_named(&self) -> Vec<StepId> {
        let named = self.changes.iter().flat_map(Change::steps_named);
        let named: BTreeSet<&StepId> = named.chain(&self.added).collect();

        named.into_iter().cloned().collect()
    }

    pub fn kinds_named(&self) -> Vec<KindId> {
        let named: BTreeSet<&KindId> = self.changes.iter().flat_map(Change::kinds_named).collect();

        named.into_iter().cloned().collect()
    }

    // As the record alone says them, by the names the changes give or the roadmap holds, and with no word of what follows from them.
    pub fn recorded(&self, roadmap: Option<&Roadmap>) -> Vec<ReviewRow> {
        self.rows(roadmap, None)
    }

    pub fn folded(&self, pair: FoldedPair<'_>) -> Vec<ReviewRow> {
        self.rows(Some(pair.before.roadmap()), Some(pair))
    }

    // The steps the changes name that were deleted since, each once.
    pub fn deleted(&self, roadmap: &StandingRoadmap<'_>) -> Vec<NamedStep> {
        let mut told: BTreeSet<&StepId> = BTreeSet::new();
        let named = self.changes.iter().flat_map(Change::steps_named);

        let named = named.filter(|step| !self.added.contains(step) && told.insert(step));
        let gone = named.filter(|step| !roadmap.graph().is_present(step));
        let gone = gone.filter_map(|step| roadmap.roadmap().step(step));
        gone.map(|step| NamedStep::new(step.id().clone(), step.label().to_owned())).collect()
    }

    fn rows(&self, roadmap: Option<&Roadmap>, folded: Option<FoldedPair<'_>>) -> Vec<ReviewRow> {
        let after = folded.map(|folded| folded.after);
        let mut order: Vec<Touched> = Vec::new();
        let mut rows: BTreeMap<Touched, ReviewRow> = BTreeMap::new();

        for change in &self.changes {
            let touched = Touched::new(change);
            let row = rows.remove(&touched).unwrap_or_else(|| {
                order.push(touched.clone());
                let label = match &touched {
                    Touched::Step(step) => self.step_label(step, roadmap, after),
                    Touched::Kind(kind) => self.kind_label(kind, roadmap, after),
                };
                ReviewRow::new(touched.clone(), label)
            });

            let effects = self.effects(change, roadmap, folded);
            let row = row.with_op(change.op());
            let row = effects.into_iter().fold(row, ReviewRow::with);
            let row = match (touched.step(), after) {
                (Some(step), Some(after)) if !row.drops().is_empty() => {
                    let is_there = after.graph().is_present(step);
                    let unlocks = if is_there {
                        after.graph().unlocks(step).len()
                    } else {
                        0
                    };
                    row.with_unlocks(unlocks)
                }
                (Some(_) | None, Some(_) | None) => row,
            };
            rows.insert(touched, row);
        }

        order.iter().filter_map(|touched| rows.remove(touched)).collect()
    }

    fn effects(
        &self,
        change: &Change,
        roadmap: Option<&Roadmap>,
        folded: Option<FoldedPair<'_>>,
    ) -> Vec<RowEffect> {
        let after = folded.map(|folded| folded.after);
        let named = |step: &StepId| self.named(step, roadmap, after);
        let held = |step: &StepId| roadmap.and_then(|roadmap| roadmap.step(step));
        let held_kind = |kind: &KindId| roadmap.and_then(|roadmap| roadmap.kind(kind));
        let renames = |step: &StepId| RowEffect::Renames {
            from: held(step).map(|step| step.label().to_owned()),
        };
        let describes = |step: &StepId, said: &str| {
            let now = after.and_then(|after| ReviewRows::shown(after, step));
            RowEffect::Describes {
                from: held(step).map(Step::description).unwrap_or_default().to_owned(),
                to: now.map_or(said, Step::description).to_owned(),
            }
        };
        let wears = |kind: &KindId| RowEffect::Wears {
            kind: kind.clone(),
            label: self.kind_label(kind, roadmap, after),
        };
        let costs = |step: &StepId, into: Option<&StepId>| {
            folded.map(|folded| RowEffect::Costs(self.cost(step, into, folded)))
        };

        match change {
            Change::AddStep {
                step,
                prerequisites,
            } => {
                let followed = after.map(|after| ReviewRows::followed(after, step.id()));
                let requires = match &followed {
                    Some(followed) => followed.iter().map(&named).collect(),
                    None => prerequisites.iter().map(named).collect(),
                };
                let worn = step.kind().map(wears);
                let added = [RowEffect::Adds, RowEffect::Requires(requires)];
                added.into_iter().chain(worn).collect()
            }
            Change::RemoveStep(step) => {
                [RowEffect::Removes].into_iter().chain(costs(step, None)).collect()
            }
            Change::Rename { step, .. } => vec![renames(step)],
            Change::Describe {
                step,
                description,
                links,
            } => {
                let described = description.as_ref().map(|said| describes(step, said));
                let links = links.as_ref().map(|_| RowEffect::ChangesLinks);
                described.into_iter().chain(links).collect()
            }
            Change::SetKind { kind, .. } => vec![wears(kind)],
            Change::Connect(link) => vec![RowEffect::Requires(vec![named(link.from())])],
            Change::Disconnect(link) => vec![RowEffect::Drops(named(link.from()))],
            Change::Merge {
                kept,
                removed,
                label,
                description,
            } => {
                let label_before = held(removed).map(Step::label).unwrap_or_default().to_owned();
                let taken = RowEffect::TakesIn(NamedStep::new(removed.clone(), label_before));
                let renamed = label.as_ref().map(|_| renames(kept));
                let described = description.as_ref().map(|said| describes(kept, said));
                let effects = [taken].into_iter().chain(costs(removed, Some(kept)));
                effects.chain(renamed).chain(described).collect()
            }
            Change::Split { parts, .. } => {
                let parts = parts.iter().map(NewStep::id).map(named).collect();
                vec![RowEffect::Removes, RowEffect::SplitsInto(parts)]
            }
            Change::SetProgress { status, .. } => vec![RowEffect::Marks(*status)],
            Change::AddKind { hue, .. } => vec![
                RowEffect::Adds,
                RowEffect::Recolors {
                    from: None,
                    to: *hue,
                },
            ],
            Change::RenameKind { kind, .. } => vec![RowEffect::Renames {
                from: held_kind(kind).map(|kind| kind.label().to_owned()),
            }],
            Change::RecolorKind { kind, hue } => vec![RowEffect::Recolors {
                from: held_kind(kind).map(Kind::hue),
                to: *hue,
            }],
        }
    }

    // Read after the whole set. The step another folds into bears none of it.
    fn cost(&self, gone: &StepId, into: Option<&StepId>, folded: FoldedPair<'_>) -> RemovalCost {
        let FoldedPair { before, after } = folded;
        let roadmap = Some(before.roadmap());
        let named = |step: &StepId| self.named(step, roadmap, Some(after));

        let kept = before.roadmap().steps().iter().filter(|step| step.present()).map(Step::id);
        let kept = kept.filter(|step| ReviewRows::followed(before, step).contains(gone));
        let added = self.changes.iter().filter_map(|change| match change {
            Change::AddStep {
                step,
                prerequisites,
            } => prerequisites.contains(gone).then_some(step.id()),
            Change::Connect(link) => {
                (link.from() == gone && self.added.contains(link.to())).then_some(link.to())
            }
            Change::RemoveStep(_)
            | Change::Rename { .. }
            | Change::Describe { .. }
            | Change::SetKind { .. }
            | Change::Disconnect(_)
            | Change::Merge { .. }
            | Change::Split { .. }
            | Change::SetProgress { .. }
            | Change::AddKind { .. }
            | Change::RenameKind { .. }
            | Change::RecolorKind { .. } => None,
        });

        let mut told: BTreeSet<&StepId> = BTreeSet::new();
        let followers = kept.chain(added).filter(|step| told.insert(step));
        let followers = followers.filter(|&step| Some(step) != into);
        let followers = followers.filter(|step| after.graph().is_present(step)).map(|step| {
            let follows = ReviewRows::followed(after, step);
            Follower::new(named(step), follows.iter().map(named).collect())
        });
        RemovalCost::new(ReviewRows::is_done(before, gone), followers.collect())
    }

    fn named(
        &self,
        step: &StepId,
        roadmap: Option<&Roadmap>,
        after: Option<&StandingRoadmap<'_>>,
    ) -> NamedStep {
        let label = self.step_label(step, roadmap, after);

        NamedStep::new(step.clone(), label).added(self.added.contains(step))
    }

    fn step_label(
        &self,
        step: &StepId,
        roadmap: Option<&Roadmap>,
        after: Option<&StandingRoadmap<'_>>,
    ) -> String {
        let shown = after.and_then(|after| ReviewRows::shown(after, step)).map(Step::label);
        let said = shown.or(self.step_labels.get(step).map(String::as_str));
        let held = roadmap.and_then(|roadmap| roadmap.step(step)).map(Step::label);

        said.or(held).unwrap_or_default().to_owned()
    }

    fn kind_label(
        &self,
        kind: &KindId,
        roadmap: Option<&Roadmap>,
        after: Option<&StandingRoadmap<'_>>,
    ) -> String {
        let shown = after.and_then(|after| after.roadmap().kind(kind)).map(Kind::label);
        let said = shown.or(self.kind_labels.get(kind).map(String::as_str));
        let held = roadmap.and_then(|roadmap| roadmap.kind(kind)).map(Kind::label);

        said.or(held).unwrap_or_default().to_owned()
    }

    pub fn shown<'r>(roadmap: &StandingRoadmap<'r>, step: &StepId) -> Option<&'r Step> {
        roadmap.roadmap().step(step).filter(|step| roadmap.graph().is_present(step.id()))
    }

    pub fn is_done(roadmap: &StandingRoadmap<'_>, step: &StepId) -> bool {
        roadmap.state(step) == Some(KnownState::Is(StepState::Complete))
    }

    // What a step follows, and nothing of one that is not shown.
    pub fn followed(roadmap: &StandingRoadmap<'_>, step: &StepId) -> Vec<StepId> {
        if !roadmap.graph().is_present(step) {
            return Vec::new();
        }

        let followed = roadmap.graph().followed(step).into_iter();
        followed.map(|followed| followed.step().id().clone()).collect()
    }
}
