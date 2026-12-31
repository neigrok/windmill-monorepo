use std::collections::{BTreeMap, BTreeSet};
use std::slice;
use std::sync::Arc;

use device_kit::acts::Held;
use device_kit::refusals::Refusals;
use device_kit::syncing::awaits::Awaits;
use product_roadmap::PRODUCT;
use product_roadmap::account::{Account, OpeningKind};
use product_roadmap::folders::{Folder, Folders};
use product_roadmap::ids::{AccountId, KindId, StepId, TreeId};
use product_roadmap::reads::neighbourhood::{Neighbourhood, Reach, Records, Wave};
use product_roadmap::records::{EdgeKey, Life, Mark, Meta, Pointer, Step, Tree};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::rules::roadmap_death::RoadmapDeath;
use product_roadmap::time::EpochMillis;
use sync_core::id::RecordId;
use sync_core::order_key::OrderKey;
use sync_replica::model::device_row::DeviceRow;
use sync_replica::model::references::RecordName;
use sync_replica::model::replica_meta::Binding;
use sync_replica::queries::arguments::{ScopeNames, ScopePart, ScopeType};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::device_rows::{DeviceRowsPart, DeviceRowsQuery};
use sync_replica::queries::last_place::LastPlaceQuery;
use sync_replica::queries::received::ReceivedQuery;
use sync_replica::queries::spent::SpentQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::received_records::ReceivedRecords;
use sync_replica::views::view::{View, ViewKind};
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::drawn::{DrawnRecord, Receipt, RoadmapScope};
use crate::errors::{ReadingError, Unreadable};
use crate::held::{Arrival, HeldRecords, Outstanding, RoadmapDates};
use crate::held_kind::HeldKind;
use crate::held_step::HeldStep;
use crate::landed::Landed;
use crate::landing::{LandingNote, LandingOrder};
use crate::list::RoadmapList;
use crate::losses::{Openers, OwnedRoadmap, RoadmapLosses, StepLosses};
use crate::made_note::MadeNote;
use crate::open::{Asked, Beside, OpenRoadmap};
use crate::openable::OpenableRoadmaps;
use crate::owners_progress::OwnersProgress;
use crate::roadmap_names::RoadmapNames;
use crate::set_aside::changes::SetAside;
use crate::set_aside::known_names::KnownNames;
use crate::set_aside::lost_drafts::LostDraft;
use crate::step::draft::StepDrafts;
use crate::step::workspace::Workspaces;

// The person's own list of roadmaps as the store holds it now, and what no roadmap holds.
pub struct ReadRoadmaps {
    list: RoadmapList,
    names: KnownNames,
    refusals: Refusals,
    lost: Vec<LostDraft>,
}

impl ReadRoadmaps {
    pub fn names(&self) -> &KnownNames {
        &self.names
    }

    // The list with what was set aside, named by all that the phone remembers.
    pub fn into_list(self, names: &KnownNames) -> RoadmapList {
        self.list.with_set_aside(SetAside::new(&self.refusals, &self.lost, names))
    }
}

#[derive(Clone)]
pub struct ReadList {
    awaits: Awaits,
}

impl ReadList {
    pub fn new(awaits: Awaits) -> ReadList {
        ReadList { awaits }
    }
}

impl ReadingFunction for ReadList {
    type Answer = Result<Held<ReadRoadmaps>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let list = RoadmapReading::new(store).and_then(|mut reading| {
            let (account, own) = reading.whole()?;
            let outstanding = reading.outstanding(self.awaits)?;
            let list = RoadmapList::new(&account, &own).with_awaits(outstanding.unlisted());

            let read = ReadRoadmaps {
                list,
                names: KnownNames::new(reading.binding.clone(), &account),
                refusals: Refusals::read(reading.store, PRODUCT)?,
                lost: reading.lost_drafts(&account, &own)?,
            };
            Ok(Held::new(reading.binding, read))
        });
        ReadingError::answered(list)
    }
}

