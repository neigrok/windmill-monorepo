use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use device_kit::acts::{Acted, Held, Outcome, Unwritten};
use device_kit::errors::StoreError;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::watch::Observed;
use product_roadmap::PRODUCT;
use product_roadmap::ids::{StepId, TreeId};
use sync_core::id;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::instance::open::OpenScope;
use sync_replica::instance::presence::Presence;
use sync_replica::outcome::LocalRefusal;
use sync_replica_sqlite::function::WritePlan;

use crate::acts::act::{Acting, RoadmapAct};
use crate::acts::drop_notes::DropNotes;
use crate::acts::write_left::WriteLeft;
use crate::coach::proposals::readings::ReadApplying;
use crate::coach::proposals::settle_applying::SettleApplying;
use crate::errors::{Refusal, Unreadable};
use crate::list::RoadmapList;
use crate::losses::{RoadmapLosses, StepLosses};
use crate::open::Asked;
use crate::openable::OpenableRoadmaps;
use crate::own_rows::RoadmapRows;
use crate::owners_progress::OwnersProgress;
use crate::reading::{
    ReadList, ReadOpenable, ReadRoadmap, ReadRoadmapLosses, ReadShared, ReadStepLosses,
    ReadUnfinished,
};
use crate::set_aside::known_names::KnownNames;

// The roadmaps of a phone, over a store of their own.
pub struct Roadmaps {
    store: ProductStore,
    // The notes whose next part was not taken since the app started, each by its key and as it stood. One is tried again when it says something else, or at the next start.
    stuck: Mutex<BTreeMap<Box<str>, Json>>,
    // What the roadmaps read since the app started were called, one that is gone by now among them.
    names: Mutex<KnownNames>,
    // The refusals no person brings about that were told already.
    told: Mutex<BTreeSet<String>>,
}

impl Roadmaps {
    const REGISTRY: &'static str =
        include_str!("../../../../api-contract/roadmap/sync/roadmap.registry.json");

    pub fn new(place: &DataPlace, presence: Presence) -> Result<Roadmaps, StoreError> {
        let store = ProductStore::new(
            place,
            PRODUCT,
            Roadmaps::REGISTRY,
            presence,
            Arc::new(RoadmapRows),
        )?;

        Ok(Roadmaps {
            store,
            stuck: Mutex::new(BTreeMap::new()),
            names: Mutex::new(KnownNames::default()),
            told: Mutex::new(BTreeSet::new()),
        })
    }

    pub fn store(&self) -> &ProductStore {
        &self.store
    }

    // What is not here yet is told with what it waits for, by the version of the app that asks for it.
    pub fn list(
        &self,
        app_version: &str,
    ) -> Result<Observed<Result<Held<RoadmapList>, Unreadable>>, StoreError> {
        let awaits = self.store.awaits(app_version)?;
        let read = self.store.read(ReadList::new(awaits))?;

        Ok(read.map(|read| {
            let read = read?;
            let binding = read.binding().cloned();
            let read = read.into_shown();

            self.remember(read.names().clone());
            Ok(Held::new(binding, read.into_list(&self.names())))
        }))
    }

    // Whether a list holds a refusal that no person brings about and that was not told since the app started.
    pub fn first_met_unexpected(&self, list: &RoadmapList) -> bool {
        let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        let met = list.set_aside().unexpected().iter();

        met.filter(|refusal| told.insert((*refusal).clone())).count() > 0
    }

    pub fn open(
        &self,
        tree: TreeId,
        app_version: &str,
    ) -> Result<Observed<Result<Asked, Unreadable>>, StoreError> {
        let awaits = self.store.awaits(app_version)?;
        let asked = self.store.read(ReadRoadmap::new(tree, awaits))?;

        // The list is read far less often, and what was made since is named by this.
        if let Ok(Asked::Open(open)) = asked.answer() {
            self.remember(open.shown().known_names(open.binding().cloned()));
        }
        Ok(asked)
    }

    // The same with the roadmap that a step still to be made is to open, which no step of it opens yet.
    pub fn open_with(
        &self,
        tree: TreeId,
        opening: Option<TreeId>,
        app_version: &str,
    ) -> Result<Observed<Result<Asked, Unreadable>>, StoreError> {
        let awaits = self.store.awaits(app_version)?;

        self.store.read(ReadRoadmap::new(tree, awaits).with_opening(opening))
    }

    pub fn step_losses(
        &self,
        tree: TreeId,
        steps: Vec<StepId>,
    ) -> Result<Observed<Result<StepLosses, Unreadable>>, StoreError> {
        self.store.read(ReadStepLosses::new(tree, steps))
    }

    pub fn roadmap_losses(
        &self,
        trees: Vec<TreeId>,
    ) -> Result<Observed<Result<RoadmapLosses, Unreadable>>, StoreError> {
        self.store.read(ReadRoadmapLosses::new(trees))
    }

    pub fn openable(
        &self,
        tree: TreeId,
    ) -> Result<Observed<Result<OpenableRoadmaps, Unreadable>>, StoreError> {
        self.store.read(ReadOpenable::new(tree))
    }

    // A roadmap that somebody else shows is asked for from now on, for as long as something here has it open.
    pub fn follow(&self, tree: TreeId) -> Result<(), StoreError> {
        self.store.follow(&Roadmaps::steps_scope(tree))
    }

    pub fn let_go_of(&self, tree: TreeId) -> Result<(), StoreError> {
        self.store.let_go_of(&Roadmaps::steps_scope(tree))
    }

    pub fn shared(
        &self,
        tree: TreeId,
        progress: Option<Arc<OwnersProgress>>,
        app_version: &str,
    ) -> Result<Observed<Result<Asked, Unreadable>>, StoreError> {
        let awaits = self.store.awaits(app_version)?;

        self.store.read(ReadShared::new(tree, progress, awaits))
    }

    pub fn act<A: RoadmapAct>(
        &self,
        plan: WritePlan,
        act: A,
    ) -> Result<Acted<Refusal, Unreadable, A::Made>, StoreError>
    where
        A::Made: Clone,
    {
        let mut acting = Acting::new(act);
        let written = self.store.write_through(&plan, &mut acting)?;

        Ok(Acted::new(written.with_answer(acting.into_answer())))
    }

    // Writes what acts left to write, as each reading is to find all of it. Every roadmap has its turn, and one that stays unfinished is told of once.
    pub fn finish(&self, moment: &ClockReading) -> Result<Vec<Unwritten<Unreadable>>, StoreError> {
        let held = match self.store.read(ReadUnfinished)?.into_parts().0 {
            Ok(held) => held,
            Err(unreadable) => return Ok(vec![Unwritten::Unreadable(unreadable)]),
        };

        for &gone in held.shown().gone() {
            let plan = WritePlan::new(held.binding().cloned(), moment.clone());
            self.act(plan, DropNotes::new(gone))?;
        }

        let mut met = Vec::new();
        for note in held.shown().notes() {
            if self.stuck().get(note.row().row_key()) == Some(note.row().value()) {
                continue;
            }

            let plan = WritePlan::new(held.binding().cloned(), moment.clone());
            let unwritten = match note.tree() {
                Ok(tree) => self.finish_roadmap(tree, &plan)?,
                Err(unreadable) => Some(Unwritten::Unreadable(unreadable)),
            };
            met.extend(unwritten.map(|unwritten| (note.row(), unwritten)));
        }
        let plan = WritePlan::new(held.binding().cloned(), moment.clone());
        let unsettled = self.settle_applying(plan)?;

        let mut stuck = self.stuck();
        let new = met.into_iter().filter_map(|(row, unwritten)| {
            let known = stuck.insert(row.row_key().into(), row.value().clone());
            known.is_none().then_some(unwritten)
        });
        Ok(new.chain(unsettled).collect())
    }

    // Each proposal whose Apply stands whole says so from then on, on every device.
    fn settle_applying(
        &self,
        plan: WritePlan,
    ) -> Result<Option<Unwritten<Unreadable>>, StoreError> {
        match self.store.read(ReadApplying)?.into_parts().0 {
            Ok(true) => {}
            Ok(false) => return Ok(None),
            Err(unreadable) => return Ok(Some(Unwritten::Unreadable(unreadable))),
        }

        let acted = match self.act(plan, SettleApplying) {
            Ok(acted) => acted,
            Err(error) if error.is_of_the_write() => return Ok(Some(Unwritten::Failed(error))),
            Err(error) => return Err(error),
        };
        match acted.outcome() {
            Outcome::Done(_) => Ok(None),
            Outcome::NotTaken(refusal) => Ok(Some(Unwritten::NotTaken(refusal))),
            Outcome::Unreadable(unreadable) => Ok(Some(Unwritten::Unreadable(unreadable))),
            Outcome::Refused(_) => unreachable!("a proposal that is applied is refused nothing"),
        }
    }

    // Its parts in their order, up to the first that the store does not take: that one and those after it stay in the note. A roadmap that is gone has nothing to be finished.
    fn finish_roadmap(
        &self,
        tree: TreeId,
        plan: &WritePlan,
    ) -> Result<Option<Unwritten<Unreadable>>, StoreError> {
        loop {
            let acted = match self.act(plan.clone(), WriteLeft::new(tree)) {
                Ok(acted) => acted,
                Err(error) if error.is_of_the_write() => return Ok(Some(Unwritten::Failed(error))),
                Err(error) => return Err(error),
            };

            match acted.outcome() {
                Outcome::Done(true) => {}
                Outcome::Done(false) => return Ok(None),
                Outcome::NotTaken(LocalRefusal::ScopeDead) => {
                    self.act(plan.clone(), DropNotes::new(tree))?;
                    return Ok(None);
                }
                Outcome::NotTaken(refusal) => return Ok(Some(Unwritten::NotTaken(refusal))),
                Outcome::Unreadable(unreadable) => {
                    return Ok(Some(Unwritten::Unreadable(unreadable)));
                }
                Outcome::Refused(_) => unreachable!("the rules were asked before it was left"),
            }
        }
    }

