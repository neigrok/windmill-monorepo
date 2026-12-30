use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::ids::{FracKey, KindId, StepId, TreeId};
use product_roadmap::records::{Hue, Kind, Life};
use product_roadmap::time::RecordStamp;
use sync_core::json::Json;

use crate::coach::proposals::fold::ProposalFold;
use crate::coach::proposals::review_row::{NamedStep, ReviewRow};
use crate::coach::proposals::review_rows::{FoldedPair, ReviewRows};
use crate::coach::refusal::CoachRefusal;
use crate::coach::standing::StandingRoadmaps;
use crate::coach::standing_roadmap::StandingRoadmap;

// What a proposal does to a step, a kind or a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewMark {
    Kept,
    Added,
    Changed,
    Removed,
}

impl ReviewMark {
    pub fn name(self) -> &'static str {
        match self {
            ReviewMark::Kept => "kept",
            ReviewMark::Added => "added",
            ReviewMark::Changed => "changed",
            ReviewMark::Removed => "removed",
        }
    }
}

// A step of the roadmap as it stands and as the proposal leaves it, both drawn at once.
#[derive(Clone, PartialEq)]
pub struct ReviewStep {
    id: StepId,
    label: String,
    color: Hue,
    ord: Option<FracKey>,
    born: RecordStamp,
    is_there: bool,
    mark: ReviewMark,
    fields: Vec<&'static str>,
    is_done: bool,
    follows: Vec<(StepId, ReviewMark)>,
}

impl ReviewStep {
    fn new(
        step: &StepId,
        before: &StandingRoadmap<'_>,
        after: &StandingRoadmap<'_>,
    ) -> Option<Self> {
        let was = ReviewRows::shown(before, step);
        let now = ReviewRows::shown(after, step);
        let shown = now.or(was)?;

        let was_done = ReviewRows::is_done(before, step);
        let is_done = ReviewRows::is_done(after, step);
        let fields = match (was, now) {
            (Some(was), Some(now)) => {
                let differing = [
                    ("color", was.color() != now.color()),
                    ("description", was.description() != now.description()),
                    ("label", was.label() != now.label()),
                    ("links", was.links() != now.links()),
                    ("status", was_done != is_done),
                ];
                let differing = differing.into_iter().filter(|(_, differs)| *differs);
                differing.map(|(field, _)| field).collect()
            }
            (Some(_), None) | (None, Some(_) | None) => Vec::new(),
        };
        let mark = match (was, now) {
            (None, _) => ReviewMark::Added,
            (Some(_), None) => ReviewMark::Removed,
            (Some(_), Some(_)) if fields.is_empty() => ReviewMark::Kept,
            (Some(_), Some(_)) => ReviewMark::Changed,
        };

        let followed = ReviewRows::followed(before, step);
        let follows = ReviewRows::followed(after, step);
        let let_go = followed.iter().filter(|step| !follows.contains(step)).cloned();
        let let_go: Vec<(StepId, ReviewMark)> =
            let_go.map(|step| (step, ReviewMark::Removed)).collect();
        let follows = follows.into_iter().map(|step| match followed.contains(&step) {
            true => (step, ReviewMark::Kept),
            false => (step, ReviewMark::Added),
        });
        Some(ReviewStep {
            id: step.clone(),
            label: shown.label().to_owned(),
            color: shown.color(),
            ord: shown.ord().cloned(),
            born: was.map_or(RecordStamp::Unstamped, |was| was.born().clone()),
            is_there: was.is_some(),
            mark,
            fields,
            is_done: if now.is_some() { is_done } else { was_done },
            follows: follows.chain(let_go).collect(),
        })
    }

    // The steps of a roadmap as they stand, by what the rows of an applied proposal have done to them.
    pub fn standing(now: &StandingRoadmap<'_>, rows: &[ReviewRow]) -> Vec<ReviewStep> {
        let rows: BTreeMap<&StepId, &ReviewRow> =
            rows.iter().filter_map(|row| Some((row.touched().step()?, row))).collect();
        let parts = rows.values().flat_map(|row| row.parts()).map(NamedStep::id);
        let added = rows.iter().filter(|(_, row)| row.is_added()).map(|(step, _)| *step);
        let made: BTreeSet<&StepId> = parts.chain(added).collect();

        let steps = now.roadmap().steps().iter().filter(|step| step.present());
        let steps = steps.map(|step| {
            let id = step.id();
            let row = rows.get(id);
            let came = |followed: &StepId| {
                let requires = row.is_some_and(|row| {
                    row.requires().iter().any(|required| required.id() == followed)
                });
                requires || made.contains(id) || made.contains(followed)
            };
            let follows = ReviewRows::followed(now, id).into_iter().map(|followed| {
                let mark = if came(&followed) {
                    ReviewMark::Added
                } else {
                    ReviewMark::Kept
                };
                (followed, mark)
            });

            ReviewStep {
                id: id.clone(),
                label: step.label().to_owned(),
                color: step.color(),
                ord: step.ord().cloned(),
                born: step.born().clone(),
                is_there: true,
                mark: match (made.contains(id), row) {
                    (true, _) => ReviewMark::Added,
                    (false, Some(_)) => ReviewMark::Changed,
                    (false, None) => ReviewMark::Kept,
                },
                fields: Vec::new(),
                is_done: ReviewRows::is_done(now, id),
                follows: follows.collect(),
            }
        });
        steps.collect()
    }

