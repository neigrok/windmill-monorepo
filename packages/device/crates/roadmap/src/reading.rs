use std::collections::{BTreeMap, BTreeSet};
use std::slice;
use std::sync::Arc;

use product_roadmap::account::Account;
use product_roadmap::ids::{AccountId, StepId, TreeId};
use product_roadmap::reads::neighbourhood::{Neighbourhood, Reach, Records, Wave};
use product_roadmap::records::{Life, Mark, Pointer, Step, Tree};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::time::EpochMillis;
use sync_core::id::RecordId;
use sync_replica::model::references::RecordName;
use sync_replica::model::replica_meta::Binding;
use sync_replica::queries::arguments::{ScopeNames, ScopePart, ScopeType};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::device_rows::{DeviceRowsPart, DeviceRowsQuery};
use sync_replica::queries::records::RecordsQuery;
use sync_replica::queries::spent::SpentQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::named_records::NamedRecords;
use sync_replica::views::view::{View, ViewKind};
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::drawn::{DrawnRecord, Receipt, RoadmapScope};
use crate::errors::{ReadingError, Unreadable};
use crate::held::{Arrival, HeldRecords, RoadmapDates};
use crate::held_step::HeldStep;
use crate::landing::LandingNote;
use crate::list::RoadmapList;
use crate::open::Asked;

// The person's own list of roadmaps, as the store holds it now.
pub struct ReadList;

impl ReadingFunction for ReadList {
    type Answer = Result<RoadmapList, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let list = RoadmapReading::new(store).and_then(|mut reading| reading.list());
        ReadingError::answered(list)
    }
}

// One roadmap, with every roadmap its steps open and every one it stands under.
pub struct ReadRoadmap {
    tree: TreeId,
}

impl ReadRoadmap {
    pub fn new(tree: TreeId) -> ReadRoadmap {
        ReadRoadmap { tree }
    }
}

impl ReadingFunction for ReadRoadmap {
    type Answer = Result<Asked, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let account = RoadmapReading::new(store).and_then(|mut reading| reading.around(self.tree));
        ReadingError::answered(account.map(|account| Asked::new(account, self.tree)))
    }
}

// Roadmap's questions of the store in one turn. A phone nobody signed in to holds nothing a server received, so nothing is asked of that.
pub struct RoadmapReading<'s, 'l, 't> {
    store: &'s mut LentStore<'l, 't>,
    is_signed_in: bool,
}

impl<'s, 'l, 't> RoadmapReading<'s, 'l, 't> {
    pub fn new(
        store: &'s mut LentStore<'l, 't>,
    ) -> Result<RoadmapReading<'s, 'l, 't>, ReadingError> {
        let binding = store.read(&BindingQuery)?;
        let is_signed_in =
            binding.is_some_and(|binding| binding != Binding::new(binding.handle().clone(), None));

