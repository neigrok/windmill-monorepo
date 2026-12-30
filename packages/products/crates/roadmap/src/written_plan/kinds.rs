use std::collections::BTreeSet;

use crate::ids::{KindId, StepId};
use crate::plans::planned::BornLegend;
use crate::records::Hue;
use crate::values::{KindDescription, KindLabel};
use crate::written_plan::text::PlanText;

// Where a kind of a plan comes from: the legend it was read over, that legend under a heading's name, or a heading alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindSource {
    Existing,
    Relabeled,
    Added,
}

impl KindSource {
    pub fn name(self) -> &'static str {
        match self {
            KindSource::Existing => "existing",
            KindSource::Relabeled => "relabeled",
            KindSource::Added => "added",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanKind {
    id: KindId,
    hue: Hue,
    label: String,
    description: String,
    source: KindSource,
}

impl PlanKind {
    pub fn new(id: KindId, hue: Hue, label: &str, description: &str) -> PlanKind {
        PlanKind {
            id,
            hue,
            label: label.to_owned(),
            description: description.to_owned(),
            source: KindSource::Existing,
        }
    }

    // Those that every roadmap is born with.
    pub fn genesis() -> Vec<PlanKind> {
        let genesis = BornLegend::genesis();
        let born = genesis.kinds().iter().map(|born| {
            let label = born.label().map_or("", KindLabel::as_str);
            let description = born.description().map_or("", KindDescription::as_str);
            PlanKind::new(born.kind().clone(), born.hue(), label, description)
        });

        born.collect()
    }

    // The kind as a heading names it, which says nothing of what it is for.
    pub fn renamed(self, heading: &str, source: KindSource) -> PlanKind {
        PlanKind {
            label: PlanText::new(heading).clipped(KindLabel::MAX_CHARS),
            description: String::new(),
            source,
            ..self
        }
    }

    pub fn id(&self) -> &KindId {
        &self.id
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn source(&self) -> KindSource {
        self.source
    }
}

// What a plan is read for: a roadmap of its own, whose kinds its headings may rename, or one that stands and keeps its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanUse {
    Planted,
    Pasted,
}

// The kinds of a plan as its headings claim them.
pub(crate) struct ClaimedKinds {
    kinds: Vec<PlanKind>,
    claimed: BTreeSet<KindId>,
    // How many headings found every hue worn, and so went round the kinds.
    turned_away: usize,
    plan_use: PlanUse,
}

impl ClaimedKinds {
    const NAMELESS: &'static str = "kind";

    pub(crate) fn new(kinds: Vec<PlanKind>, plan_use: PlanUse) -> ClaimedKinds {
        ClaimedKinds {
            kinds,
            claimed: BTreeSet::new(),
            turned_away: 0,
            plan_use,
        }
    }

    pub(crate) fn into_kinds(self) -> Vec<PlanKind> {
        self.kinds
    }

    pub(crate) fn first_hue(&self) -> Hue {
        self.kinds.first().map_or(Hue::UNNAMED, PlanKind::hue)
    }

    // The hue a heading's steps wear: that of the kind it names, or of one it takes over or adds, or else the next in turn.
    pub(crate) fn claim(&mut self, heading: &str) -> Hue {
        if let Some(bound) = self.bound(heading, None) {
            return self.take(bound);
        }

        let unclaimed = self.kinds.iter().position(|kind| {
            kind.source == KindSource::Existing && !self.claimed.contains(&kind.id)
        });
        if let Some(place) = unclaimed.filter(|_| self.plan_use == PlanUse::Planted) {
            return self.rename(place, heading);
        }

        let free = Hue::palette().into_iter().find(|&hue| !self.wears(hue));
        if let Some(hue) = free {
            return self.add(heading, hue);
        }

        let reused = self.kinds[self.turned_away % self.kinds.len()].hue;
        self.turned_away += 1;
        reused
    }

    // The same of a kind that a file wrote with its hue, which binds none of another hue.
    pub(crate) fn claim_written(&mut self, label: &str, hue: Hue) -> Hue {
        if let Some(bound) = self.bound(label, Some(hue)) {
            return self.take(bound);
        }

        let Some(wearing) = self.kinds.iter().position(|kind| kind.hue == hue) else {
            return self.add(label, hue);
        };
        match self.plan_use {
            PlanUse::Planted => self.rename(wearing, label),
            PlanUse::Pasted => self.claim(label),
        }
    }

    fn bound(&self, label: &str, hue: Option<Hue>) -> Option<usize> {
        let wanted = PlanText::new(label).folded();

        self.kinds.iter().position(|kind| {
            !kind.label.is_empty()
                && hue.is_none_or(|hue| kind.hue == hue)
                && PlanText::new(&kind.label).folded() == wanted
        })
    }

    fn wears(&self, hue: Hue) -> bool {
        self.kinds.iter().any(|kind| kind.hue == hue)
    }

    fn take(&mut self, place: usize) -> Hue {
        let kind = &self.kinds[place];

        self.claimed.insert(kind.id.clone());
        kind.hue
    }

    fn rename(&mut self, place: usize, label: &str) -> Hue {
        self.kinds[place] = self.kinds[place].clone().renamed(label, KindSource::Relabeled);

        self.take(place)
    }

    fn add(&mut self, label: &str, hue: Hue) -> Hue {
        let base = StepId::slug(&label.to_lowercase());
        let base = base.as_deref().unwrap_or(ClaimedKinds::NAMELESS);
        let mut id = base.to_owned();
        let mut count = 2;
        while self.kinds.iter().any(|kind| kind.id.as_str() == id) {
            id = format!("{base}-{count}");
            count += 1;
        }

        let Ok(id) = KindId::new(&id) else {
            unreachable!("a slug and its count hold the kind id caps");
        };
        self.kinds.push(PlanKind::new(id, hue, "", "").renamed(label, KindSource::Added));
        self.take(self.kinds.len() - 1)
    }
}
