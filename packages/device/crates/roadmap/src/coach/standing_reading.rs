use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::account::Account;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Life, Step};
use product_roadmap::roadmap::Roadmap;
use sync_replica::queries::arguments::{ScopePart, ScopeType};
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::coach::stamps::RecordStamps;
use crate::coach::standing::{RoadmapCopy, StandingRoadmaps};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ReadingError, Unreadable};
use crate::held::RoadmapDates;
use crate::reading::RoadmapReading;

// How much of the store one call of Coach's is answered from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Extent {
    // Every roadmap of the person's own, as their list needs.
    Whole,
    // One roadmap, all that it opens and all that stands above it.
    Around(TreeId),
}

// The steps a write may name.
#[derive(Clone, Debug)]
enum Written {
    Named(Vec<StepId>),
    Every,
}

// What a call reads of the store before it is answered.
#[derive(Clone, Debug)]
pub struct StandingReading {
    extent: Extent,
    // The steps a write names, which may be under a delete that can still be undone.
    written: Written,
    has_stamps: bool,
}

impl StandingReading {
    pub fn new(extent: Extent) -> StandingReading {
        StandingReading {
            extent,
            written: Written::Named(Vec::new()),
            has_stamps: false,
        }
    }

    pub fn with_written(self, written: Vec<StepId>) -> StandingReading {
        StandingReading {
            written: Written::Named(written),
            ..self
        }
    }

    // For a set of changes, which may name any step and counts them all.
    pub fn with_every_step(self) -> StandingReading {
        StandingReading {
            written: Written::Every,
            ..self
        }
    }

    // With when each part of the roadmap was written, which a turn notes of what it has read.
    pub fn with_stamps(self) -> StandingReading {
        StandingReading {
            has_stamps: true,
            ..self
        }
    }

    pub fn standing(
        &self,
        reading: &mut RoadmapReading<'_, '_, '_>,
    ) -> Result<StandingRoadmaps, ReadingError> {
        let (account, dates) = match self.extent {
            Extent::Whole => reading.whole()?,
            Extent::Around(tree) => (reading.around(tree, &BTreeSet::new())?, BTreeMap::new()),
        };

        let present: Vec<TreeId> =
            account.trees().iter().filter(|tree| tree.present()).map(|tree| tree.id()).collect();
        let mut copies = BTreeMap::new();
        for tree in present {
            let title = match account.title(tree) {
                Some(title) => Some(title.to_owned()),
                None => reading.meta(tree)?.map(|meta| meta.title().to_owned()),
            };
            let dates = dates.get(&tree).copied().unwrap_or(RoadmapDates::default());
            let copy = RoadmapCopy::new(title, dates);
            let copy = match self.extent == Extent::Around(tree) {
                true => self.named(reading, &account, tree, copy)?,
                false => copy,
            };
            copies.insert(tree, copy);
        }

        // A phone nobody signed in to holds the person's whole list, and nothing pulls one yet.
        let is_whole = !reading.is_signed_in();
        Ok(StandingRoadmaps::new(account, copies, is_whole))
    }

    // What is read of the one roadmap a call names, beside its steps.
    fn named(
        &self,
        reading: &mut RoadmapReading<'_, '_, '_>,
        account: &Account,
        tree: TreeId,
        copy: RoadmapCopy,
    ) -> Result<RoadmapCopy, ReadingError> {
        let copy = copy.with_workspaces(reading.workspaces(tree)?);
        let copy = copy.with_leaving(self.leaving(reading, account.roadmap(tree), tree)?);
        if !self.has_stamps {
            return Ok(copy);
        }

        let mut stamps = Vec::new();
        for scope in [RoadmapScope::Tree(tree), RoadmapScope::Overlay(tree)] {
            let view = reading.store().drawn(ScopePart::Whole(scope.reference()?))?;
            let drawn = RoadmapReading::drawn(&view, None);
            stamps.extend(drawn.iter().map(|drawn| RecordStamps::from_drawn(scope, drawn)));
        }
        Ok(copy.with_stamps(stamps))
    }

    // Those of the steps written that stand in the store and are drawn no more.
    fn leaving(
        &self,
        reading: &mut RoadmapReading<'_, '_, '_>,
        drawn: Option<&Roadmap>,
        tree: TreeId,
    ) -> Result<BTreeSet<StepId>, ReadingError> {
        let part = match &self.written {
            Written::Named(steps) if steps.is_empty() => return Ok(BTreeSet::new()),
            Written::Named(steps) => ScopePart::Named(RoadmapReading::step_names(tree, steps)?),
            Written::Every => {
                let scope = RoadmapScope::Tree(tree).reference()?;
                let registry = reading.store().registry();
                ScopePart::OneType(ScopeType::new(registry, scope, DrawnRecord::STEP)?)
            }
        };

        let view = reading.store().read(&ViewQuery::new(part, ViewKind::Stored))?;
        let steps = RoadmapReading::drawn(&view, None);
        let steps = steps.iter().filter(|step| step.record().is_alive()).map(DrawnRecord::step);
        let steps = steps.collect::<Result<Vec<_>, Unreadable>>()?;
        let is_shown = |step: &Step| drawn.is_some_and(|drawn| drawn.has_step(step.id()));
        Ok(steps.iter().filter(|step| !is_shown(step)).map(|step| step.id().clone()).collect())
    }
}

impl ReadingFunction for StandingReading {
    type Answer = Result<StandingRoadmaps, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let standing =
            RoadmapReading::new(store).and_then(|mut reading| self.standing(&mut reading));

        ReadingError::answered(standing)
    }
}
