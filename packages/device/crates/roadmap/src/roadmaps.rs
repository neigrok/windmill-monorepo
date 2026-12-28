use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use device_kit::acts::{Acted, Held, Outcome, Unwritten};
use device_kit::errors::StoreError;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::watch::Observed;
use product_roadmap::PRODUCT;
use product_roadmap::ids::{StepId, TreeId};
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica::outcome::LocalRefusal;
use sync_replica_sqlite::function::WritePlan;

use crate::acts::act::{Acting, RoadmapAct};
use crate::acts::drop_left::DropLeft;
use crate::acts::write_left::WriteLeft;
use crate::errors::{Refusal, Unreadable};
use crate::list::RoadmapList;
use crate::losses::{RoadmapLosses, StepLosses};
use crate::open::Asked;
use crate::reading::{ReadList, ReadRoadmap, ReadRoadmapLosses, ReadStepLosses, ReadUnfinished};

// The roadmaps of a phone, over a store of their own.
pub struct Roadmaps {
    store: ProductStore,
    // The notes whose next part was not taken since the app started, each by its key and as it stood. One is tried again when it says something else, or at the next start.
    stuck: Mutex<BTreeMap<Box<str>, Json>>,
}

impl Roadmaps {
    const REGISTRY: &'static str =
        include_str!("../../../../api-contract/roadmap/sync/roadmap.registry.json");

    pub fn new(place: &DataPlace, presence: Presence) -> Result<Roadmaps, StoreError> {
        let store = ProductStore::new(place, PRODUCT, Roadmaps::REGISTRY, presence)?;

        let stuck = Mutex::new(BTreeMap::new());
        Ok(Roadmaps { store, stuck })
    }

    pub fn store(&self) -> &ProductStore {
        &self.store
    }

    pub fn list(&self) -> Result<Observed<Result<Held<RoadmapList>, Unreadable>>, StoreError> {
        self.store.read(ReadList)
    }

    pub fn open(&self, tree: TreeId) -> Result<Observed<Result<Asked, Unreadable>>, StoreError> {
        self.store.read(ReadRoadmap::new(tree))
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
        tree: TreeId,
    ) -> Result<Observed<Result<RoadmapLosses, Unreadable>>, StoreError> {
        self.store.read(ReadRoadmapLosses::new(tree))
    }

    pub fn act<A: RoadmapAct>(
        &self,
        plan: WritePlan,
        act: A,
    ) -> Result<Acted<Refusal, Unreadable, A::Made>, StoreError>
    where
        A::Made: Clone,
    {
        let written = self.store.write(plan, Acting::new(act))?;

        Ok(Acted::new(written))
    }

    // Writes what acts left to write, as each reading is to find all of it. Every roadmap has its turn, and one that stays unfinished is told of once.
    pub fn finish(&self, moment: &ClockReading) -> Result<Vec<Unwritten<Unreadable>>, StoreError> {
        let held = match self.store.read(ReadUnfinished)?.into_parts().0 {
            Ok(held) => held,
            Err(unreadable) => return Ok(vec![Unwritten::Unreadable(unreadable)]),
        };

        let mut met = Vec::new();
        for note in held.shown() {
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

        let mut stuck = self.stuck();
        let new = met.into_iter().filter_map(|(row, unwritten)| {
            let known = stuck.insert(row.row_key().into(), row.value().clone());
            known.is_none().then_some(unwritten)
        });
        Ok(new.collect())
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
                    self.act(plan.clone(), DropLeft::new(tree))?;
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
    use product_roadmap::account::Counts;
    use product_roadmap::errors::TextError;
    use product_roadmap::reads::graph::StepState;
    use product_roadmap::records::Hue;
    use product_roadmap::values::{StepNoteText, SubtaskLabel, TreeTitle};
    use product_roadmap::written_plan::imported::{Graft, Planting};
    use product_roadmap::written_plan::kinds::{PlanKind, PlanUse};
    use product_roadmap::written_plan::plan::WrittenPlan;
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
    use crate::acts::recolor_kind::{RecolorKind, Wearers};
    use crate::acts::recolor_steps::RecolorSteps;
    use crate::acts::rename_roadmap::RenameRoadmap;
    use crate::acts::save_beside::SaveBeside;
    use crate::acts::save_step::SaveStep;
    use crate::acts::write_guide::WriteGuide;
    use crate::board::{Board, BoardQuery};
    use crate::held_kind::KindWords;
    use crate::losses::Beside;
    use crate::made_note::MadeNote;
    use crate::open::OpenRoadmap;
    use crate::read_plan::ReadPlan;
    use crate::step::draft::{DraftLine, LineTarget, Saving, StepDraft, StepDrafts, Typed};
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
            let note = held.shown().iter().find(|note| note.row().row_key() == key);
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

        fn mark(&self, at: u64, tree: &str, step: &str) {
            let mark = json!({ "status": "complete", "outOfOrder": false });
            let write =
                json!([{ "op": "write", "t": "progress", "id": step, "f": { "mark": mark } }]);
            self.write(at, &format!("self/overlay/{tree}"), write);
        }

        fn open(&self, tree: &str) -> Box<Held<OpenRoadmap>> {
            let read = self.roadmaps.open(TreeId::new(tree).unwrap()).unwrap();
            match read.into_parts().0.unwrap() {
                Asked::Open(open) => open,
                Asked::Missing | Asked::Unread => panic!("{tree} is not open"),
            }
        }

        fn page(&self, tree: &str, step: &str) -> StepPage {
            self.open(tree).shown().page(&StepId::new(step).unwrap()).unwrap()
        }

        fn held_drafts(&self, tree: TreeId) -> Option<Json> {
            self.roadmaps.store().read(AskDrafts(tree)).unwrap().into_parts().0
        }
    }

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

    struct AskBinding;

    impl ReadingFunction for AskBinding {
        type Answer = Option<Binding>;

        fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
            store.read(&BindingQuery)
        }
    }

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

        let list = phone.roadmaps.list().unwrap().into_parts().0.unwrap();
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
        let unfinished = phone.roadmaps.open(tree).unwrap().into_parts().0.unwrap();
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

        let whole = phone.roadmaps.roadmap_losses(tree(home)).unwrap().into_parts().0.unwrap();
        assert!(!whole.loses_words());
        let whole = whole.openers().unwrap();
        assert_eq!(whole.steps(), 1);
        assert_eq!(whole.roadmaps(), [Some("Second roadmap".to_owned())]);

        assert!(phone.act(8000, DeleteRoadmap::new(tree(home))).has_written());
        assert!(!phone.act(9000, DeleteRoadmap::new(tree(home))).has_written());
        let title = TreeTitle::new("Renamed roadmap").unwrap();
        assert!(phone.act(9000, RenameRoadmap::new(tree(other), title)).has_written());

        let list = phone.roadmaps.list().unwrap().into_parts().0.unwrap();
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
            let losses = phone.roadmaps.roadmap_losses(tree).unwrap();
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
        let left = StepDrafts::default().with_draft(id("small"), words("Small words"));
        assert_eq!(phone.held_drafts(tree), left.row());
        phone.act(8000, DeleteRoadmap::new(tree));
        assert_eq!(phone.held_drafts(tree), None);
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
}