// What the delete of some roadmaps would take from others. Every roadmap is read only where one goes.
#[derive(Clone)]
pub struct ReadRoadmapLosses {
    trees: Vec<TreeId>,
}

impl ReadRoadmapLosses {
    pub fn new(trees: Vec<TreeId>) -> ReadRoadmapLosses {
        ReadRoadmapLosses { trees }
    }
}

impl ReadingFunction for ReadRoadmapLosses {
    type Answer = Result<RoadmapLosses, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        if self.trees.is_empty() {
            return Ok(Ok(RoadmapLosses::nothing()));
        }

        let losses = RoadmapReading::new(store).and_then(|mut reading| {
            let (account, own) = reading.whole()?;
            let openers = Openers::new(&account, &own, &self.trees);

            let loses_words = reading.loses_words(&account, &self.trees)?;
            Ok(RoadmapLosses::new(openers, loses_words))
        });
        ReadingError::answered(losses)
    }
}

// What goes with the steps of a roadmap that are to be deleted. Every roadmap is read only where one goes with them.
#[derive(Clone)]
pub struct ReadStepLosses {
    tree: TreeId,
    steps: Vec<StepId>,
}

impl ReadStepLosses {
    pub fn new(tree: TreeId, steps: Vec<StepId>) -> ReadStepLosses {
        ReadStepLosses { tree, steps }
    }
}

impl ReadingFunction for ReadStepLosses {
    type Answer = Result<StepLosses, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let losses = RoadmapReading::new(store).and_then(|mut reading| {
            let account = reading.around(self.tree, &BTreeSet::new())?;
            let beside = reading.workspaces(self.tree)?.beside(&self.steps);
            let drafts = reading.drafts(self.tree)?;
            let loses_words = self.steps.iter().any(|step| drafts.draft(step).is_some());
            let losses = StepLosses::new(&account, self.tree, &self.steps, beside)
                .with_loses_words(loses_words);
            if losses.owned().is_empty() {
                return Ok(losses);
            }

            let (account, own) = reading.whole()?;
            let ending: Vec<TreeId> = losses.owned().iter().map(OwnedRoadmap::tree).collect();
            let loses_words = loses_words || reading.loses_words(&account, &ending)?;
            Ok(losses
                .with_openers(Openers::new(&account, &own, &ending))
                .with_loses_words(loses_words))
        });
        ReadingError::answered(losses)
    }
}

// The roadmaps that a step of one may open, which every roadmap of the person's is read for.
#[derive(Clone)]
pub struct ReadOpenable {
    tree: TreeId,
}

impl ReadOpenable {
    pub fn new(tree: TreeId) -> ReadOpenable {
        ReadOpenable { tree }
    }
}

impl ReadingFunction for ReadOpenable {
    type Answer = Result<OpenableRoadmaps, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let openable = RoadmapReading::new(store).and_then(|mut reading| {
            let (account, own) = reading.whole()?;
            Ok(OpenableRoadmaps::new(&account, &own, self.tree))
        });
        ReadingError::answered(openable)
    }
}

// A roadmap that somebody else shows, once all of it came since the phone follows it, with what its owner did there where that was heard. It is in no list of the person's.
#[derive(Clone)]
pub struct ReadShared {
    tree: TreeId,
    progress: Option<Arc<OwnersProgress>>,
    awaits: Awaits,
}

impl ReadShared {
    pub fn new(tree: TreeId, progress: Option<Arc<OwnersProgress>>, awaits: Awaits) -> ReadShared {
        ReadShared {
            tree,
            progress,
            awaits,
        }
    }
}

impl ReadingFunction for ReadShared {
    type Answer = Result<Asked, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let asked = RoadmapReading::new(store).and_then(|mut reading| {
            let pulled = reading.store.pulled(&RoadmapScope::Tree(self.tree).reference()?)?;
            if !pulled.is_first_complete() {
                return Ok(Asked::OnItsWay(self.awaits));
            }

            let roadmap = reading.steps(self.tree)?;
            let open = OpenRoadmap::for_readers(roadmap, self.progress.as_deref());
            Ok(match open.map_err(Unreadable::from)? {
                Some(open) => Asked::Open(Box::new(Held::new(reading.binding, open))),
                None => Asked::Missing,
            })
        });
        ReadingError::answered(asked)
    }
}