        Ok(RoadmapReading {
            store,
            is_signed_in,
        })
    }

    pub fn list(&mut self) -> Result<RoadmapList, ReadingError> {
        let trees = self.trees(&Records::Every)?;

        let mut roadmaps = Vec::new();
        let mut own = BTreeMap::new();
        for tree in trees.iter().filter(|tree| tree.present()) {
            let (roadmap, dates) = self.roadmap(tree.id())?;
            roadmaps.extend(roadmap);
            own.insert(tree.id(), dates);
        }

        let account = Account::new(RoadmapReading::owner(), trees, roadmaps);
        let account = account.map_err(Unreadable::from)?;
        Ok(RoadmapList::new(&account, &own))
    }

    pub fn around(&mut self, tree: TreeId) -> Result<Account, ReadingError> {
        let mut around = Neighbourhood::new(RoadmapReading::owner(), tree, Reach::Tree);

        loop {
            around = match around.wave() {
                Wave::Records(asked) => {
                    let trees = self.trees(&asked)?;
                    around.with_records(&asked, trees)
                }
                Wave::Roadmaps(asked) => {
                    let mut roadmaps = Vec::new();
                    for &tree in &asked {
                        roadmaps.extend(self.roadmap(tree)?.0);
                    }
                    around.with_roadmaps(&asked, roadmaps)
                }
                // Only a reading of the roots that count a tree asks who opens it.
                Wave::OpenersOf(searched) => around.with_openers(&searched, Vec::new()),
                Wave::Done => return Ok(around.into_account().map_err(Unreadable::from)?),
            };
        }
    }

    // One step as an act finds it, which asks for nothing else of its roadmap.
    pub fn step(&mut self, tree: TreeId, step: &StepId) -> Result<HeldStep, ReadingError> {
        let asked = slice::from_ref(step);
        let drawn = self.named_steps(tree, asked)?.pop();
        let is_spent = drawn.is_none() && !self.spent(tree, asked)?.is_empty();
        let note = self.note(tree)?;

        Ok(HeldStep::new(tree, step.clone(), drawn, is_spent, note))
    }

    // Those of the steps named that the phone holds, deleted ones too.
    pub fn named_steps(
        &mut self,
        tree: TreeId,
        steps: &[StepId],
    ) -> Result<Vec<Step>, ReadingError> {
        let named = ScopePart::Named(RoadmapReading::step_names(tree, steps)?);
        let view = self.store.read(&ViewQuery::new(named, ViewKind::Drawn))?;

        let drawn = RoadmapReading::drawn(&view, None);
        let steps: Result<Vec<Step>, Unreadable> = drawn.iter().map(DrawnRecord::step).collect();
        Ok(steps?)
    }

    // Those of the steps named that somebody else deleted, of which the phone keeps only that they were.
    pub fn spent(
        &mut self,
        tree: TreeId,
        steps: &[StepId],
    ) -> Result<BTreeSet<StepId>, ReadingError> {
        let names = RoadmapReading::step_names(tree, steps)?;
        let spent = self.store.read(&SpentQuery::new(names))?;

        let is_spent = |step: &&StepId| {
            let id = DrawnRecord::step_id(step);
            spent.iter().any(|spent| *spent.id() == id)
        };
        Ok(steps.iter().filter(is_spent).cloned().collect())
    }

    // The steps of a roadmap and the links between them, without what its owner set over them.
    pub fn steps(&mut self, tree: TreeId) -> Result<Roadmap, ReadingError> {
        let steps = ScopePart::Whole(RoadmapScope::Tree(tree).reference()?);
        let (steps, received) = self.scope(steps)?;
        let held = HeldRecords {
            listed: None,
            steps: RoadmapReading::drawn(&steps, received.as_ref()),
            overlay: Vec::new(),
            arrival: Arrival::Whole,
        };

        Ok(held.roadmap(tree)?)
    }

    // What the person set over one step: its mark, and the roadmap it opens.
    pub fn overlay(
        &mut self,
        tree: TreeId,
        step: &StepId,
    ) -> Result<(Option<Mark>, Option<Pointer>), ReadingError> {
        let name = |type_name| RecordName::new(type_name, DrawnRecord::step_id(step));
        let mark = name(DrawnRecord::MARK);
        let pointer = name(DrawnRecord::POINTER);
        let names = BTreeSet::from([mark.clone(), pointer.clone()]);
        let names = ScopeNames::new(RoadmapScope::Overlay(tree).reference()?, names);
        let view = self.store.read(&ViewQuery::new(ScopePart::Named(names), ViewKind::Drawn))?;

        let mark = view.record(&mark).map(|record| DrawnRecord::new(&mark, record).mark());
        let pointer = view.record(&pointer).map(|held| DrawnRecord::new(&pointer, held).pointer());
        Ok((mark.transpose()?, pointer.transpose()?.flatten()))
    }

    pub fn note(&mut self, tree: TreeId) -> Result<LandingNote, ReadingError> {
        let key = DeviceRowsPart::Keys(BTreeSet::from([LandingNote::key(tree).into()]));
        let scope = RoadmapScope::Tree(tree).reference()?;
        let row = DeviceRowsQuery::new(self.store.registry(), &scope, key)?;

        let rows = self.store.read(&row)?;
        let note = rows.first().map(|row| LandingNote::new(row.value()));
        Ok(note.unwrap_or_default())
    }

    fn step_names(tree: TreeId, steps: &[StepId]) -> Result<ScopeNames, ReadingError> {
        let names = steps.iter();
        let names =
            names.map(|step| RecordName::new(DrawnRecord::STEP, DrawnRecord::step_id(step)));

        Ok(ScopeNames::new(
            RoadmapScope::Tree(tree).reference()?,
            names.collect(),
        ))
    }

    // The person whose phone this is. A roadmap here is asked nothing by its owner's name.
    fn owner() -> AccountId {
        AccountId::new("self")
    }

    fn trees(&mut self, asked: &Records) -> Result<Vec<Tree>, ReadingError> {
        let scope = RoadmapScope::Account.reference()?;
        let part = match asked {
            Records::Every => {
                let trees = ScopeType::new(self.store.registry(), scope, DrawnRecord::TREE)?;
                ScopePart::OneType(trees)
            }
            Records::Of(trees) => {
                let names = trees.iter().map(|&tree| RoadmapReading::tree_name(tree));
                ScopePart::Named(ScopeNames::new(scope, names.collect()))
            }
        };
        let view = self.store.read(&ViewQuery::new(part, ViewKind::Drawn))?;

        let trees = RoadmapReading::drawn(&view, None).iter().map(DrawnRecord::tree).collect();
        let trees: Result<Vec<Tree>, Unreadable> = trees;
        Ok(trees?)
    }

    // The roadmap with its dates, and without the roadmap while it is still on its way.
    fn roadmap(&mut self, tree: TreeId) -> Result<(Option<Roadmap>, RoadmapDates), ReadingError> {
        let own_name = ScopeNames::new(
            RoadmapScope::Account.reference()?,
            BTreeSet::from([RoadmapReading::tree_name(tree)]),
        );
        let (listed, listed_receipts) = self.scope(ScopePart::Named(own_name))?;
        let steps = ScopePart::Whole(RoadmapScope::Tree(tree).reference()?);
        let (steps, step_receipts) = self.scope(steps)?;
        let overlay = ScopePart::Whole(RoadmapScope::Overlay(tree).reference()?);
        let (overlay, overlay_receipts) = self.scope(overlay)?;

        let listed = RoadmapReading::drawn(&listed, listed_receipts.as_ref());
        let held = HeldRecords {
            listed: listed.first().copied(),
            steps: RoadmapReading::drawn(&steps, step_receipts.as_ref()),
            overlay: RoadmapReading::drawn(&overlay, overlay_receipts.as_ref()),
            arrival: self.arrival(tree)?,
        };

        let roadmap = if held.is_read() {
            Some(held.roadmap(tree)?)
        } else {
            None
        };
        Ok((roadmap, held.dates()))
    }

    // Signed in, a roadmap is whole once a pull says so, and nothing pulls yet.
    fn arrival(&mut self, tree: TreeId) -> Result<Arrival, ReadingError> {
        if !self.is_signed_in {
            return Ok(Arrival::Whole);
        }

        let note = DeviceRowsPart::Keys(BTreeSet::from([format!("made:{}", tree.text()).into()]));
        let scope = RoadmapScope::Tree(tree).reference()?;
        let notes = DeviceRowsQuery::new(self.store.registry(), &scope, note)?;
        match self.store.read(&notes)?.is_empty() {
            true => Ok(Arrival::Partial),
            false => Ok(Arrival::MadeHere),
        }
    }

    // A part of a scope as it is drawn, and beside it what the server received of each record, which no view keeps.
    fn scope(
        &mut self,
        part: ScopePart,
    ) -> Result<(Arc<View>, Option<NamedRecords>), ReadingError> {
        let scope = part.scope().clone();
        let view = match part {
            // The store keeps few of what it drew, and one record is read as fast anew.
            ScopePart::Named(_) => {
                Arc::new(self.store.read(&ViewQuery::new(part, ViewKind::Drawn))?)
            }
            ScopePart::Whole(_) | ScopePart::OneType(_) => self.store.drawn(part)?,
        };
        if !self.is_signed_in {
            return Ok((view, None));
        }

        let names = view.records().iter().map(|held| held.name().clone()).collect();
        let received = self.store.read(&RecordsQuery::new(ScopeNames::new(scope, names)))?;
        Ok((view, Some(received)))
    }

    fn drawn<'v>(view: &'v View, received: Option<&NamedRecords>) -> Vec<DrawnRecord<'v>> {
        let drawn = view.records().iter().filter_map(|held| {
            let name = held.name();
            let row = received.and_then(|received| received.row(name));
            let receipt = row.map(|row| {
                let first = EpochMillis::new(row.rc().get());
                Receipt::new(first, EpochMillis::new(row.ru().get()))
            });
            let is_queued = received.is_some_and(|received| received.is_pending(name));

            let drawn = DrawnRecord::new(name, held.record()?);
            Some(drawn.with_receipt(receipt).with_queued(is_queued))
        });
        drawn.collect()
    }

    fn tree_name(tree: TreeId) -> RecordName {
        RecordName::new(DrawnRecord::TREE, RecordId::named(&tree.text()))
    }
}
