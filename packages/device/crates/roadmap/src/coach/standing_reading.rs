use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::account::Account;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::Life;
use product_roadmap::roadmap::Roadmap;
use sync_replica::queries::arguments::ScopePart;
use sync_replica::queries::undo_offers::UndoOffersQuery;
use sync_replica::views::undo_offers::UndoOffer;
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

// What a call reads of the store before it is answered.
#[derive(Clone, Debug)]
pub struct StandingReading {
    extent: Extent,
    has_stamps: bool,
}

impl StandingReading {
    pub fn new(extent: Extent) -> StandingReading {
        StandingReading {
            extent,
            has_stamps: false,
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

        let is_whole = reading.is_whole(RoadmapScope::Account)?;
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
        let copy = copy.with_leaving(StandingReading::leaving(
            reading,
            account.roadmap(tree),
            tree,
        )?);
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

    // The steps of a delete that can still be undone, which are few, whatever the roadmap holds.
    fn leaving(
        reading: &mut RoadmapReading<'_, '_, '_>,
        drawn: Option<&Roadmap>,
        tree: TreeId,
    ) -> Result<BTreeSet<StepId>, ReadingError> {
        let scope = RoadmapScope::Tree(tree).reference()?;
        let undoable = reading.store().read(&UndoOffersQuery::new(scope))?;

        let records = undoable.offers().iter().flat_map(UndoOffer::records);
        let steps = records.filter(|record| record.type_name() == DrawnRecord::STEP);
        let steps = steps.map(|step| step.id().text().and_then(|id| StepId::new(&id).ok()));
        let steps = steps.collect::<Option<Vec<StepId>>>();
        let steps = steps.ok_or(Unreadable::Id {
            type_name: DrawnRecord::STEP,
        })?;

        let is_shown = |step: &StepId| drawn.is_some_and(|drawn| drawn.has_step(step));
        Ok(steps.into_iter().filter(|step| !is_shown(step)).collect())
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