    pub fn id(&self) -> &StepId {
        &self.id
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn color(&self) -> Hue {
        self.color
    }

    pub fn ord(&self) -> Option<&FracKey> {
        self.ord.as_ref()
    }

    pub fn born(&self) -> &RecordStamp {
        &self.born
    }

    // Whether the roadmap has it by now, which it does not have what is only proposed.
    pub fn is_there(&self) -> bool {
        self.is_there
    }

    pub fn mark(&self) -> ReviewMark {
        self.mark
    }

    // The names of what is otherwise than it stands.
    pub fn fields(&self) -> &[&'static str] {
        &self.fields
    }

    // One that goes, as it stood.
    pub fn is_done(&self) -> bool {
        self.is_done
    }

    pub fn follows(&self) -> &[(StepId, ReviewMark)] {
        &self.follows
    }
}

// A kind that the proposal adds or changes.
#[derive(Clone, PartialEq)]
pub struct ReviewKind {
    id: KindId,
    label: String,
    hue: Hue,
    mark: ReviewMark,
    fields: Vec<&'static str>,
}

impl ReviewKind {
    fn new(kind: &Kind, was: Option<&Kind>) -> Option<ReviewKind> {
        let changed = |fields, mark| ReviewKind {
            id: kind.id().clone(),
            label: kind.label().to_owned(),
            hue: kind.hue(),
            mark,
            fields,
        };
        let Some(was) = was else {
            return Some(changed(Vec::new(), ReviewMark::Added));
        };

        let differing = [
            ("description", was.description() != kind.description()),
            ("hue", was.hue() != kind.hue()),
            ("label", was.label() != kind.label()),
        ];
        let differing = differing.into_iter().filter(|(_, differs)| *differs);
        let fields: Vec<&str> = differing.map(|(field, _)| field).collect();
        (!fields.is_empty()).then(|| changed(fields, ReviewMark::Changed))
    }

    pub fn id(&self) -> &KindId {
        &self.id
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }

    pub fn mark(&self) -> ReviewMark {
        self.mark
    }

    pub fn fields(&self) -> &[&'static str] {
        &self.fields
    }
}

// What a proposal would do to its roadmap as that stands now. A step or a link that goes keeps its place beside those that stay.
#[derive(Clone, PartialEq)]
pub struct ProposalReview {
    steps: Vec<ReviewStep>,
    kinds: Vec<ReviewKind>,
    rows: Vec<ReviewRow>,
    // Once it is applied.
    done: usize,
    total: usize,
}

impl ProposalReview {
    // The refusal is of the first change that the roadmap does not take any more.
    pub fn new(
        roadmaps: &StandingRoadmaps,
        tree: TreeId,
        changes: &[Json],
    ) -> Result<ProposalReview, CoachRefusal> {
        let fold = ProposalFold::of_record(roadmaps, tree, changes)?;
        let before = roadmaps.open(&tree.text(), Some(tree))?;
        let after = fold.after().open(&tree.text(), Some(tree))?;

        let present = |roadmap: &StandingRoadmap<'_>| -> Vec<StepId> {
            let steps = roadmap.roadmap().steps().iter().filter(|step| step.present());
            steps.map(|step| step.id().clone()).collect()
        };
        let kept = present(&before);
        let shown = present(&after);
        let done = shown.iter().filter(|step| ReviewRows::is_done(&after, step)).count();
        let known: BTreeSet<&StepId> = kept.iter().collect();
        let came = shown.iter().filter(|step| !known.contains(step));
        let steps = kept.iter().chain(came);

        let kinds = after.roadmap().kinds().iter().filter(|kind| kind.present());
        let kinds = kinds.filter_map(|kind| {
            let was = before.roadmap().kind(kind.id()).filter(|was| was.present());
            ReviewKind::new(kind, was)
        });
        Ok(ProposalReview {
            steps: steps.filter_map(|step| ReviewStep::new(step, &before, &after)).collect(),
            kinds: kinds.collect(),
            rows: ReviewRows::new(changes).folded(FoldedPair::new(&before, &after)),
            done,
            total: shown.len(),
        })
    }

    pub fn steps(&self) -> &[ReviewStep] {
        &self.steps
    }

    pub fn kinds(&self) -> &[ReviewKind] {
        &self.kinds
    }

    pub fn rows(&self) -> &[ReviewRow] {
        &self.rows
    }

    pub fn done(&self) -> usize {
        self.done
    }

    pub fn total(&self) -> usize {
        self.total
    }
}
