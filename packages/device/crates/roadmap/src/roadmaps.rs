use device_kit::errors::StoreError;
use device_kit::store::{DataPlace, ProductStore};
use product_roadmap::PRODUCT;
use product_roadmap::ids::TreeId;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::watch::Observed;

use crate::errors::Unreadable;
use crate::list::RoadmapList;
use crate::open::Asked;
use crate::reading::{ReadList, ReadRoadmap};

// The roadmaps of a phone, over a store of their own.
pub struct Roadmaps {
    store: ProductStore,
}

impl Roadmaps {
    const REGISTRY: &'static str =
        include_str!("../../../../api-contract/roadmap/sync/roadmap.registry.json");

    pub fn new(place: &DataPlace, presence: Presence) -> Result<Roadmaps, StoreError> {
        let store = ProductStore::new(place, PRODUCT, Roadmaps::REGISTRY, presence)?;

        Ok(Roadmaps { store })
    }

    pub fn store(&self) -> &ProductStore {
        &self.store
    }

    pub fn list(&self) -> Result<Observed<Result<RoadmapList, Unreadable>>, StoreError> {
        self.store.read(ReadList)
    }

    pub fn open(&self, tree: TreeId) -> Result<Observed<Result<Asked, Unreadable>>, StoreError> {
        self.store.read(ReadRoadmap::new(tree))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Instant;
    use std::{env, fs, process};

    use product_roadmap::account::Counts;
    use product_roadmap::ids::StepId;
    use product_roadmap::reads::graph::StepState;
    use serde_json::{Value, json};
    use sync_core::json::Json;
    use sync_replica::clock::ClockReading;
    use sync_replica::gestures::gesture::Gesture;
    use sync_replica::model::replica_meta::Binding;
    use sync_replica::queries::binding::BindingQuery;
    use sync_replica_sqlite::errors::TurnError;
    use sync_replica_sqlite::function::{
        Drafted, LentStore, ReadingFunction, WritePlan, WritingDesk, WritingFunction,
    };

    use super::*;
    use crate::board::{Board, BoardQuery};
    use crate::open::OpenRoadmap;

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

        fn write(&self, at: u64, scope: &str, changes: Value) {
            let planned = self.roadmaps.store().read(AskBinding).unwrap().into_parts().0;
            let plan = WritePlan::new(planned, ClockReading::new(at, 1000, "first boot"));
            let write = WriteChanges {
                scope: Json::parse(json!(scope).to_string().as_bytes()).unwrap(),
                changes: Json::parse(changes.to_string().as_bytes()).unwrap(),
            };

            let written = self.roadmaps.store().write(plan, write).unwrap();
            assert!(written.settled().is_some());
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

        fn open(&self, tree: &str) -> Box<OpenRoadmap> {
            let read = self.roadmaps.open(TreeId::new(tree).unwrap()).unwrap();
            match read.into_parts().0.unwrap() {
                Asked::Open(open) => open,
                Asked::Missing | Asked::Unread => panic!("{tree} is not open"),
            }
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

        let board = phone.open("t_000000000000000a").board(&BoardQuery::default());
        assert_eq!(labels(&board, StepState::Available), ["Small task"]);
        assert_eq!(labels(&board, StepState::Locked), ["Big task", "Last task"]);

        phone.mark(7000, "t_000000000000000a", "small");
        let board = phone.open("t_000000000000000a").board(&BoardQuery::default());
        assert_eq!(labels(&board, StepState::Complete), ["Small task"]);
        assert_eq!(labels(&board, StepState::Available), ["Big task"]);

        let list = phone.roadmaps.list().unwrap().into_parts().0.unwrap();
        let listed: Vec<(Option<&str>, Option<Counts>)> =
            list.listings().iter().map(|listing| (listing.title(), listing.counts())).collect();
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
            let row = open.row(&StepId::new("big").unwrap()).unwrap();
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

        for round in 0..5 {
            let started = Instant::now();
            let open = phone.open("t_000000000000000a");
            let read = started.elapsed();
            let board = open.board(&BoardQuery::default());
            println!("read {read:?}, with the Board {:?}", started.elapsed());
            assert_eq!(board.overall().total(), 5000);

            let started = Instant::now();
            let found = open.board(&BoardQuery::default().with_words("task 49"));
            println!(
                "found {} in {:?}",
                found.column(StepState::Locked).count(),
                started.elapsed()
            );

            phone.mark(6000 + round, "t_000000000000000a", &format!("step-{round}"));
            assert!(open.row(&StepId::new("step-0").unwrap()).is_some());
        }
    }
}