    fn steps_scope(tree: TreeId) -> OpenScope {
        match id::TreeId::new(&tree.text()) {
            Ok(tree) => OpenScope::Tree(tree),
            Err(_) => unreachable!("the id of a roadmap names a scope"),
        }
    }

    fn remember(&self, later: KnownNames) {
        let mut names = self.names();

        *names = mem::take(&mut *names).followed_by(later);
    }

    fn names(&self) -> MutexGuard<'_, KnownNames> {
        self.names.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // A thread that panicked with the lock leaves a map that is whole.
    fn stuck(&self) -> MutexGuard<'_, BTreeMap<Box<str>, Json>> {
        self.stuck.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::time::Instant;
    use std::{env, fs, process};

    use device_kit::draft::Draft;
    use product_roadmap::account::{Account, Counts, OpeningStatus};
    use product_roadmap::errors::TextError;
    use product_roadmap::reads::graph::StepState;
    use product_roadmap::reads::leads_back::LeadsBack;
    use product_roadmap::records::Hue;
    use product_roadmap::values::{StepNoteText, SubtaskLabel, TreeTitle};
    use product_roadmap::written_plan::imported::{Graft, Planting};
    use product_roadmap::written_plan::kinds::{PlanKind, PlanUse};
    use product_roadmap::written_plan::plan::WrittenPlan;
    use product_vectors::roadmap::records::{Names, RoadmapRecord};
    use serde_json::{Value, json};
    use sync_core::id::ScopeRef;
    use sync_replica::gestures::gesture::Gesture;
    use sync_replica::model::replica_meta::Binding;
    use sync_replica::queries::binding::BindingQuery;
    use sync_replica::queries::device_rows::{DeviceRowsPart, DeviceRowsQuery};
    use sync_replica_sqlite::errors::TurnError;
    use sync_replica_sqlite::function::{
        Drafted, LentStore, ReadingFunction, WritingDesk, WritingFunction,
    };

    use super::*;
    use crate::acts::change_beside::{BesideChange, ChangeBeside};
    use crate::acts::change_kind::ChangeKind;
    use crate::acts::change_step::ChangeStep;
    use crate::acts::create_kind::CreateKind;
    use crate::acts::create_roadmap::CreateRoadmap;
    use crate::acts::create_step::CreateStep;
    use crate::acts::delete_kind::DeleteKind;
    use crate::acts::delete_roadmap::DeleteRoadmap;
    use crate::acts::delete_steps::DeleteSteps;
    use crate::acts::import_steps::ImportSteps;
    use crate::acts::keep_draft::KeepDraft;
    use crate::acts::mark_step::{MarkStep, StepMark};
    use crate::acts::move_step::MoveStep;
    use crate::acts::name_hue::NameHue;
    use crate::acts::point_step::PointStep;
    use crate::acts::recolor_kind::{RecolorKind, Wearers};
    use crate::acts::recolor_steps::RecolorSteps;
    use crate::acts::rename_roadmap::RenameRoadmap;
    use crate::acts::save_beside::SaveBeside;
    use crate::acts::save_step::SaveStep;
    use crate::acts::write_guide::WriteGuide;
    use crate::board::{Board, BoardQuery, BoardRow};
    use crate::errors::ReadingError;
    use crate::held_kind::KindWords;
    use crate::losses::Beside;
    use crate::made_note::MadeNote;
    use crate::open::OpenRoadmap;
    use crate::opened_roadmap::OpenedRoadmap;
    use crate::read_plan::ReadPlan;
    use crate::reading::RoadmapReading;
    use crate::step::draft::{DraftLine, LineTarget, Saving, StepDraft, StepDrafts, Typed};
    use crate::step::new_step::NewStep;
    use crate::step::page::StepPage;
    use crate::step::workspace::{OwnLink, Subtask, Workspace};
    use crate::words::StepWords;

    struct Phone {
        root: PathBuf,
        roadmaps: Roadmaps,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("roadmap_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();
            let roadmaps =
                Roadmaps::new(&DataPlace::new(&root, &root), Presence::new(true)).unwrap();

            Phone { root, roadmaps }
        }

        fn plan(&self, at: u64) -> WritePlan {
            let planned = self.roadmaps.store().read(AskBinding).unwrap().into_parts().0;
            WritePlan::new(planned, ClockReading::new(at, 1000, "first boot"))
        }

        fn act<A: RoadmapAct>(&self, at: u64, act: A) -> Acted<Refusal, Unreadable, A::Made>
        where
            A::Made: Clone,
        {
            self.roadmaps.act(self.plan(at), act).unwrap()
        }

        fn write(&self, at: u64, scope: &str, changes: Value) {
            let plan = self.plan(at);
            let write = WriteChanges {
                scope: parsed(&json!(scope)),
                changes: parsed(&changes),
            };

            let written = self.roadmaps.store().write(plan, write).unwrap();
            assert!(written.decided().is_some());
        }

        // As an app that died leaves the rest of an act.
        fn leave(&self, at: u64, tree: &str, left: Value) {
            let row = WriteRow {
                key: format!("{}:{tree}", MadeNote::KIND),
                row: parsed(&json!({ "made": true, "left": left })),
            };

            let written = self.roadmaps.store().write(self.plan(at), row).unwrap();
            assert!(written.decided().is_some());
        }

        // The note of a roadmap that is not finished, as it stands.
        fn left(&self, tree: &str) -> Option<Json> {
            let held = self.roadmaps.store().read(ReadUnfinished).unwrap().into_parts().0.unwrap();
            let key = format!("{}:{tree}", MadeNote::KIND);
            let note = held.shown().notes().iter().find(|note| note.row().row_key() == key);
            note.map(|note| note.row().value().clone())
        }

        fn finish(&self, at: u64) -> Vec<Unwritten<Unreadable>> {
            self.roadmaps.finish(&ClockReading::new(at, 1000, "first boot")).unwrap()
        }

        fn restart(&mut self) {
            let place = DataPlace::new(&self.root, &self.root);
            self.roadmaps = Roadmaps::new(&place, Presence::new(true)).unwrap();
        }

        fn make(&self, at: u64, tree: &str, title: &str, steps: Vec<Value>) {
            let listed = json!([{ "op": "create", "t": "tree", "id": tree }]);
            self.write(at, "self/roadmap", listed);

            let mut changes =
                vec![json!({ "op": "write", "t": "meta", "id": "meta", "f": { "title": title } })];
            changes.extend(steps);
            for chunk in changes.chunks(100) {
                self.write(at, &format!("tree/{tree}"), json!(chunk));
            }
        }

        // As another device that knew less leaves it, which no act of this phone would.
        fn point(&self, at: u64, tree: &str, step: &str, opens: &str) {
            let write = json!([{ "op": "put", "t": "pointer", "id": step, "present": true, "f": { "opens": opens } }]);
            self.write(at, &format!("self/overlay/{tree}"), write);
        }

        fn mark(&self, at: u64, tree: &str, step: &str) {
            let mark = json!({ "status": "complete", "outOfOrder": false });
            let write =
                json!([{ "op": "write", "t": "progress", "id": step, "f": { "mark": mark } }]);
            self.write(at, &format!("self/overlay/{tree}"), write);
        }

        fn open(&self, tree: &str) -> Box<Held<OpenRoadmap>> {
            let read = self.roadmaps.open(TreeId::new(tree).unwrap(), "1.0.0").unwrap();
            match read.into_parts().0.unwrap() {
                Asked::Open(open) => open,
                Asked::Missing | Asked::OnItsWay(_) => panic!("{tree} is not open"),
            }
        }

        fn page(&self, tree: &str, step: &str) -> StepPage {
            self.open(tree).shown().page(&StepId::new(step).unwrap()).unwrap()
        }

        fn held_drafts(&self, tree: TreeId) -> Option<Json> {
            self.roadmaps.store().read(AskDrafts(tree)).unwrap().into_parts().0
        }
    }

    #[derive(Clone)]
    struct AskDrafts(TreeId);

    impl ReadingFunction for AskDrafts {
        type Answer = Option<Json>;

        fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
            let scope = ScopeRef::new("self/roadmap").unwrap();
            let key = StepDrafts::key(self.0).into();
            let rows = DeviceRowsPart::Keys(BTreeSet::from([key]));
            let rows = DeviceRowsQuery::new(store.registry(), &scope, rows)?;
            Ok(store.read(&rows)?.first().map(|row| row.value().clone()))
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    // Whether words would go with a roadmap, and whether two go by the name that its steps open.
    #[derive(Clone)]
    struct AskBelow<'a> {
        account: &'a Account,
        tree: TreeId,
        opening: BTreeSet<TreeId>,
    }

    impl ReadingFunction for AskBelow<'_> {
        type Answer = (bool, bool);

        fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
            let asked = RoadmapReading::new(store).and_then(|mut reading| {
                let loses_words = reading.loses_words(self.account, &[self.tree])?;
                let names = reading.names(self.account, self.tree, &self.opening)?;
                Ok((loses_words, names.is_shared("Own")))
            });
            Ok(ReadingError::answered(asked)?.unwrap())
        }
    }

    #[derive(Clone)]
    struct AskBinding;

    impl ReadingFunction for AskBinding {
        type Answer = Option<Binding>;

        fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
            store.read(&BindingQuery)
        }
    }

    #[derive(Clone)]
    struct WriteChanges {
        scope: Json,
        changes: Json,
    }

    impl WritingFunction for WriteChanges {
        type Answer = ();

        fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
            let gesture = Gesture::decode(
                desk.store().registry(),
                Some(&self.scope),
                Some(&self.changes),
                None,
            )?;
            Ok(Drafted::new((), Some(gesture)))
        }
    }

    #[derive(Clone)]
    struct WriteRow {
        key: String,
        row: Json,
    }

    impl WritingFunction for WriteRow {
        type Answer = ();

        fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
            let draft = Draft::new().with_device_row(&self.key, Some(self.row));
            let scope = ScopeRef::new("self/roadmap").unwrap();
            let gesture = draft.gesture(desk.store().registry(), &scope)?;
            Ok(Drafted::new((), Some(gesture)))
        }
    }

    fn parsed(value: &Value) -> Json {
        Json::parse(value.to_string().as_bytes()).unwrap()
    }

    fn steps_left(changes: Vec<Value>) -> Value {
        json!({ "changes": changes, "retire": [], "scope": "steps" })
    }

    fn step(id: &str, label: &str, ord: &str) -> Value {
        json!({ "op": "create", "t": "node", "id": id, "f": { "label": label, "ord": ord } })
    }

    fn link(from: &str, to: &str) -> Value {
        json!({ "op": "put", "t": "edge", "id": [from, to], "present": true })
    }

    fn labels(board: &Board, state: StepState) -> Vec<String> {
        let column = board.column(state);
        let rows = column.window(0, column.count()).iter();
        rows.map(|row| row.label().to_owned()).collect()
    }

    #[test]
    fn a_phone_nobody_signed_in_to_lists_its_roadmaps_and_opens_one() {
        let phone = Phone::new("opens");
        let steps = vec![
            step("small", "Small task", "a0"),
            step("big", "Big task", "a1"),
            step("last", "Last task", "a2"),
            link("small", "big"),
            link("big", "last"),
        ];
        phone.make(5000, "t_000000000000000a", "Original roadmap", steps);
        phone.make(6000, "t_000000000000000b", "Second roadmap", vec![]);

        let board = phone.open("t_000000000000000a").shown().board(&BoardQuery::default());
        assert_eq!(labels(&board, StepState::Available), ["Small task"]);
        assert_eq!(labels(&board, StepState::Locked), ["Big task", "Last task"]);

        phone.mark(7000, "t_000000000000000a", "small");
        let board = phone.open("t_000000000000000a").shown().board(&BoardQuery::default());
        assert_eq!(labels(&board, StepState::Complete), ["Small task"]);
        assert_eq!(labels(&board, StepState::Available), ["Big task"]);

        let list = phone.roadmaps.list("1.0.0").unwrap().into_parts().0.unwrap();
        let listed: Vec<(Option<&str>, Option<Counts>)> = list
            .shown()
            .listings()
            .iter()
            .map(|listing| (listing.title(), listing.counts()))
            .collect();
        assert_eq!(
            listed,
            [
                (Some("Original roadmap"), Some(Counts::new(1, 3))),
                (Some("Second roadmap"), Some(Counts::new(0, 0))),
            ]
        );
    }

    #[test]
    fn a_pointer_that_was_cleared_opens_nothing() {
        let phone = Phone::new("cleared");
        let steps = vec![step("big", "Big task", "a0")];
        phone.make(5000, "t_000000000000000a", "Original roadmap", steps);
        phone.make(6000, "t_000000000000000b", "Second roadmap", vec![]);
        let opened = || -> Option<String> {
            let open = phone.open("t_000000000000000a");
            let row = open.shown().row(&StepId::new("big").unwrap()).unwrap();
            row.opens().map(|opens| opens.tree().text())
        };

        let opens = json!({ "opens": "t_000000000000000b" });
        let set =
            json!([{ "op": "put", "t": "pointer", "id": "big", "present": true, "f": opens }]);
        phone.write(7000, "self/overlay/t_000000000000000a", set);
        assert_eq!(opened().as_deref(), Some("t_000000000000000b"));

        let cleared = json!([{ "op": "put", "t": "pointer", "id": "big", "present": false }]);
        phone.write(8000, "self/overlay/t_000000000000000a", cleared);
        assert_eq!(opened(), None);
    }

    #[test]
    fn a_roadmaps_steps_are_made_marked_moved_changed_and_deleted() {
        let phone = Phone::new("acts");
        let id = |step: &str| StepId::new(step).unwrap();
        let tree = TreeId::new("t_000000000000000a").unwrap();
        phone.make(5000, "t_000000000000000a", "Original roadmap", vec![]);
        let words = |label: &str| StepWords::default().with_label(label).unwrap();
        let made = |at: u64, act: CreateStep| {
            let Outcome::Done(made) = phone.act(at, act).outcome() else {
                panic!("no step was made at {at}");
            };
            made
        };

        let big = made(6000, CreateStep::new(tree, words("Big task"), vec![]));
        let first = CreateStep::new(
            tree,
            words("First small task"),
            vec![big.clone(), big.clone()],
        );
        let first = made(7000, first);
        let second = CreateStep::new(tree, words("Second small task"), vec![big.clone()]);
        let second = made(8000, second.with_id(id("second")));
        assert_eq!(second, id("second"));

        let to_the_top = MoveStep::new(
            tree,
            second.clone(),
            None,
            vec![first.clone(), second.clone()],
        );
        assert_eq!(phone.act(9000, to_the_top).outcome(), Outcome::Done(()));
        let renamed = ChangeStep::new(tree, first.clone(), words("Renamed small task"));
        assert_eq!(phone.act(10_000, renamed).outcome(), Outcome::Done(()));
        let complete = StepMark::Complete {
            out_of_order: false,
        };
        let marked = phone.act(11_000, MarkStep::new(tree, big.clone(), complete));
        assert!(marked.has_written());

        let board = phone.open("t_000000000000000a").shown().board(&BoardQuery::default());
        assert_eq!(labels(&board, StepState::Complete), ["Big task"]);
        assert_eq!(
            labels(&board, StepState::Available),
            ["Second small task", "Renamed small task"]
        );

        let marked_again = phone.act(12_000, MarkStep::new(tree, big, complete));
        assert_eq!(marked_again.outcome(), Outcome::Done(()));
        assert!(!marked_again.has_written());
        let missing = phone.act(12_000, MarkStep::new(tree, id("missing"), complete));
        assert_eq!(
            missing.outcome(),
            Outcome::Refused(Refusal::Gone(id("missing")))
        );

        assert!(phone.act(13_000, DeleteSteps::new(tree, vec![first.clone()])).has_written());
        assert!(!phone.act(14_000, DeleteSteps::new(tree, vec![first.clone()])).has_written());
        let board = phone.open("t_000000000000000a").shown().board(&BoardQuery::default());
        assert_eq!(labels(&board, StepState::Available), ["Second small task"]);

        let revived = ChangeStep::new(tree, first, words("Revived small task"));
        assert_eq!(phone.act(15_000, revived).outcome(), Outcome::Done(()));
        let board = phone.open("t_000000000000000a").shown().board(&BoardQuery::default());
        assert_eq!(
            labels(&board, StepState::Available),
            ["Second small task", "Revived small task"]
        );
    }

    #[test]
    fn a_step_is_made_in_all_its_places_though_the_app_died_as_it_was_made() {
        let mut phone = Phone::new("places");
        let id = |step: &str| StepId::new(step).unwrap();
        let tree = TreeId::new("t_000000000000000a").unwrap();
        let other = TreeId::new("t_000000000000000b").unwrap();
        let steps = vec![
            step("small", "Small task", "a0"),
            step("big", "Big task", "a1"),
            step("last", "Last task", "a2"),
            link("small", "big"),
            link("big", "last"),
        ];
        phone.make(5000, "t_000000000000000a", "Original roadmap", steps);
        let upper = vec![step("upper", "Upper task", "a0")];
        phone.make(6000, "t_000000000000000b", "Other roadmap", upper);

        let words = || StepWords::default().with_label("New task").unwrap();
        let act = |follows: &str| CreateStep::new(tree, words(), vec![id(follows)]);

        for follower in ["small", "big"] {
            let looping = act("big").with_followers(vec![id(follower)]);
            let refused = Outcome::Refused(Refusal::ClosesLoop(id(follower)));
            assert_eq!(phone.act(7000, looping).outcome(), refused);
        }
        let missing = act("big").with_followers(vec![id("missing")]);
        let refused = Outcome::Refused(Refusal::Gone(id("missing")));
        assert_eq!(phone.act(7000, missing).outcome(), refused);
        let itself = Refusal::LeadsBack {
            tree,
            reason: LeadsBack::This,
        };
        let refused = phone.act(7000, act("big").opening(Some(tree))).outcome();
        assert_eq!(refused, Outcome::Refused(itself));
        assert_eq!(phone.open("t_000000000000000a").shown().rows().len(), 3);

        let typed = NewStep::new(id("new")).with_roadmap(Some(other));
        let read = phone.roadmaps.open_with(tree, typed.roadmap(), "1.0.0").unwrap();
        let Asked::Open(read) = read.into_parts().0.unwrap() else {
            panic!("the roadmap is not open");
        };
        let page = read.shown().new_page(&typed);
        assert_eq!(
            page.row().opens().and_then(OpenedRoadmap::title),
            Some("Other roadmap")
        );

        let new = act("small").with_followers(vec![id("last"), id("last")]);
        let new = new.opening(Some(other)).with_id(id("new"));
        assert_eq!(phone.act(8000, new).outcome(), Outcome::Done(id("new")));
        phone.restart();
        assert_eq!(phone.finish(9000), []);

        let page = phone.page("t_000000000000000a", "new");
        let names = |rows: &[Arc<BoardRow>]| -> Vec<String> {
            rows.iter().map(|row| row.label().to_owned()).collect()
        };
        assert_eq!(names(page.requires()), ["Small task"]);
        assert_eq!(names(page.opens()), ["Last task"]);
        let opened = page.row().opens().map(|opened| opened.tree());
        assert_eq!(opened, Some(other));
        assert_eq!(phone.left("t_000000000000000a"), None);
    }

    #[test]
    fn a_mark_keeps_the_persons_newest_word_until_its_roadmap_is_deleted() {
        let phone = Phone::new("word");
        let steps = vec![step("big", "Big task", "a0")];
        phone.make(5000, "t_000000000000000a", "Original roadmap", steps);
        let mark = |at: u64, mark: StepMark| {
            let tree = TreeId::new("t_000000000000000a").unwrap();
            phone.act(at, MarkStep::new(tree, StepId::new("big").unwrap(), mark))
        };

        let by_word = StepMark::Complete { out_of_order: true };
        let in_order = StepMark::Complete {
            out_of_order: false,
        };
        assert!(mark(6000, by_word).has_written());
        assert!(mark(7000, in_order).has_written());
        assert!(!mark(8000, in_order).has_written());

        let deleted = json!([{ "op": "delete", "t": "tree", "id": "t_000000000000000a" }]);
        phone.write(9000, "self/roadmap", deleted);
        let refused = mark(10_000, StepMark::Reset).outcome();
        assert_eq!(refused, Outcome::NotTaken(LocalRefusal::ScopeDead));
    }

    #[test]
    fn a_roadmap_is_whole_though_the_app_died_as_it_was_made() {
        let phone = Phone::new("unfinished");
        let steps: String = (0..1200).map(|step| format!("- [x] Task {step}\n")).collect();
        let text = format!("Original roadmap\n{steps}");
        let planting = Planting::planned(
            &WrittenPlan::new(&text, PlanKind::genesis(), PlanUse::Planted),
            "",
        )
        .unwrap();

        let made = phone.act(5000, CreateRoadmap::new(planting));
        let Outcome::Done(tree) = made.outcome() else {
            panic!("no roadmap was made");
        };
        let unfinished = phone.roadmaps.open(tree, "1.0.0").unwrap().into_parts().0.unwrap();
        assert!(matches!(unfinished, Asked::Missing));

        // The next start writes one part, and dies again.
        assert_eq!(
            phone.act(6000, WriteLeft::new(tree)).outcome(),
            Outcome::Done(true)
        );
        let begun = phone.open(&tree.text());
        assert_eq!(begun.shown().title(), "Original roadmap");
        assert!((1..1201).contains(&begun.shown().rows().len()));

        assert_eq!(phone.finish(7000), []);
        let whole = phone.open(&tree.text());
        assert_eq!(whole.shown().counts(), Counts::new(1200, 1201));

        let nothing_left = phone.act(8000, WriteLeft::new(tree));
        assert_eq!(nothing_left.outcome(), Outcome::Done(false));
        assert!(!nothing_left.has_written());
    }

    #[test]
    fn what_is_left_of_a_roadmap_that_is_gone_is_dropped_and_the_next_one_is_finished() {
        let phone = Phone::new("gone");
        let [gone, other] = ["t_000000000000000a", "t_000000000000000b"];
        phone.make(5000, gone, "Original roadmap", vec![]);
        phone.make(5000, other, "Second roadmap", vec![]);
        phone.leave(
            6000,
            gone,
            json!([steps_left(vec![step("big", "Big task", "a0")])]),
        );
        let left = [
            steps_left(vec![step("small", "Small task", "a0")]),
            steps_left(vec![step("last", "Last task", "a1")]),
        ];
        phone.leave(6000, other, json!(left));

        let deleted = json!([{ "op": "delete", "t": "tree", "id": gone }]);
        phone.write(7000, "self/roadmap", deleted);

        assert_eq!(phone.finish(8000), []);
        assert_eq!(phone.left(gone), None);
        assert_eq!(phone.left(other), None);
        let board = phone.open(other).shown().board(&BoardQuery::default());
        assert_eq!(
            labels(&board, StepState::Available),
            ["Small task", "Last task"]
        );
    }

    #[test]
    fn a_part_the_store_refuses_keeps_those_after_it_and_holds_up_no_other_roadmap() {
        let mut phone = Phone::new("refused");
        let [full, broken, malformed, other] = [
            "t_000000000000000a",
            "t_000000000000000b",
            "t_000000000000000c",
            "t_000000000000000d",
        ];
        let kind = |place: usize, hue: Hue| {
            json!({ "op": "create", "t": "kind", "id": format!("kind-{place}"), "f": {
                "hue": hue.name(), "label": "", "description": "", "ord": format!("a{place}"),
            } })
        };
        let kinds = Hue::palette().into_iter().enumerate().map(|(place, hue)| kind(place, hue));
        phone.make(5000, full, "Original roadmap", kinds.collect());
        phone.make(5000, malformed, "Third roadmap", vec![]);
        phone.make(5000, other, "Second roadmap", vec![]);

        let seventh = steps_left(vec![kind(7, Hue::Plum)]);
        let full_left = json!([seventh, steps_left(vec![step("big", "Big task", "a0")])]);
        let mut all_left = vec![steps_left(vec![step("first", "First task", "a0")])];
        all_left.extend(full_left.as_array().unwrap().clone());
        phone.leave(6000, full, json!(all_left));
        let broken_left = json!([{ "scope": "elsewhere" }]);
        phone.leave(6000, broken, broken_left.clone());
        let absent = json!({ "op": "update", "t": "node", "id": "absent", "f": { "label": "" } });
        let malformed_left = json!([steps_left(vec![absent])]);
        phone.leave(6000, malformed, malformed_left.clone());
        phone.leave(
            6000,
            other,
            json!([steps_left(vec![step("small", "Small task", "a0")])]),
        );

        let cap = Unwritten::NotTaken(LocalRefusal::Cap {
            type_name: "kind".into(),
            cap: 6,
        });
        let unreadable = Unwritten::Unreadable(Unreadable::Field {
            type_name: MadeNote::KIND,
            field: "left",
        });
        let met = phone.finish(7000);
        assert_eq!(met[..2], [cap, unreadable]);
        assert!(matches!(met[2..], [Unwritten::Failed(_)]));

        let is_kept = |phone: &Phone| {
            let left = [full, broken, malformed, other].map(|tree| phone.left(tree));
            let expected = [
                full_left.clone(),
                broken_left.clone(),
                malformed_left.clone(),
            ];
            let expected =
                expected.map(|left| Some(parsed(&json!({ "made": true, "left": left }))));
            left[..3] == expected && left[3].is_none()
        };
        assert!(is_kept(&phone));
        let rows = phone.open(full).shown().rows().to_vec();
        let written: Vec<&str> = rows.iter().map(|row| row.label()).collect();
        assert_eq!(written, ["First task"]);
        assert_eq!(phone.open(other).shown().rows()[0].label(), "Small task");

        // It is told of once, and again after the next start.
        assert_eq!(phone.finish(8000), []);
        phone.restart();
        assert_eq!(phone.finish(9000).len(), 3);
        assert!(is_kept(&phone));
    }

    #[test]
    fn what_is_pasted_goes_after_what_an_earlier_act_left() {
        let phone = Phone::new("behind");
        let tree = "t_000000000000000a";
        let kind = |id: &str, hue: Hue| {
            json!({ "op": "create", "t": "kind", "id": id, "f": {
                "hue": hue.name(), "label": "", "description": "", "ord": "a0",
            } })
        };
        let kinds = Hue::palette().into_iter().map(|hue| kind(hue.name(), hue));
        phone.make(5000, tree, "Original roadmap", kinds.collect());
        phone.leave(
            6000,
            tree,
            json!([steps_left(vec![kind("seventh", Hue::Plum)])]),
        );
        assert_eq!(phone.finish(7000).len(), 1);
        let left = phone.left(tree);

        let text = "- Big task\n- Small task\n";
        let pasted = WrittenPlan::new(text, vec![], PlanUse::Pasted);
        let graft = Graft::pasted(&pasted, None, &BTreeSet::new(), &[]).unwrap();
        let paste = || ImportSteps::new(TreeId::new(tree).unwrap(), graft.clone());
        let refused = phone.act(8000, paste());
        assert!(matches!(refused.outcome(), Outcome::NotTaken(_)));
        assert_eq!(phone.left(tree), left);
        assert!(phone.open(tree).shown().rows().is_empty());

        // Once there is room, the paste brings what was left with it.
        let room = json!([{ "op": "delete", "t": "kind", "id": Hue::Plum.name() }]);
        phone.write(9000, &format!("tree/{tree}"), room);
        assert!(phone.act(10_000, paste()).has_written());
        assert_eq!(phone.finish(11_000), []);
        assert_eq!(phone.left(tree), None);
        assert_eq!(phone.open(tree).shown().rows().len(), 2);
    }

    #[test]
    fn steps_are_pasted_under_the_first_one_with_their_marks_and_their_new_kinds() {
        let phone = Phone::new("pasted");
        let tree = TreeId::new("t_000000000000000a").unwrap();
        phone.make(
            5000,
            "t_000000000000000a",
            "Original roadmap",
            vec![step("big", "Big task", "a0")],
        );

        let text = "# Second roadmap\n\n## Small kind\n\n- [x] Small task\n- Last task\n";
        let pasted = WrittenPlan::new(text, vec![], PlanUse::Pasted);
        let under = StepId::new("big").unwrap();
        let graft = Graft::pasted(&pasted, Some(under.clone()), &BTreeSet::from([under]), &[]);
        let made = phone.act(6000, ImportSteps::new(tree, graft.clone().unwrap()));
        let Outcome::Done(ids) = made.outcome() else {
            panic!("nothing was pasted");
        };
        assert_eq!(phone.finish(7000), []);

        let open = phone.open("t_000000000000000a");
        let board = open.shown().board(&BoardQuery::default());
        assert_eq!(ids.len(), 4);
        assert_eq!(labels(&board, StepState::Available), ["Big task"]);
        assert_eq!(labels(&board, StepState::Complete), ["Small task"]);
        assert_eq!(
            labels(&board, StepState::Locked),
            ["Second roadmap", "Small kind", "Last task"]
        );

        // Its new kind has a hue that by now is the roadmap's own.
        let again = phone.act(8000, ImportSteps::new(tree, graft.unwrap()));
        let hue = Hue::palette()[0];
        assert_eq!(
            again.outcome(),
            Outcome::Refused(Refusal::HueWorn { place: 0, hue })
        );
    }

    #[test]
    fn several_steps_are_recoloured_and_deleted_at_once_and_a_start_is_kept() {
        let phone = Phone::new("several");
        let tree = TreeId::new("t_000000000000000a").unwrap();
        let ids = |steps: &[&str]| -> Vec<StepId> {
            steps.iter().map(|step| StepId::new(step).unwrap()).collect()
        };
        let steps = vec![
            step("big", "Big task", "a0"),
            step("small", "Small task", "a1"),
            step("last", "Last task", "a2"),
            link("big", "small"),
            link("big", "last"),
        ];
        phone.make(5000, "t_000000000000000a", "Original roadmap", steps);

        let chosen = ids(&["big", "small", "missing"]);
        let recolor = || RecolorSteps::new(tree, chosen.clone(), Hue::Plum);
        assert!(phone.act(6000, recolor()).has_written());
        assert!(!phone.act(7000, recolor()).has_written());
        let hues = || -> Vec<Hue> {
            let open = phone.open("t_000000000000000a");
            open.shown().rows().iter().map(|row| row.hue()).collect()
        };
        assert_eq!(hues(), [Hue::Plum, Hue::Plum, Hue::UNNAMED]);

        let every_start = phone.act(8000, DeleteSteps::new(tree, ids(&["big", "small"])));
        assert_eq!(every_start.outcome(), Outcome::Refused(Refusal::KeepsStart));
        let others = phone.act(9000, DeleteSteps::new(tree, ids(&["small", "last"])));
        assert_eq!(others.outcome(), Outcome::Done(()));
        assert_eq!(hues(), [Hue::Plum]);

        // A step deleted since it was chosen does not come back with its new hue.
        let gone = phone.act(10_000, RecolorSteps::new(tree, ids(&["small"]), Hue::Olive));
        assert!(!gone.has_written());
    }

    #[test]
    fn a_delete_tells_what_goes_with_it_before_it_is_asked() {
        let phone = Phone::new("losses");
        let [home, other] = ["t_000000000000000a", "t_000000000000000b"];
        let tree = |id: &str| TreeId::new(id).unwrap();
        let steps = vec![
            step("big", "Big task", "a0"),
            step("small", "Small task", "a1"),
        ];
        phone.make(5000, home, "Original roadmap", steps);
        phone.make(
            6000,
            other,
            "Second roadmap",
            vec![step("opener", "Opener", "a0")],
        );

        let opens = json!([{
            "op": "put", "t": "pointer", "id": "opener", "present": true, "f": { "opens": home },
        }]);
        phone.write(7000, &format!("self/overlay/{other}"), opens);
        let part = |id: &str, step: &str| {
            json!({ "op": "create", "t": "subtask", "id": id, "f": {
                "step": step, "label": "Small part", "ord": "a0",
            } })
        };
        let beside = json!([
                    { "op": "write", "t": "stepNote", "id": "big", "x": { "text": { "text": "Original words", "from": "" } } },
        { "op": "write", "t": "stepNote", "id": "small", "x": { "text": { "text": "Other words", "from": "" } } },
                    part("first-part", "big"),
                    part("second-part", "big"),
                    part("other-part", "small"),
                ]);
        phone.write(7000, &format!("self/overlay/{home}"), beside);
        let emptied = json!([{ "op": "write", "t": "stepNote", "id": "small", "x": {
            "text": { "text": "", "from": "Other words" },
        } }]);
        phone.write(7500, &format!("self/overlay/{home}"), emptied);

        let losses = |steps: &[&str]| {
            let steps = steps.iter().map(|step| StepId::new(step).unwrap()).collect();
            phone.roadmaps.step_losses(tree(home), steps).unwrap().into_parts().0.unwrap()
        };
        let one = losses(&["big"]);
        assert_eq!((one.steps(), one.keeps_start()), (1, false));
        let beside = |notes: usize, subtasks: usize| Beside {
            notes,
            subtasks,
            links: 0,
        };
        assert_eq!(one.beside(), beside(1, 2));
        assert_eq!(losses(&["small"]).beside(), beside(0, 1));
        let both = losses(&["big", "small", "missing"]);
        assert_eq!((both.steps(), both.keeps_start()), (2, true));
        assert_eq!(both.beside(), beside(1, 3));

        let whole =
            phone.roadmaps.roadmap_losses(vec![tree(home)]).unwrap().into_parts().0.unwrap();
        assert!(!whole.loses_words());
        let whole = whole.openers().unwrap();
        assert_eq!(whole.steps(), 1);
        assert_eq!(whole.roadmaps(), [Some("Second roadmap".to_owned())]);

        assert!(phone.act(8000, DeleteRoadmap::new(tree(home))).has_written());
        assert!(!phone.act(9000, DeleteRoadmap::new(tree(home))).has_written());
        let title = TreeTitle::new("Renamed roadmap").unwrap();
        assert!(phone.act(9000, RenameRoadmap::new(tree(other), title)).has_written());

        let list = phone.roadmaps.list("1.0.0").unwrap().into_parts().0.unwrap();
        let titles: Vec<Option<&str>> =
            list.shown().listings().iter().map(|listing| listing.title()).collect();
        assert_eq!(titles, [Some("Renamed roadmap")]);
        let found = |words: &str| list.shown().search(words).len();
        assert_eq!(
            [found(" RENAMED "), found("original"), found("")],
            [1, 0, 1]
        );
    }

    #[test]
    fn unsaved_words_outlive_the_app_until_a_save_writes_each_where_it_belongs() {
        let mut phone = Phone::new("unsaved");
        let steps = vec![
            step("big", "Big task", "a0"),
            step("small", "Small task", "a1"),
        ];
        phone.make(5000, "t_000000000000000a", "Original roadmap", steps);
        let tree = TreeId::new("t_000000000000000a").unwrap();
        let big = StepId::new("big").unwrap();

        let typed = |text: &str, over: &str| Some(Typed::new(text.to_owned(), over.to_owned()));
        let line = DraftLine::new(LineTarget::NewSubtask, typed("Small part", "").unwrap());
        let draft = StepDraft::default()
            .with_name(typed(" Renamed task ", "Big task"))
            .with_note(typed("Its words", ""))
            .with_line(Some(line));
        phone.act(6000, KeepDraft::new(tree, big.clone(), draft.clone()));
        assert!(!phone.act(6000, KeepDraft::new(tree, big.clone(), draft.clone())).has_written());
        phone.restart();
        let kept = phone.page("t_000000000000000a", "big");
        assert_eq!(kept.draft(), &draft);
        assert_eq!(kept.row().label(), "Big task");
        assert_eq!(
            phone.page("t_000000000000000a", "small").draft(),
            &StepDraft::default()
        );

        // An app that dies once the step is written keeps the words beside it.
        let saving = Saving::new(draft.clone(), StepDraft::default());
        phone.act(7000, SaveStep::new(tree, big.clone(), saving.clone()));
        phone.restart();
        let between = phone.page("t_000000000000000a", "big");
        assert_eq!(between.row().label(), "Renamed task");
        assert_eq!(between.workspace(), &Workspace::default());
        assert_eq!(between.draft(), &draft.with_name(None));

        phone.act(8000, SaveBeside::new(tree, big, saving));
        let saved = phone.page("t_000000000000000a", "big");
        assert_eq!(saved.draft(), &StepDraft::default());
        assert_eq!(saved.workspace().note(), "Its words");
        let subtasks: Vec<(&str, bool)> = saved
            .workspace()
            .subtasks()
            .iter()
            .map(|subtask| (subtask.label(), subtask.is_done()))
            .collect();
        assert_eq!(subtasks, [("Small part", false)]);
        assert!(phone.held_drafts(tree).is_none());
    }

    #[test]
    fn a_line_is_saved_alone_and_the_rest_of_the_page_stays_unsaved() {
        let phone = Phone::new("line");
        phone.make(
            5000,
            "t_000000000000000a",
            "Original roadmap",
            vec![step("big", "Big task", "a0")],
        );
        let tree = TreeId::new("t_000000000000000a").unwrap();
        let big = StepId::new("big").unwrap();

        let typed = |text: &str, over: &str| Typed::new(text.to_owned(), over.to_owned());
        let rest = StepDraft::default()
            .with_name(Some(typed("Renamed task", "Big task")))
            .with_note(Some(typed("Its words", "")));
        let line = DraftLine::new(LineTarget::NewLink, typed("example.org/big task", ""));
        let saving = Saving::new(StepDraft::default().with_line(Some(line)), rest.clone());
        phone.act(6000, SaveStep::new(tree, big.clone(), saving.clone()));
        phone.act(6000, SaveBeside::new(tree, big.clone(), saving));

        let page = phone.page("t_000000000000000a", "big");
        assert_eq!(page.draft(), &rest);
        assert_eq!(page.row().label(), "Big task");
        assert_eq!(page.workspace().note(), "");
        let own: Vec<&str> = page.workspace().links().iter().map(OwnLink::url).collect();
        assert_eq!(own, ["https://example.org/big%20task"]);
    }

    #[test]
    fn a_save_over_a_step_that_changed_meanwhile_keeps_both_texts() {
        let phone = Phone::new("meanwhile");
        phone.make(
            5000,
            "t_000000000000000a",
            "Original roadmap",
            vec![step("big", "Big task", "a0")],
        );
        let tree = TreeId::new("t_000000000000000a").unwrap();
        let big = StepId::new("big").unwrap();
        let written = StepWords::default().with_description("One\nTwo\n").unwrap();
        phone.act(5000, ChangeStep::new(tree, big.clone(), written));
        let subtask = SubtaskLabel::new("Small part").unwrap();
        let subtask = vec![BesideChange::AddSubtask(subtask)];
        phone.act(5000, ChangeBeside::new(tree, big.clone(), subtask));
        let part = phone.page("t_000000000000000a", "big").workspace().subtasks()[0].id().clone();

        let typed = |text: &str, over: &str| Typed::new(text.to_owned(), over.to_owned());
        let long = StepDraft::default()
            .with_description(Some(typed("One\nTwo\nMine\n", "One\nTwo\n")))
            .with_note(Some(typed("My note", "")));
        let theirs = StepWords::default().with_label("Their task").unwrap();
        let theirs = theirs.with_description("Theirs\nOne\nTwo\n").unwrap();
        phone.act(6000, ChangeStep::new(tree, big.clone(), theirs));
        let their_note = vec![BesideChange::WriteNote(
            StepNoteText::new("Their note").unwrap(),
        )];
        phone.act(6000, ChangeBeside::new(tree, big.clone(), their_note));
        let their_part = SubtaskLabel::new("Their part").unwrap();
        let their_part = vec![BesideChange::RenameSubtask(part.clone(), their_part)];
        phone.act(6000, ChangeBeside::new(tree, big.clone(), their_part));

        let saving = Saving::new(long, StepDraft::default());
        phone.act(7000, SaveStep::new(tree, big.clone(), saving.clone()));
        phone.act(7000, SaveBeside::new(tree, big.clone(), saving));
        let page = phone.page("t_000000000000000a", "big");
        assert_eq!(page.row().description(), "Theirs\nOne\nTwo\nMine\n");
        let note = page.workspace().note();
        assert!(
            note.contains("Their note") && note.contains("My note"),
            "{note}"
        );

        let line = DraftLine::new(
            LineTarget::Subtask(part.clone()),
            typed("My part", "Small part"),
        );
        let short = StepDraft::default()
            .with_name(Some(typed("My task", "Big task")))
            .with_line(Some(line));
        phone.act(8000, KeepDraft::new(tree, big.clone(), short.clone()));
        let saving = Saving::new(short.clone(), StepDraft::default());
        let named = phone.act(8000, SaveStep::new(tree, big.clone(), saving.clone())).outcome();
        let now = "Their task".to_owned();
        assert_eq!(named, Outcome::Refused(Refusal::Overtaken { now }));
        let renamed = phone.act(8000, SaveBeside::new(tree, big.clone(), saving)).outcome();
        let now = "Their part".to_owned();
        assert_eq!(renamed, Outcome::Refused(Refusal::Overtaken { now }));
        assert_eq!(phone.page("t_000000000000000a", "big").draft(), &short);

        // Typed over what stands now, the words are saved, and a subtask that is gone is made anew.
        let gone = vec![BesideChange::DeleteSubtask(part.clone())];
        phone.act(9000, ChangeBeside::new(tree, big.clone(), gone));
        let line = DraftLine::new(LineTarget::Subtask(part), typed("My part", "Their part"));
        let short = short.with_name(Some(typed("My task", "Their task"))).with_line(Some(line));
        let saving = Saving::new(short, StepDraft::default());
        phone.act(9000, SaveStep::new(tree, big.clone(), saving.clone()));
        phone.act(9000, SaveBeside::new(tree, big, saving));
        let page = phone.page("t_000000000000000a", "big");
        assert_eq!(page.row().label(), "My task");
        let parts: Vec<&str> = page.workspace().subtasks().iter().map(Subtask::label).collect();
        assert_eq!(parts, ["My part"]);
        assert_eq!(page.draft(), &StepDraft::default());
    }

    #[test]
    fn saving_words_for_a_step_deleted_meanwhile_brings_it_back() {
        let phone = Phone::new("revived");
        let steps = vec![
            step("big", "Big task", "a0"),
            step("small", "Small task", "a1"),
        ];
        phone.make(5000, "t_000000000000000a", "Original roadmap", steps);
        let tree = TreeId::new("t_000000000000000a").unwrap();
        let big = StepId::new("big").unwrap();
        phone.act(6000, DeleteSteps::new(tree, vec![big.clone()]));

        let note = Typed::new("Its words".to_owned(), String::new());
        let saving = Saving::new(
            StepDraft::default().with_note(Some(note)),
            StepDraft::default(),
        );
        phone.act(7000, SaveStep::new(tree, big.clone(), saving.clone()));
        phone.act(7000, SaveBeside::new(tree, big, saving));

        let page = phone.page("t_000000000000000a", "big");
        assert_eq!(page.row().label(), "Big task");
        assert_eq!(page.workspace().note(), "Its words");
    }

    #[test]
    fn a_delete_tells_of_unsaved_words_and_takes_them_along() {
        let phone = Phone::new("lost_words");
        let steps = vec![
            step("big", "Big task", "a0"),
            step("small", "Small task", "a1"),
        ];
        phone.make(5000, "t_000000000000000a", "Original roadmap", steps);
        let tree = TreeId::new("t_000000000000000a").unwrap();
        let id = |step: &str| StepId::new(step).unwrap();
        let loses = |step: &str| {
            let losses = phone.roadmaps.step_losses(tree, vec![id(step)]).unwrap();
            losses.into_parts().0.unwrap().loses_words()
        };
        let whole = || {
            let losses = phone.roadmaps.roadmap_losses(vec![tree]).unwrap();
            losses.into_parts().0.unwrap().loses_words()
        };
        assert_eq!((loses("big"), whole()), (false, false));

        let words = |text: &str| {
            let note = Typed::new(text.to_owned(), String::new());
            StepDraft::default().with_note(Some(note))
        };
        phone.act(6000, KeepDraft::new(tree, id("big"), words("Big words")));
        assert_eq!((loses("big"), loses("small"), whole()), (true, false, true));
        phone.act(
            6000,
            KeepDraft::new(tree, id("small"), words("Small words")),
        );

        phone.act(7000, DeleteSteps::new(tree, vec![id("big")]));
        let late = KeepDraft::new(tree, id("big"), words("Late words"));
        assert!(!phone.act(7000, late).has_written());
        let left = StepDrafts::default().with_draft(id("small"), words("Small words"));
        assert_eq!(phone.held_drafts(tree), left.row());

        phone.act(8000, DeleteRoadmap::new(tree));
        let late = KeepDraft::new(tree, id("small"), words("Late words"));
        assert!(!phone.act(8000, late).has_written());
        assert_eq!(phone.held_drafts(tree), None);
    }

    // The first opens the second, and a third that stays opens the first.
    #[test]
    fn roadmaps_that_go_together_lose_no_opener_among_them_and_the_words_of_each() {
        let phone = Phone::new("go_together");
        let first = "t_000000000000000a";
        let second = "t_000000000000000b";
        let third = "t_000000000000000c";
        let id = |tree: &str| TreeId::new(tree).unwrap();
        for (tree, title) in [
            (first, "First roadmap"),
            (second, "Second roadmap"),
            (third, "Third roadmap"),
        ] {
            phone.make(5000, tree, title, vec![step("next", "Next roadmap", "a0")]);
        }
        phone.point(6000, first, "next", second);
        phone.point(6000, third, "next", first);

        let words = Typed::new("Big words".to_owned(), String::new());
        let draft = StepDraft::default().with_note(Some(words));
        phone.act(
            7000,
            KeepDraft::new(id(second), StepId::new("next").unwrap(), draft),
        );

        let losses = |trees: &[&str]| {
            let trees = trees.iter().map(|tree| id(tree)).collect();
            let losses = phone.roadmaps.roadmap_losses(trees).unwrap();
            let losses = losses.into_parts().0.unwrap();
            let holders = losses.openers().unwrap().roadmaps().to_vec();
            (
                holders.into_iter().flatten().collect::<Vec<_>>(),
                losses.loses_words(),
            )
        };
        assert_eq!(losses(&[second]), (vec!["First roadmap".to_owned()], true));
        assert_eq!(
            losses(&[first, second]),
            (vec!["Third roadmap".to_owned()], true)
        );
        assert_eq!(
            losses(&[third, second]),
            (vec!["First roadmap".to_owned()], true)
        );
        assert_eq!(losses(&[first]), (vec!["Third roadmap".to_owned()], false));
        assert_eq!(losses(&[]), (vec![], false));
    }

    #[test]
    fn a_roadmaps_kinds_are_made_named_recolored_with_their_steps_and_deleted() {
        let phone = Phone::new("kinds");
        let tree = TreeId::new("t_000000000000000a").unwrap();
        let steps = vec![
            step("big", "Big task", "a0"),
            step("small", "Small task", "a1"),
        ];
        phone.make(5000, "t_000000000000000a", "Original roadmap", steps);
        let recolored = RecolorSteps::new(tree, vec![StepId::new("small").unwrap()], Hue::Olive);
        assert!(phone.act(6000, recolored).has_written());
        let legend = || -> Vec<(Hue, String, String, usize)> {
            let details = phone.open("t_000000000000000a").shown().details().unwrap();
            let rows = details.kinds().iter();
            rows.map(|row| {
                (
                    row.hue(),
                    row.label().to_owned(),
                    row.description().to_owned(),
                    row.steps(),
                )
            })
            .collect()
        };
        let row = |hue, label: &str, description: &str, steps| {
            (hue, label.to_owned(), description.to_owned(), steps)
        };

        let words = KindWords::default().with_label("Build").unwrap();
        let made = phone.act(7000, CreateKind::new(tree, Hue::Terracotta, words));
        let Outcome::Done(build) = made.outcome() else {
            panic!("no kind was made");
        };
        let words = KindWords::default().with_description("Things you make").unwrap();
        assert!(phone.act(8000, ChangeKind::new(tree, build.clone(), words)).has_written());
        assert_eq!(
            legend(),
            [
                row(Hue::Terracotta, "Build", "Things you make", 1),
                row(Hue::Olive, "", "", 1),
            ]
        );

        let kind = Wearers::Kind(build.clone());
        let claimed = RecolorKind::new(tree, Wearers::Hue(Hue::Olive), Hue::Terracotta);
        let worn = Refusal::HueWorn {
            place: 0,
            hue: Hue::Terracotta,
        };
        assert_eq!(phone.act(9000, claimed).outcome(), Outcome::Refused(worn));
        assert!(phone.act(9000, RecolorKind::new(tree, kind, Hue::Plum)).has_written());
        let alone = RecolorKind::new(tree, Wearers::Hue(Hue::Olive), Hue::Sky);
        assert!(phone.act(10_000, alone).has_written());
        assert_eq!(
            legend(),
            [
                row(Hue::Plum, "Build", "Things you make", 1),
                row(Hue::Sky, "", "", 1),
            ]
        );

        let named = NameHue::new(
            tree,
            Hue::Sky,
            KindWords::default().with_label("Learn").unwrap(),
        );
        assert!(phone.act(10_100, named).has_written());
        let described = KindWords::default().with_description("Things to know").unwrap();
        assert!(phone.act(10_200, NameHue::new(tree, Hue::Sky, described)).has_written());
        assert!(
            phone
                .act(
                    10_300,
                    RecolorKind::new(tree, Wearers::Hue(Hue::Sky), Hue::Gold)
                )
                .has_written()
        );
        assert_eq!(
            legend(),
            [
                row(Hue::Plum, "Build", "Things you make", 1),
                row(Hue::Gold, "Learn", "Things to know", 1),
            ]
        );

        let refused = phone.act(11_000, DeleteKind::new(tree, build.clone())).outcome();
        assert_eq!(refused, Outcome::Refused(Refusal::KindWorn(build.clone())));
        let big = vec![StepId::new("big").unwrap()];
        assert!(phone.act(12_000, RecolorSteps::new(tree, big, Hue::Gold)).has_written());
        assert!(phone.act(13_000, DeleteKind::new(tree, build.clone())).has_written());
        assert!(!phone.act(14_000, DeleteKind::new(tree, build.clone())).has_written());
        assert_eq!(legend(), [row(Hue::Gold, "Learn", "Things to know", 2)]);
        let gone = RecolorKind::new(tree, Wearers::Kind(build.clone()), Hue::Brick);
        let gone = phone.act(15_000, gone).outcome();
        assert_eq!(gone, Outcome::Refused(Refusal::GoneKind(build)));
    }

    #[test]
    fn a_guide_is_joined_with_what_was_written_meanwhile_and_a_blank_one_is_none() {
        let phone = Phone::new("guide");
        let tree = TreeId::new("t_000000000000000a").unwrap();
        phone.make(5000, "t_000000000000000a", "Original roadmap", vec![]);
        let guide = |text: &str, over: &str| {
            WriteGuide::new(tree, Typed::new(text.to_owned(), over.to_owned()))
        };
        let stands = || {
            let details = phone.open("t_000000000000000a").shown().details().unwrap();
            details.guide().to_owned()
        };

        let original = "First line.\nLast line.";
        assert!(phone.act(6000, guide(original, "")).has_written());
        let elsewhere = guide("Another first line.\nLast line.", original);
        assert!(phone.act(7000, elsewhere).has_written());
        let here = guide("First line.\nAnother last line.", original);
        assert!(phone.act(8000, here).has_written());
        let joined = "Another first line.\nAnother last line.";
        assert_eq!(stands(), joined);

        let refused = phone.act(9000, guide(&"a".repeat(5001), joined)).outcome();
        let too_long = TextError::TooLong {
            chars: 5001,
            max_chars: 5000,
        };
        assert_eq!(refused, Outcome::Refused(Refusal::Guide(too_long)));
        assert!(phone.act(10_000, guide(" \n ", joined)).has_written());
        assert_eq!(stands(), "");
    }

    #[test]
    fn an_exported_roadmap_is_read_back_to_the_same_steps() {
        let phone = Phone::new("export");
        let described = json!({ "op": "update", "t": "node", "id": "small",
            "f": { "color": "olive", "description": "Its words",
                "links": [{ "url": "https://example.org", "label": "" }] } });
        let steps = vec![
            step("big", "Big task", "a0"),
            step("small", "Small task", "a1"),
            step("last", "Last task", "a2"),
            link("big", "small"),
            link("big", "last"),
            link("small", "last"),
        ];
        phone.make(5000, "t_000000000000000a", "Original roadmap", steps);
        phone.write(5200, "tree/t_000000000000000a", json!([described]));
        let learn = KindWords::default().with_label("Learn").unwrap();
        let tree = TreeId::new("t_000000000000000a").unwrap();
        assert!(phone.act(5500, CreateKind::new(tree, Hue::Olive, learn)).has_written());
        phone.mark(6000, "t_000000000000000a", "big");

        let open = phone.open("t_000000000000000a");
        let file = open.shown().exported("Work/home: plans").unwrap();
        assert_eq!(file.file_name(), "Work-home- plans.md");
        assert_eq!(
            file.text(),
            "# Original roadmap\n\
             <!-- windmill:roadmap 2 -->\n\
             - [x] Big task <!-- windmill:kind terracotta -->\n  \
               - Small task <!-- windmill:kind olive Learn -->\n    \
                 > Its words\n    \
                 <https://example.org>\n  \
               - Last task <!-- windmill:kind terracotta -->\n    \
                 > needs also: Small task"
        );

        let plan = ReadPlan::new(file.text());
        let counts = plan.counts();
        assert_eq!((counts.steps, counts.done, counts.notes), (3, 1, 2));
    }

    #[test]
    fn a_step_is_as_done_as_the_roadmap_it_opens_and_its_own_mark_waits_beside_it() {
        let phone = Phone::new("pointed");
        let (original, second) = ("t_000000000000000a", "t_000000000000000b");
        let id = |tree: &str| TreeId::new(tree).unwrap();
        let big = || StepId::new("big").unwrap();
        let steps = vec![
            step("big", "Big task", "a0"),
            step("small", "Small task", "a1"),
            link("big", "small"),
        ];
        phone.make(5000, original, "Original roadmap", steps);
        phone.make(
            6000,
            second,
            "Second roadmap",
            vec![step("one", "First task", "a0")],
        );
        phone.mark(7000, original, "big");

        let stands = || {
            let open = phone.open(original);
            let page = open.shown().page(&big()).unwrap();
            let small = open.shown().row(&StepId::new("small").unwrap()).unwrap().state();
            let list = phone.roadmaps.list("1.0.0").unwrap().into_parts().0.unwrap();
            let listed =
                list.shown().listings().iter().find(|listed| listed.tree() == id(original));
            let opened = page.row().opens().map(|opened| opened.counts().unwrap());
            (
                page.row().state(),
                opened,
                page.set_aside(),
                small,
                listed.unwrap().counts().unwrap().done(),
            )
        };
        let (done, up_next, locked) =
            (StepState::Complete, StepState::Available, StepState::Locked);
        assert_eq!(stands(), (done, None, None, up_next, 1));

        let pointed = |at: u64, opens: Option<&str>| {
            phone.act(at, PointStep::new(id(original), big(), opens.map(id)))
        };
        assert!(pointed(8000, Some(second)).has_written());
        assert!(!pointed(8500, Some(second)).has_written());
        assert_eq!(
            stands(),
            (up_next, Some(Counts::new(0, 1)), Some(1), locked, 0)
        );

        phone.mark(9000, second, "one");
        assert_eq!(stands(), (done, Some(Counts::new(1, 1)), None, up_next, 1));

        assert!(pointed(10_000, None).has_written());
        assert!(!pointed(10_500, None).has_written());
        assert_eq!(stands(), (done, None, None, up_next, 1));
    }

    #[test]
    fn a_step_opens_no_roadmap_that_leads_back_to_its_own_or_that_is_gone() {
        let phone = Phone::new("barred");
        let (original, second, free) = (
            "t_000000000000000a",
            "t_000000000000000b",
            "t_000000000000000c",
        );
        let id = |tree: &str| TreeId::new(tree).unwrap();
        for (tree, title) in [
            (original, "Original roadmap"),
            (second, "Second roadmap"),
            (free, "Free roadmap"),
        ] {
            phone.make(5000, tree, title, vec![step("one", "First task", "a0")]);
        }
        phone.point(7000, second, "one", original);

        let one = StepId::new("one").unwrap();
        let pointed = |opens: &str| {
            let point = PointStep::new(id(original), one.clone(), Some(id(opens)));
            phone.act(8000, point).outcome()
        };
        let barred = |tree: &str, reason| {
            Outcome::Refused(Refusal::LeadsBack {
                tree: id(tree),
                reason,
            })
        };
        assert_eq!(pointed(original), barred(original, LeadsBack::This));
        assert_eq!(pointed(second), barred(second, LeadsBack::Opens));

        let read = phone.roadmaps.openable(id(original)).unwrap().into_parts().0.unwrap();
        let reasons =
            read.rows().iter().map(|row| (row.title().unwrap().to_owned(), row.leads_back()));
        let mut reasons: Vec<(String, Option<LeadsBack>)> = reasons.collect();
        reasons.sort_by(|one, other| one.0.cmp(&other.0));
        assert_eq!(
            reasons,
            [
                ("Free roadmap".to_owned(), None),
                ("Original roadmap".to_owned(), Some(LeadsBack::This)),
                ("Second roadmap".to_owned(), Some(LeadsBack::Opens)),
            ]
        );

        assert!(phone.act(9000, DeleteRoadmap::new(id(free))).has_written());
        assert_eq!(
            pointed(free),
            Outcome::Refused(Refusal::GoneRoadmap(id(free)))
        );
    }

    #[test]
    fn roadmaps_that_two_devices_joined_into_a_ring_are_read_everywhere_and_parted_again() {
        let phone = Phone::new("ring");
        let ring = [
            "t_000000000000000a",
            "t_000000000000000b",
            "t_000000000000000c",
        ];
        let id = |tree: &str| TreeId::new(tree).unwrap();
        for (place, tree) in ring.into_iter().enumerate() {
            let steps = vec![
                step("own", "Own task", "a0"),
                step("next", "Next roadmap", "a1"),
            ];
            phone.make(5000, tree, &format!("Roadmap {place}"), steps);
            phone.mark(6000, tree, "own");
        }
        for place in 0..3 {
            phone.point(7000, ring[place], "next", ring[(place + 1) % 3]);
        }

        let next = StepId::new("next").unwrap();
        let shown = |tree: &str| {
            let open = phone.open(tree);
            assert!(open.shown().graph(None).is_ok());
            let opened = open.shown().page(&next).unwrap().row().opens().unwrap().clone();
            (open.shown().counts(), opened.loops_back())
        };
        assert_eq!(ring.map(shown), [(Counts::new(1, 2), true); 3]);
        let listed = phone.roadmaps.list("1.0.0").unwrap().into_parts().0.unwrap();
        assert_eq!(listed.shown().listings().len(), 3);
        let openable = phone.roadmaps.openable(id(ring[0])).unwrap().into_parts().0.unwrap();
        let reasons: Vec<Option<LeadsBack>> =
            openable.rows().iter().map(|row| row.leads_back()).collect();
        assert_eq!(
            reasons,
            [LeadsBack::This, LeadsBack::Opens, LeadsBack::Opens].map(Some)
        );
        let losses =
            phone.roadmaps.roadmap_losses(vec![id(ring[0])]).unwrap().into_parts().0.unwrap();
        assert_eq!(losses.openers().unwrap().steps(), 1);

        let parted = phone.act(8000, PointStep::new(id(ring[2]), next.clone(), None));
        assert!(parted.has_written());
        phone.mark(9000, ring[2], "next");
        assert_eq!(phone.open(ring[0]).shown().counts(), Counts::new(2, 2));
    }

    #[test]
    fn a_step_whose_roadmap_is_deleted_says_so_and_goes_by_its_own_mark() {
        let phone = Phone::new("dangling");
        let (original, second) = ("t_000000000000000a", "t_000000000000000b");
        phone.make(
            5000,
            original,
            "Original roadmap",
            vec![step("big", "Big task", "a0")],
        );
        phone.make(
            6000,
            second,
            "Second roadmap",
            vec![step("one", "First task", "a0")],
        );
        phone.mark(7000, original, "big");
        phone.point(7500, original, "big", second);
        assert!(phone.act(8000, DeleteRoadmap::new(TreeId::new(second).unwrap())).has_written());

        let page = phone.page(original, "big");
        let opened = page.row().opens().unwrap();
        assert_eq!(
            (opened.status(), opened.title()),
            (OpeningStatus::Dangling, None)
        );
        let row = page.row();
        assert_eq!(
            (row.state(), row.takes_mark(), page.set_aside()),
            (StepState::Complete, false, None)
        );
    }

    // A phone that never synced holds no roadmap that a step owns, so the account is told of one.
    #[test]
    fn what_stands_under_a_step_is_asked_for_its_words_and_for_its_name() {
        let phone = Phone::new("below");
        let records = json!([
            { "id": "Year", "nodes": [{ "id": "last", "branch": "Own" }] },
            { "id": "Own", "parent": { "tree": "Year", "step": "last" }, "nodes": [{ "id": "last", "branch": "Deep" }] },
            { "id": "Deep", "parent": { "tree": "Own", "step": "last" }, "nodes": [{ "id": "last" }] },
            { "id": "Other", "nodes": [{ "id": "last" }], "pointers": [{ "node": "last", "opens": "Own" }] },
        ]);
        let records: Vec<RoadmapRecord> = serde_json::from_value(records).unwrap();
        let names = Names::new(&records, None).unwrap();
        let account = RoadmapRecord::account(&records, &names).unwrap();

        for name in ["Year", "Own", "Deep", "Other"] {
            let title = if name == "Deep" { "Own" } else { name };
            let tree = names.id(name).unwrap().text();
            phone.make(5000, &tree, title, vec![step("last", "Last task", "a0")]);
        }
        let asks = |name: &str, opening: Option<&str>| {
            let ask = AskBelow {
                account: &account,
                tree: names.id(name).unwrap(),
                opening: opening.map(|name| names.id(name).unwrap()).into_iter().collect(),
            };
            phone.roadmaps.store().read(ask).unwrap().into_parts().0
        };
        assert_eq!(asks("Own", None), (false, false));

        let words = Typed::new("Not saved".to_owned(), String::new());
        let draft = StepDraft::default().with_note(Some(words));
        let keep = KeepDraft::new(
            names.id("Deep").unwrap(),
            StepId::new("last").unwrap(),
            draft,
        );
        assert!(phone.act(7000, keep).has_written());
        assert_eq!(asks("Own", None), (true, false));
        assert_eq!(asks("Other", None), (false, true));
        assert_eq!(asks("Deep", None), (true, false));
        assert_eq!(asks("Deep", Some("Own")), (true, true));
    }

    #[test]
    #[ignore = "it measures, and only a release build tells anything"]
    fn the_time_a_board_of_five_thousand_steps_takes_is_told() {
        let phone = Phone::new("measured");
        let ord = |place: usize| format!("b{place:04}V");
        let steps = (0..5000).map(|place| {
            step(
                &format!("step-{place}"),
                &format!("Task {place}"),
                &ord(place),
            )
        });
        let links = (1..5000).map(|place| {
            link(
                &format!("step-{}", (place - 1) / 3),
                &format!("step-{place}"),
            )
        });
        phone.make(
            5000,
            "t_000000000000000a",
            "Original roadmap",
            steps.chain(links).collect(),
        );

        let tree = TreeId::new("t_000000000000000a").unwrap();
        for round in 0..5 {
            let started = Instant::now();
            let open = phone.open("t_000000000000000a");
            let read = started.elapsed();
            let board = open.shown().board(&BoardQuery::default());
            println!("read {read:?}, with the Board {:?}", started.elapsed());
            assert_eq!(board.overall().total(), 5000 + round as usize);

            let started = Instant::now();
            let found = open.shown().board(&BoardQuery::default().with_words("task 49"));
            println!(
                "found {} in {:?}",
                found.column(StepState::Locked).count(),
                started.elapsed()
            );

            let step = StepId::new(&format!("step-{round}")).unwrap();
            let complete = StepMark::Complete {
                out_of_order: false,
            };
            let started = Instant::now();
            let marked = phone.act(6000 + round, MarkStep::new(tree, step, complete));
            assert!(marked.has_written());
            println!("marked in {:?}", started.elapsed());

            let words = StepWords::default().with_label("New task").unwrap();
            let started = Instant::now();
            let made = phone.act(6000 + round, CreateStep::new(tree, words, vec![]));
            assert!(made.has_written());
            println!("made a step in {:?}", started.elapsed());
            assert!(open.shown().row(&StepId::new("step-0").unwrap()).is_some());
        }
    }

    #[test]
    #[ignore = "it measures, and only a release build tells anything"]
    fn the_time_fifty_roadmaps_inside_one_take_is_told() {
        let phone = Phone::new("measured_inside");
        let outer = "t_000000000000000a";
        let steps = |count: usize| -> Vec<Value> {
            let steps = (0..count).map(|place| {
                step(
                    &format!("step-{place}"),
                    &format!("Task {place}"),
                    &format!("b{place:04}V"),
                )
            });
            let links = (1..count).map(|place| {
                link(
                    &format!("step-{}", (place - 1) / 3),
                    &format!("step-{place}"),
                )
            });
            steps.chain(links).collect()
        };
        phone.make(5000, outer, "Original roadmap", steps(5000));

        // Ten that it opens, twenty under those, and twenty under these.
        let inner = |place: usize| format!("t_{:016x}", 0x100 + place);
        for place in 0..50 {
            phone.make(5001, &inner(place), &format!("Roadmap {place}"), steps(20));
            let (holder, by) = match place {
                0..10 => (outer.to_owned(), format!("step-{}", 4000 + place)),
                10..30 => (inner((place - 10) / 2), format!("step-{}", 10 + place % 2)),
                _ => (inner(place - 20), "step-10".to_owned()),
            };
            phone.point(5002, &holder, &by, &inner(place));
        }

        for round in 0..5 {
            let started = Instant::now();
            let open = phone.open(outer);
            let read = started.elapsed();
            assert_eq!(
                open.shown().board(&BoardQuery::default()).overall().total(),
                5000
            );
            println!("read {read:?}, with the Board {:?}", started.elapsed());

            let started = Instant::now();
            let graph = open.shown().graph(None).unwrap();
            println!("its Graph {:?}", started.elapsed());

            let step = StepId::new(&format!("step-{round}")).unwrap();
            let complete = StepMark::Complete {
                out_of_order: false,
            };
            for tree in [outer.to_owned(), inner(49)] {
                let started = Instant::now();
                let act = MarkStep::new(TreeId::new(&tree).unwrap(), step.clone(), complete);
                assert!(phone.act(6000 + round, act).has_written());
                let marked = started.elapsed();
                let open = phone.open(outer);
                open.shown().board(&BoardQuery::default());
                let board = started.elapsed();
                open.shown().graph(Some(&graph)).unwrap();
                println!(
                    "marked in {marked:?}, to the Board {board:?}, to the Graph {:?}",
                    started.elapsed()
                );
            }

            let started = Instant::now();
            phone.open(&inner(0));
            println!("one inside {:?}", started.elapsed());
            let started = Instant::now();
            phone.roadmaps.openable(TreeId::new(outer).unwrap()).unwrap();
            println!("what may be opened {:?}", started.elapsed());
        }
    }
}