// The phone's note of a roadmap that an act has not finished writing: its row as it stands, and whose it is where it can be read.
pub struct UnfinishedNote {
    row: DeviceRow,
    tree: Result<TreeId, Unreadable>,
}

impl UnfinishedNote {
    // None of a roadmap that is written.
    pub fn new(row: DeviceRow) -> Option<UnfinishedNote> {
        let tree = match MadeNote::from_row(row.row_key(), row.value()) {
            Ok(note) if note.is_finished() => return None,
            Ok(note) => Ok(note.tree()),
            Err(unreadable) => Err(unreadable),
        };

        Some(UnfinishedNote { row, tree })
    }

    pub fn row(&self) -> &DeviceRow {
        &self.row
    }

    pub fn tree(&self) -> Result<TreeId, Unreadable> {
        self.tree
    }
}

// What the phone's own notes leave to be done: the roadmaps to finish, and those that are gone and noted still.
pub struct Unfinished {
    notes: Vec<UnfinishedNote>,
    gone: Vec<TreeId>,
}

impl Unfinished {
    pub fn new(notes: Vec<UnfinishedNote>, gone: Vec<TreeId>) -> Unfinished {
        Unfinished { notes, gone }
    }

    pub fn notes(&self) -> &[UnfinishedNote] {
        &self.notes
    }

    pub fn gone(&self) -> &[TreeId] {
        &self.gone
    }
}

// The same, and whose store it is.
#[derive(Clone)]
pub struct ReadUnfinished;

impl ReadingFunction for ReadUnfinished {
    type Answer = Result<Held<Unfinished>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let unfinished = RoadmapReading::new(store).and_then(|mut reading| {
            let unfinished = Unfinished::new(reading.unfinished()?, reading.gone()?);
            Ok(Held::new(reading.binding, unfinished))
        });
        ReadingError::answered(unfinished)
    }
}

// One roadmap, with every roadmap its steps open and every one it stands under.
#[derive(Clone)]
pub struct ReadRoadmap {
    tree: TreeId,
    opening: BTreeSet<TreeId>,
    awaits: Awaits,
}

impl ReadRoadmap {
    pub fn new(tree: TreeId, awaits: Awaits) -> ReadRoadmap {
        ReadRoadmap {
            tree,
            opening: BTreeSet::new(),
            awaits,
        }
    }

    // One that a step is about to open is read with them.
    pub fn with_opening(self, opening: Option<TreeId>) -> ReadRoadmap {
        ReadRoadmap {
            opening: opening.into_iter().collect(),
            ..self
        }
    }
}

impl ReadingFunction for ReadRoadmap {
    type Answer = Result<Asked, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let asked = RoadmapReading::new(store).and_then(|mut reading| {
            let account = reading.around(self.tree, &self.opening)?;
            let names = reading.names(&account, self.tree, &self.opening)?;
            let beside = Beside {
                workspaces: reading.workspaces(self.tree)?,
                drafts: reading.drafts(self.tree)?,
                landed: reading.landed(&account, self.tree)?,
            };
            let outstanding = reading.outstanding(self.awaits)?;

            Ok(Asked::new(
                reading.binding,
                account,
                names,
                self.tree,
                beside,
                outstanding,
            ))
        });
        ReadingError::answered(asked)
    }
}

// Whether what a roadmap draws is kept for the next question. The store keeps the views of two roadmaps: the open one and the one behind it. Whatever is read beside them is read anew, and leaves them there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drawing {
    Kept,
    Once,
}

// Roadmap's questions of the store in one turn. A phone nobody signed in to holds nothing a server received, so nothing is asked of that.
pub struct RoadmapReading<'s, 'l, 't> {
    store: &'s mut LentStore<'l, 't>,
    binding: Option<Binding>,
    is_signed_in: bool,
}

impl<'s, 'l, 't> RoadmapReading<'s, 'l, 't> {
    pub fn new(
        store: &'s mut LentStore<'l, 't>,
    ) -> Result<RoadmapReading<'s, 'l, 't>, ReadingError> {
        let binding = store.read(&BindingQuery)?;
        let is_signed_in = binding.as_ref().is_some_and(|binding| binding.account().is_some());

        Ok(RoadmapReading {
            store,
            binding,
            is_signed_in,
        })
    }

    pub fn binding(&self) -> Option<&Binding> {
        self.binding.as_ref()
    }

    pub fn is_signed_in(&self) -> bool {
        self.is_signed_in
    }

    pub fn store(&mut self) -> &mut LentStore<'l, 't> {
        self.store
    }

    // Every roadmap of the person's own, with the dates of each.
    pub fn whole(&mut self) -> Result<(Account, BTreeMap<TreeId, RoadmapDates>), ReadingError> {
        let trees = self.trees(&Records::Every)?;

        let mut roadmaps = Vec::new();
        let mut own = BTreeMap::new();
        for tree in trees.iter().filter(|tree| tree.present()) {
            let (roadmap, dates) = self.roadmap(tree.id(), Drawing::Once)?;
            roadmaps.extend(roadmap);
            own.insert(tree.id(), dates);
        }

        let account = Account::new(RoadmapReading::owner(), trees, roadmaps);
        let account = account.map_err(Unreadable::from)?.with_folders(self.folders()?);
        Ok((account, own))
    }

    // A roadmap, all it opens in turn and all that stands above, and the same of those it is about to open.
    pub fn around(
        &mut self,
        tree: TreeId,
        opening: &BTreeSet<TreeId>,
    ) -> Result<Account, ReadingError> {
        let around = Neighbourhood::new(RoadmapReading::owner(), tree, Reach::Tree);
        let mut around = around.with_opening(opening);

        loop {
            around = match around.wave() {
                Wave::Records(asked) => {
                    let trees = self.trees(&asked)?;
                    around.with_records(&asked, trees)
                }
                Wave::Roadmaps(asked) => {
                    let mut roadmaps = Vec::new();
                    for &near in &asked {
                        let drawing = if near == tree {
                            Drawing::Kept
                        } else {
                            Drawing::Once
                        };
                        roadmaps.extend(self.roadmap(near, drawing)?.0);
                    }
                    around.with_roadmaps(&asked, roadmaps)
                }
                // Only a reading of the roots that count a tree asks who opens it.
                Wave::OpenersOf(searched) => around.with_openers(&searched, Vec::new()),
                Wave::Done => {
                    let account = around.into_account().map_err(Unreadable::from)?;
                    return Ok(account.with_folders(self.folders()?));
                }
            };
        }
    }

    // The titles that several roadmaps go by, which nothing but the name of a subtree that a step elsewhere opens asks for. Of each roadmap only what names it is read.
    pub fn names(
        &mut self,
        account: &Account,
        tree: TreeId,
        opening: &BTreeSet<TreeId>,
    ) -> Result<RoadmapNames, ReadingError> {
        let is_subtree =
            |tree: TreeId| account.tree(tree).is_some_and(|tree| tree.parent().is_some());
        let opens_subtree =
            account.openings(tree).into_iter().any(|opening| match opening.kind() {
                OpeningKind::Pointer => is_subtree(opening.tree()),
                OpeningKind::Subtree => false,
            });
        if !opens_subtree && !opening.iter().any(|&tree| is_subtree(tree)) {
            return Ok(RoadmapNames::default());
        }

        let trees = self.every_tree()?;
        let mut owners: BTreeMap<TreeId, Vec<StepId>> = BTreeMap::new();
        for parent in trees.iter().filter_map(Tree::parent) {
            owners.entry(parent.tree()).or_default().push(parent.step().clone());
        }
        let mut roadmaps = Vec::new();
        for tree in trees.iter().filter(|tree| tree.present()).map(Tree::id) {
            let meta = self.meta(tree)?;
            let steps = match owners.get(&tree) {
                Some(owners) => self.named_steps(tree, owners)?,
                None => Vec::new(),
            };
            let named = Roadmap::new(tree, meta, steps, vec![], vec![], vec![], vec![]);
            roadmaps.push(named.map_err(Unreadable::from)?);
        }

        let named = Account::new(RoadmapReading::owner(), trees, roadmaps);
        Ok(RoadmapNames::new(&named.map_err(Unreadable::from)?))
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

    // A roadmap of these steps and kinds alone, for a caller that asks what they are called.
    pub fn named_in(
        &mut self,
        tree: TreeId,
        steps: &[StepId],
        kinds: &[KindId],
    ) -> Result<Roadmap, ReadingError> {
        let steps = self.named_steps(tree, steps)?;
        let mut named = Vec::new();
        for kind in kinds {
            named.extend(self.kind(tree, kind)?.drawn().cloned());
        }

        let roadmap = Roadmap::new(tree, None, steps, vec![], named, vec![], vec![]);
        Ok(roadmap.map_err(Unreadable::from)?)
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

    // One kind as an act finds it.
    pub fn kind(&mut self, tree: TreeId, kind: &KindId) -> Result<HeldKind, ReadingError> {
        let name = RecordName::new(DrawnRecord::KIND, RecordId::named(kind.as_str()));
        let scope = RoadmapScope::Tree(tree).reference()?;
        let named = |scope| ScopeNames::new(scope, BTreeSet::from([name.clone()]));

        let drawn = ScopePart::Named(named(scope.clone()));
        let view = self.store.read(&ViewQuery::new(drawn, ViewKind::Drawn))?;
        let drawn = view.record(&name).map(|record| DrawnRecord::new(&name, record).kind());
        let drawn = drawn.transpose()?;

        let names = named(scope);
        let is_spent = drawn.is_none() && !self.store.read(&SpentQuery::new(names))?.is_empty();
        Ok(HeldKind::new(kind.clone(), drawn, is_spent))
    }

    // The steps of a roadmap and the links between them, without what its owner set over them.
    pub fn steps(&mut self, tree: TreeId) -> Result<Roadmap, ReadingError> {
        let steps = ScopePart::Whole(RoadmapScope::Tree(tree).reference()?);
        let (steps, received) = self.scope(steps, Drawing::Kept)?;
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

    // What the person keeps beside the steps of a roadmap: their notes, their subtasks and their own links.
    pub fn workspaces(&mut self, tree: TreeId) -> Result<Workspaces, ReadingError> {
        let overlay = ScopePart::Whole(RoadmapScope::Overlay(tree).reference()?);

        let view = self.store.drawn(overlay)?;

        Ok(Workspaces::new(&RoadmapReading::drawn(&view, None))?)
    }

    // The place of the last subtask of a roadmap, whose subtasks all stand in one list.
    pub fn last_subtask(&mut self, tree: TreeId) -> Result<Option<OrderKey>, ReadingError> {
        let scope = RoadmapScope::Overlay(tree).reference()?;
        let subtasks = ScopeType::new(self.store.registry(), scope, DrawnRecord::SUBTASK)?;
        let last = self.store.read(&LastPlaceQuery::new(subtasks, "ord")?)?;

        Ok(last.map(|last| last.key().clone()))
    }

    pub fn drafts(&mut self, tree: TreeId) -> Result<StepDrafts, ReadingError> {
        let key = StepDrafts::key(tree).into();
        let rows = self.rows(DeviceRowsPart::Keys(BTreeSet::from([key])))?;

        let drafts = rows.first().map(|row| StepDrafts::new(row.value()));
        Ok(drafts.unwrap_or_default())
    }

    // What was typed on the pages of steps that are gone.
    fn lost_drafts(
        &mut self,
        account: &Account,
        own: &BTreeMap<TreeId, RoadmapDates>,
    ) -> Result<Vec<LostDraft>, ReadingError> {
        let rows = self.rows(DeviceRowsPart::Kind(StepDrafts::KIND.into()))?;
        if rows.is_empty() || !self.is_whole(RoadmapScope::Account)? {
            return Ok(Vec::new());
        }

        let unsaved = rows.iter().filter_map(|row| {
            let tree = StepDrafts::tree(row.row_key())?;
            Some((tree, StepDrafts::new(row.value())))
        });
        let unsaved: Vec<(TreeId, StepDrafts)> = unsaved.collect();
        let listed = own.keys().copied().collect();
        Ok(LostDraft::all(account, &listed, &unsaved))
    }

    // Whether words nobody saved go with these roadmaps and those under them.
    pub fn loses_words(
        &mut self,
        account: &Account,
        ending: &[TreeId],
    ) -> Result<bool, ReadingError> {
        let death = RoadmapDeath::new(account.branches(), account.roadmaps());
        for tree in death.ended(ending) {
            if !self.drafts(tree)?.is_empty() {
                return Ok(true);
            }
        }

        Ok(false)
    }

    pub fn every_tree(&mut self) -> Result<Vec<Tree>, ReadingError> {
        self.trees(&Records::Every)
    }

    // A roadmap's own line on the person's list, a deleted one's too.
    pub fn listed(&mut self, tree: TreeId) -> Result<Option<Tree>, ReadingError> {
        Ok(self.trees(&Records::Of(BTreeSet::from([tree])))?.pop())
    }

    // Whether its person has deleted the step on this phone, or its roadmap. What a server says is deleted has no record here any more.
    pub fn has_deleted(&mut self, tree: TreeId, step: &StepId) -> Result<bool, ReadingError> {
        let step = RecordName::new(DrawnRecord::STEP, DrawnRecord::step_id(step));
        if self.is_deleted_here(RoadmapScope::Tree(tree), step)? {
            return Ok(true);
        }

        self.is_deleted_here(RoadmapScope::Account, RoadmapReading::tree_name(tree))
    }

    fn is_deleted_here(
        &mut self,
        scope: RoadmapScope,
        name: RecordName,
    ) -> Result<bool, ReadingError> {
        let named = ScopeNames::new(scope.reference()?, BTreeSet::from([name.clone()]));
        let view = self.store.read(&ViewQuery::new(ScopePart::Named(named), ViewKind::Drawn))?;

        Ok(view.record(&name).is_some_and(|record| !record.is_alive()))
    }

    pub fn meta(&mut self, tree: TreeId) -> Result<Option<Meta>, ReadingError> {
        let name = RecordName::new(DrawnRecord::META, RecordId::named(DrawnRecord::META));
        let scope = RoadmapScope::Tree(tree).reference()?;
        let named = ScopePart::Named(ScopeNames::new(scope, BTreeSet::from([name.clone()])));
        let view = self.store.read(&ViewQuery::new(named, ViewKind::Drawn))?;

        let meta = view.record(&name).map(|record| DrawnRecord::new(&name, record).meta());
        Ok(meta.transpose()?)
    }

    pub fn note(&mut self, tree: TreeId) -> Result<LandingNote, ReadingError> {
        let rows = self.rows(DeviceRowsPart::Keys(BTreeSet::from([LandingNote::key(
            tree,
        )
        .into()])))?;

        let note = rows.first().map(|row| LandingNote::new(row.value()));
        Ok(note.unwrap_or_default())
    }

    // What this phone made of a roadmap and that met what another device did, of which its person has yet to hear.
    pub fn landed(&mut self, account: &Account, tree: TreeId) -> Result<Vec<Landed>, ReadingError> {
        let Some(roadmap) = account.roadmap(tree) else {
            return Ok(Vec::new());
        };
        let note = self.note(tree)?;
        let crossing = note.crossing(roadmap);
        if crossing.is_empty() && note.revived().is_empty() {
            return Ok(Vec::new());
        }

        let order = self.landing_order(tree, &[], &crossing)?;
        let met = order.map(|order| order.met(crossing)).unwrap_or_default();
        Ok(Landed::all(&note, roadmap, &met))
    }

    // What the server took of these steps and links. None before all of a roadmap has come: nothing of it is known to have landed until then.
    pub fn landing_order(
        &mut self,
        tree: TreeId,
        steps: &[StepId],
        links: &[EdgeKey],
    ) -> Result<Option<LandingOrder>, ReadingError> {
        let scope = RoadmapScope::Tree(tree);
        if !self.is_signed_in || !self.is_whole(scope)? {
            return Ok(None);
        }

        let step_name = |step| RecordName::new(DrawnRecord::STEP, DrawnRecord::step_id(step));
        let mut names: BTreeMap<EdgeKey, RecordName> = BTreeMap::new();
        for link in links {
            let name = RecordName::new(DrawnRecord::EDGE, DrawnRecord::edge_id(link)?);
            names.insert(link.clone(), name);
        }
        let asked = steps.iter().map(step_name).chain(names.values().cloned()).collect();
        let asked = ScopePart::Named(ScopeNames::new(scope.reference()?, asked));
        let received = self.store.read(&ReceivedQuery::new(asked))?;

        let waiting_steps = steps.iter().filter(|step| received.is_pending(&step_name(step)));
        let waiting_links = names.iter().filter(|(_, name)| received.is_pending(name));
        let linked = names.iter().filter_map(|(link, name)| {
            let row = received.row(name)?;
            Some((link.clone(), row.seq().get()))
        });

        let linked_from: Vec<StepId> = names.keys().map(|link| link.from().clone()).collect();
        let spent = self.store.read(&SpentQuery::new(RoadmapReading::step_names(
            tree,
            &linked_from,
        )?))?;
        let deleted = linked_from.into_iter().filter_map(|step| {
            let id = DrawnRecord::step_id(&step);
            let spent = spent.iter().find(|spent| *spent.id() == id)?;
            Some((step, spent.seq()?))
        });
        Ok(Some(LandingOrder::new(
            waiting_steps.cloned().collect(),
            waiting_links.map(|(link, _)| link.clone()).collect(),
            linked.collect(),
            deleted.collect(),
        )))
    }

    pub fn made_note(&mut self, tree: TreeId) -> Result<MadeNote, ReadingError> {
        let rows = self.rows(DeviceRowsPart::Keys(BTreeSet::from([
            MadeNote::key(tree).into()
        ])))?;

        match rows.first() {
            Some(row) => Ok(MadeNote::from_row(row.row_key(), row.value())?),
            None => Ok(MadeNote::new(tree)),
        }
    }

    pub fn unfinished(&mut self) -> Result<Vec<UnfinishedNote>, ReadingError> {
        let rows = self.rows(DeviceRowsPart::Kind(MadeNote::KIND.into()))?;

        Ok(rows.into_iter().filter_map(UnfinishedNote::new).collect())
    }

    // The roadmaps that are no longer on the person's list, once all of it has come, whose steps this phone still notes.
    fn gone(&mut self) -> Result<Vec<TreeId>, ReadingError> {
        let landing = self.rows(DeviceRowsPart::Kind(LandingNote::KIND.into()))?;
        let landing = landing.iter().filter_map(|row| LandingNote::noted_tree(row.row_key()));
        let noted: BTreeSet<TreeId> = landing.collect();
        if noted.is_empty() || !self.is_whole(RoadmapScope::Account)? {
            return Ok(Vec::new());
        }

        let listed = self.trees(&Records::Of(noted.clone()))?;
        let listed = listed.iter().filter(|tree| tree.present()).map(Tree::id).collect();
        Ok(noted.difference(&listed).copied().collect())
    }

    // Those of the phone's own rows named that there are.
    pub fn held_rows(
        &mut self,
        keys: BTreeSet<Box<str>>,
    ) -> Result<BTreeSet<Box<str>>, ReadingError> {
        let rows = self.rows(DeviceRowsPart::Keys(keys))?;

        Ok(rows.iter().map(|row| row.row_key().into()).collect())
    }

    pub fn rows(&mut self, part: DeviceRowsPart) -> Result<Vec<DeviceRow>, ReadingError> {
        let scope = RoadmapScope::Account.reference()?;
        let rows = DeviceRowsQuery::new(self.store.registry(), &scope, part)?;

        Ok(self.store.read(&rows)?)
    }

    pub fn step_names(tree: TreeId, steps: &[StepId]) -> Result<ScopeNames, ReadingError> {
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

    // Every folder of the person's, deleted ones too, since a roadmap may still name one. No more than two hundred stand.
    pub fn folders(&mut self) -> Result<Folders, ReadingError> {
        let scope = RoadmapScope::Account.reference()?;
        let folders = ScopeType::new(self.store.registry(), scope, DrawnRecord::FOLDER)?;
        let folders = ViewQuery::new(ScopePart::OneType(folders), ViewKind::Drawn);
        let view = self.store.read(&folders)?;

        let folders = RoadmapReading::drawn(&view, None);
        let folders = folders.iter().map(DrawnRecord::folder);
        let folders = folders.collect::<Result<Vec<Folder>, Unreadable>>()?;
        Ok(Folders::new(folders).map_err(Unreadable::from)?)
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
    fn roadmap(
        &mut self,
        tree: TreeId,
        drawing: Drawing,
    ) -> Result<(Option<Roadmap>, RoadmapDates), ReadingError> {
        let own_name = ScopeNames::new(
            RoadmapScope::Account.reference()?,
            BTreeSet::from([RoadmapReading::tree_name(tree)]),
        );
        let (listed, listed_receipts) = self.scope(ScopePart::Named(own_name), Drawing::Once)?;
        let steps = ScopePart::Whole(RoadmapScope::Tree(tree).reference()?);
        let (steps, step_receipts) = self.scope(steps, drawing)?;
        let overlay = ScopePart::Whole(RoadmapScope::Overlay(tree).reference()?);
        let (overlay, overlay_receipts) = self.scope(overlay, drawing)?;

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

    pub fn is_whole(&mut self, scope: RoadmapScope) -> Result<bool, ReadingError> {
        Ok(self.store.is_whole(&scope.reference()?)?)
    }

    fn outstanding(&mut self, awaits: Awaits) -> Result<Outstanding, ReadingError> {
        Ok(Outstanding::new(
            self.is_whole(RoadmapScope::Account)?,
            awaits,
        ))
    }

    fn arrival(&mut self, tree: TreeId) -> Result<Arrival, ReadingError> {
        if self.is_whole(RoadmapScope::Tree(tree))? && self.is_whole(RoadmapScope::Overlay(tree))? {
            return Ok(Arrival::Whole);
        }

        match self.made_note(tree)?.is_made_here() {
            true => Ok(Arrival::MadeHere),
            false => Ok(Arrival::Partial),
        }
    }

    // A part of a scope as it is drawn, and beside it what the server received of each record, which no view keeps.
    fn scope(
        &mut self,
        part: ScopePart,
        drawing: Drawing,
    ) -> Result<(Arc<View>, Option<ReceivedRecords>), ReadingError> {
        let drawn = part.clone();
        let view = match drawing {
            Drawing::Kept => self.store.drawn(drawn)?,
            Drawing::Once => Arc::new(self.store.read(&ViewQuery::new(drawn, ViewKind::Drawn))?),
        };
        if !self.is_signed_in {
            return Ok((view, None));
        }

        // By their names, hundreds of records take several times as long as their whole scope.
        let received = self.store.read(&ReceivedQuery::new(part))?;
        Ok((view, Some(received)))
    }

    pub fn drawn<'v>(view: &'v View, received: Option<&ReceivedRecords>) -> Vec<DrawnRecord<'v>> {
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
