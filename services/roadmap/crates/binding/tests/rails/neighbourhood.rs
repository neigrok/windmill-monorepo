use std::sync::Arc;

use binding::binding::RoadmapBinding;
use binding::codec::RecordCodec;
use binding::stored_account::{AccountRead, StoredAccount};
use binding::stored_neighbourhood::StoredNeighbourhood;
use product_roadmap::batch::VersionedBatch;
use product_roadmap::gallery::OwnScopeEditedAt;
use product_roadmap::ids::{TreeId, Version};
use product_roadmap::refresh::{ListingRefresh, RefreshState, Staleness};
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::test_runner::TestRunner;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_memory::state::{KeptSection, ServerState};
use sync_server::ports::store::Store;

// One of Ann's trees as the store holds it: its seat, its scope's meta and steps, its overlay's marks and pointers.
#[derive(Clone, Debug)]
struct Planted {
    id: u64,
    alive: bool,
    parent: Option<Seat>,
    title: Option<&'static str>,
    steps: Vec<PlantedStep>,
    marks: Vec<&'static str>,
    pointers: Vec<PlantedPointer>,
}

#[derive(Clone, Copy, Debug)]
struct Seat {
    holder: u64,
    step: &'static str,
}

impl Seat {
    fn new(holder: u64, step: &'static str) -> Seat {
        Seat { holder, step }
    }
}

#[derive(Clone, Debug)]
struct PlantedStep {
    id: &'static str,
    alive: bool,
    branch: Option<u64>,
}

impl PlantedStep {
    fn new(id: &'static str, alive: bool, branch: Option<u64>) -> PlantedStep {
        PlantedStep { id, alive, branch }
    }
}

// A pointer row of the overlay, dead where it opens nothing.
#[derive(Clone, Debug)]
struct PlantedPointer {
    step: &'static str,
    opens: Option<u64>,
}

impl PlantedPointer {
    fn new(step: &'static str, opens: Option<u64>) -> PlantedPointer {
        PlantedPointer { step, opens }
    }
}

// The state of Ann's account, its trees planted as given; a helper, since each case is several rows in three scopes.
fn state(planted: &[Planted]) -> Json {
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let zeros = "0".repeat(64);
    let alive = format!(
        r#""life": ["alive", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 100, "ru": 100"#
    );
    let dead = format!(
        r#""life": ["dead", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 100, "ru": 100"#
    );
    let tree_id = |id: u64| format!("t_{id:016x}");

    let mut scopes = vec![format!(
        r#""acct:A/roadmap": {{"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {{}}, "digest": "{zeros}"}}"#
    )];
    let mut rows = Vec::new();
    let mut records = Vec::new();
    for tree in planted {
        let id = tree_id(tree.id);
        let (state, life, dead_at) = match tree.alive {
            true => ("alive", &alive, ""),
            false => ("dead", &dead, r#", "deadAt": 1700"#),
        };

        let parent = match (tree.alive, tree.parent) {
            (true, Some(seat)) => {
                format!(
                    r#", "f": {{"parent": [{{"tree": "{}", "step": "{}"}}, "{stamp}"]}}"#,
                    tree_id(seat.holder),
                    seat.step
                )
            }
            (true, None) | (false, _) => String::new(),
        };
        records.push(format!(r#"{{"t": "tree", "id": "{id}", {life}{parent}}}"#));

        let alive_steps = tree.steps.iter().filter(|step| step.alive).count();
        scopes.push(format!(
            r#""tree:{id}": {{"kind": "tree", "owner": "A", "state": "{state}", "seq": 1, "counters": {{"node": {alive_steps}}},
                "digest": "{zeros}", "governedBy": "acct:A/roadmap#tree#{id}"{dead_at}}},
              "acct:A/overlay/{id}": {{"kind": "overlay", "owner": "A", "state": "{state}", "seq": 1, "counters": {{}},
                "digest": "{zeros}", "governedBy": "tree:{id}"{dead_at}}}"#
        ));

        let mut scope_rows = Vec::new();
        if let Some(title) = tree.title {
            scope_rows.push(format!(
                r#"{{"t": "meta", "id": "meta", "f": {{"title": ["{title}", "{stamp}"], "reach": ["public", "{stamp}"]}}, "seq": 1, "rc": 100, "ru": 100}}"#
            ));
        }
        for (ordinal, step) in tree.steps.iter().enumerate() {
            let step_life = match step.alive {
                true => &alive,
                false => &dead,
            };
            let branch = match step.branch {
                Some(subtree) => format!(r#", "branch": ["{}", "{stamp}"]"#, tree_id(subtree)),
                None => String::new(),
            };
            let label = step.id;
            scope_rows.push(format!(
                r#"{{"t": "node", "id": "{label}", {step_life}, "f": {{"label": ["{label}", "{stamp}"], "ord": ["a{ordinal}", "{stamp}"]{branch}}}}}"#
            ));
        }
        rows.push(format!(r#""tree:{id}": [{}]"#, scope_rows.join(", ")));

        let mut overlay_rows = Vec::new();
        for step in &tree.marks {
            overlay_rows.push(format!(
                r#"{{"t": "progress", "id": "{step}", "f": {{"mark": [{{"status": "complete", "outOfOrder": false}}, "{stamp}"]}}, "seq": 1, "rc": 100, "ru": 100}}"#
            ));
        }
        for pointer in &tree.pointers {
            let step = pointer.step;
            let pointer = match pointer.opens {
                Some(opens) => format!(
                    r#"{{"t": "pointer", "id": "{step}", "life": ["alive", "{stamp}"], "seq": 1, "rc": 100, "ru": 100, "f": {{"opens": ["{}", "{stamp}"]}}}}"#,
                    tree_id(opens)
                ),
                None => format!(
                    r#"{{"t": "pointer", "id": "{step}", "life": ["dead", "{stamp}"], "seq": 1, "rc": 100, "ru": 100}}"#
                ),
            };
            overlay_rows.push(pointer);
        }
        rows.push(format!(
            r#""acct:A/overlay/{id}": [{}]"#,
            overlay_rows.join(", ")
        ));
    }
    rows.push(format!(r#""acct:A/roadmap": [{}]"#, records.join(", ")));

    let state = format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 3000, "counter": 0}}, "accounts": {{"A": {{"name": "Ann"}}}},
            "scopes": {{{}}}, "rows": {{{}}}}}"#,
        scopes.join(", "),
        rows.join(", ")
    );
    Json::parse(state.as_bytes()).unwrap()
}

// The refresh of each tree, `Shown` and `Counted`, and the `edited_at` it lists, as one loader's account decides them.
async fn refreshed(
    planted: &[Planted],
    codec: &Arc<RecordCodec>,
    binding: &RoadmapBinding,
) -> Refreshed {
    let store = ServerState::<KeptSection>::seeded(&state(planted), Arc::clone(binding.registry()))
        .unwrap()
        .into_store();
    let ann = AccountId::new("A").unwrap();
    let absent = planted.len() as u64 + 1;

    let mut refreshed = Refreshed {
        from_neighbourhood: Vec::new(),
        from_account: Vec::new(),
    };
    for tree in (1..=absent).map(TreeId::derived) {
        for staleness in [Staleness::Shown, Staleness::Counted] {
            let refresh =
                ListingRefresh::new(tree, RefreshState::Stale(staleness), Version::new(1));
            let reach = refresh.reach();

            let mut read = store.read().await.unwrap();
            let around =
                StoredNeighbourhood::find(codec, &mut read, &ann, tree, reach).await.unwrap();
            let whole =
                StoredAccount::find(codec, &mut read, &ann, AccountRead::Roadmaps).await.unwrap();

            let edited_at = around.edited_at();
            let batch = refresh.refresh(around.account(), 0, edited_at);
            refreshed.from_neighbourhood.push((tree, staleness, edited_at, batch));

            let edited_at = whole.edited_at(tree);
            let batch = refresh.refresh(whole.account(), 0, edited_at);
            refreshed.from_account.push((tree, staleness, edited_at, batch));
        }
    }

    refreshed
}

// Each refresh as each loader decides it: the tree, its staleness, the `edited_at` it lists and the batch it writes.
struct Refreshed {
    from_neighbourhood: Vec<(TreeId, Staleness, OwnScopeEditedAt, VersionedBatch)>,
    from_account: Vec<(TreeId, Staleness, OwnScopeEditedAt, VersionedBatch)>,
}

impl Refreshed {
    // The roots a `Counted` refresh of the tree marks stale, as its neighbourhood decides them.
    fn marked(&self, tree: u64) -> Vec<String> {
        let (_, _, _, batch) = self
            .from_neighbourhood
            .iter()
            .find(|(refreshed, staleness, _, _)| {
                *refreshed == TreeId::derived(tree) && *staleness == Staleness::Counted
            })
            .unwrap();

        batch.batch().stale().keys().map(|root| root.text()).collect()
    }
}

#[tokio::test]
async fn a_refresh_from_its_neighbourhood_writes_the_batch_the_whole_account_writes() {
    let planted = [
        Planted {
            id: 1,
            alive: true,
            parent: None,
            title: Some("Big plan"),
            steps: vec![
                PlantedStep::new("a", true, Some(2)),
                PlantedStep::new("b", true, None),
                PlantedStep::new("c", true, None),
                PlantedStep::new("h", false, Some(8)),
            ],
            marks: vec!["b"],
            pointers: vec![],
        },
        Planted {
            id: 2,
            alive: true,
            parent: Some(Seat::new(1, "a")),
            title: None,
            steps: vec![PlantedStep::new("s", true, None)],
            marks: vec!["s"],
            pointers: vec![],
        },
        Planted {
            id: 3,
            alive: true,
            parent: None,
            title: Some("Other plan"),
            steps: vec![
                PlantedStep::new("d", true, None),
                PlantedStep::new("e", true, None),
                PlantedStep::new("f", true, None),
            ],
            marks: vec![],
            pointers: vec![
                PlantedPointer::new("d", Some(1)),
                PlantedPointer::new("e", None),
            ],
        },
        Planted {
            id: 4,
            alive: true,
            parent: None,
            title: Some("Outer plan"),
            steps: vec![
                PlantedStep::new("g", true, Some(5)),
                PlantedStep::new("i", true, None),
                PlantedStep::new("j", true, None),
            ],
            marks: vec!["i"],
            pointers: vec![],
        },
        Planted {
            id: 5,
            alive: true,
            parent: Some(Seat::new(4, "g")),
            title: None,
            steps: vec![PlantedStep::new("k", true, None)],
            marks: vec![],
            pointers: vec![PlantedPointer::new("k", Some(3))],
        },
        Planted {
            id: 6,
            alive: false,
            parent: None,
            title: Some("Gone plan"),
            steps: vec![PlantedStep::new("l", true, None)],
            marks: vec![],
            pointers: vec![PlantedPointer::new("l", Some(1))],
        },
        Planted {
            id: 7,
            alive: true,
            parent: None,
            title: Some("Lone plan"),
            steps: vec![PlantedStep::new("x", true, None)],
            marks: vec![],
            pointers: vec![],
        },
        Planted {
            id: 8,
            alive: true,
            parent: Some(Seat::new(1, "h")),
            title: None,
            steps: vec![PlantedStep::new("m", true, None)],
            marks: vec!["m"],
            pointers: vec![],
        },
        Planted {
            id: 9,
            alive: true,
            parent: None,
            title: Some("Watching plan"),
            steps: vec![
                PlantedStep::new("n", true, None),
                PlantedStep::new("o", true, None),
                PlantedStep::new("p", true, None),
            ],
            marks: vec![],
            pointers: vec![PlantedPointer::new("n", Some(8))],
        },
        Planted {
            id: 10,
            alive: true,
            parent: None,
            title: Some("Loop one"),
            steps: vec![
                PlantedStep::new("q", true, None),
                PlantedStep::new("r", true, None),
                PlantedStep::new("w", true, None),
            ],
            marks: vec!["r"],
            pointers: vec![PlantedPointer::new("q", Some(11))],
        },
        Planted {
            id: 11,
            alive: true,
            parent: None,
            title: Some("Loop two"),
            steps: vec![
                PlantedStep::new("u", true, None),
                PlantedStep::new("v", true, None),
                PlantedStep::new("y", true, None),
            ],
            marks: vec![],
            pointers: vec![PlantedPointer::new("u", Some(10))],
        },
        Planted {
            id: 12,
            alive: true,
            parent: None,
            title: Some("Far plan"),
            steps: vec![
                PlantedStep::new("z", true, None),
                PlantedStep::new("z2", true, None),
                PlantedStep::new("z3", true, None),
            ],
            marks: vec![],
            pointers: vec![PlantedPointer::new("z", Some(2))],
        },
        Planted {
            id: 13,
            alive: true,
            parent: Some(Seat::new(12, "z2")),
            title: None,
            steps: vec![PlantedStep::new("t", true, None)],
            marks: vec![],
            pointers: vec![],
        },
        Planted {
            id: 14,
            alive: true,
            parent: None,
            title: Some("Seat watcher"),
            steps: vec![
                PlantedStep::new("w1", true, None),
                PlantedStep::new("w2", true, None),
            ],
            marks: vec![],
            pointers: vec![PlantedPointer::new("w1", Some(13))],
        },
        Planted {
            id: 15,
            alive: true,
            parent: Some(Seat::new(4, "g")),
            title: None,
            steps: vec![PlantedStep::new("g2", true, None)],
            marks: vec!["g2"],
            pointers: vec![],
        },
        Planted {
            id: 16,
            alive: true,
            parent: None,
            title: Some("Second seat watcher"),
            steps: vec![
                PlantedStep::new("v1", true, None),
                PlantedStep::new("v2", true, None),
            ],
            marks: vec![],
            pointers: vec![PlantedPointer::new("v1", Some(15))],
        },
        Planted {
            id: 17,
            alive: true,
            parent: None,
            title: Some("Branch elsewhere"),
            steps: vec![
                PlantedStep::new("bb", true, Some(7)),
                PlantedStep::new("bc", true, None),
            ],
            marks: vec![],
            pointers: vec![PlantedPointer::new("bb", Some(18))],
        },
        Planted {
            id: 18,
            alive: true,
            parent: None,
            title: Some("Pointed past"),
            steps: vec![PlantedStep::new("pp", true, None)],
            marks: vec!["pp"],
            pointers: vec![],
        },
    ];
    let binding = RoadmapBinding::new().unwrap();

    let refreshed = refreshed(&planted, binding.codec(), &binding).await;

    assert_eq!(refreshed.from_neighbourhood, refreshed.from_account);
    assert_eq!(
        refreshed.marked(1),
        [
            "t_0000000000000003",
            "t_0000000000000004",
            "t_0000000000000009",
            "t_000000000000000c",
            "t_000000000000000e",
            "t_0000000000000010"
        ]
    );
    assert_eq!(refreshed.marked(10), ["t_000000000000000b"]);
    assert_eq!(refreshed.marked(12), ["t_000000000000000e"]);
    assert_eq!(refreshed.marked(4), ["t_0000000000000010"]);
    assert_eq!(refreshed.marked(18), ["t_0000000000000011"]);
}

// How a generated account bends the seats its writers keep: not at all, or one of three ways a copied history may.
#[derive(Clone, Copy, Debug)]
enum Shape {
    Lawful,
    SeatWithoutBranch,
    TwoSeatedAtOneStep,
    BranchToAnotherSeat,
}

#[derive(Clone, Debug)]
struct StepChoice {
    alive: bool,
    marked: bool,
    opens: Option<(Index, bool)>,
}

// A tree's seat is a free step of an earlier tree, both picked by index; its title is none, blank or "Big plan".
#[derive(Clone, Debug)]
struct TreeChoice {
    steps: Vec<StepChoice>,
    seat: Option<(Index, Index)>,
    title: u8,
    dies: bool,
}

// Ann's account as the choices plant it: seated as her writers seat trees, a dying tree's subtrees dead with it, bent.
fn planted_account(
    trees: &[TreeChoice],
    shape: Shape,
    first: Index,
    second: Index,
) -> Vec<Planted> {
    let labels = ["a", "b", "c", "d"];
    let count = trees.len();

    let mut planted: Vec<Planted> = Vec::new();
    for (index, tree) in trees.iter().enumerate() {
        let id = index as u64 + 1;

        let mut parent = None;
        if let Some((holder, step)) = tree.seat.filter(|_| !planted.is_empty()) {
            let holder_index = holder.index(planted.len());
            let holder = &mut planted[holder_index];
            let free: Vec<usize> =
                (0..holder.steps.len()).filter(|&at| holder.steps[at].branch.is_none()).collect();
            if !free.is_empty() {
                let at = free[step.index(free.len())];
                holder.steps[at].branch = Some(id);
                parent = Some(Seat::new(holder.id, holder.steps[at].id));
            }
        }

        let title = match tree.title {
            0 => None,
            1 => Some(" "),
            _ => Some("Big plan"),
        };
        let labelled = || tree.steps.iter().enumerate().map(|(at, step)| (labels[at], step));
        planted.push(Planted {
            id,
            alive: true,
            parent,
            title,
            steps: labelled()
                .map(|(label, step)| PlantedStep::new(label, step.alive, None))
                .collect(),
            marks: labelled().filter(|(_, step)| step.marked).map(|(label, _)| label).collect(),
            pointers: labelled()
                .filter_map(|(label, step)| {
                    let (opens, alive) = step.opens?;
                    let opened = opens.index(count + 1) as u64 + 1;
                    Some(PlantedPointer::new(label, alive.then_some(opened)))
                })
                .collect(),
        });
    }

    for (index, tree) in trees.iter().enumerate() {
        if !tree.dies || !planted[index].alive {
            continue;
        }

        if let Some(seat) = planted[index].parent {
            let holder = &mut planted[seat.holder as usize - 1];
            for held in holder.steps.iter_mut().filter(|held| held.id == seat.step) {
                held.branch = None;
            }
        }

        let mut dying = vec![planted[index].id];
        while let Some(tree) = dying.pop() {
            planted[tree as usize - 1].alive = false;
            let under = planted.iter().filter(|child| {
                child.alive && child.parent.is_some_and(|seat| seat.holder == tree)
            });
            dying.extend(under.map(|child| child.id).collect::<Vec<u64>>());
        }
    }

    let alive: Vec<u64> = planted.iter().filter(|tree| tree.alive).map(|tree| tree.id).collect();
    let seated: Vec<u64> =
        alive.iter().copied().filter(|&id| planted[id as usize - 1].parent.is_some()).collect();
    match shape {
        Shape::Lawful => {}
        Shape::SeatWithoutBranch => {
            let Some(&chosen) = seated.get(first.index(seated.len().max(1))) else {
                return planted;
            };
            let Some(seat) = planted[chosen as usize - 1].parent else {
                unreachable!("a seated tree has a parent");
            };
            let holder_steps = &mut planted[seat.holder as usize - 1].steps;
            for held in holder_steps.iter_mut().filter(|held| held.id == seat.step) {
                held.branch = None;
            }
        }
        Shape::TwoSeatedAtOneStep => {
            let roots: Vec<u64> = alive
                .iter()
                .copied()
                .filter(|&id| planted[id as usize - 1].parent.is_none())
                .collect();
            let (Some(&chosen), Some(&moved)) = (
                seated.get(first.index(seated.len().max(1))),
                roots.get(second.index(roots.len().max(1))),
            ) else {
                return planted;
            };
            let place = planted[chosen as usize - 1].parent;

            let mut above = place.map(|seat| seat.holder);
            let mut under_moved = false;
            while let Some(tree) = above {
                under_moved |= tree == moved;
                above = planted[tree as usize - 1]
                    .parent
                    .map(|seat| seat.holder)
                    .filter(|_| !under_moved);
            }
            if !under_moved {
                planted[moved as usize - 1].parent = place;
            }
        }
        Shape::BranchToAnotherSeat => {
            let holder = alive[first.index(alive.len())];
            let elsewhere = alive[second.index(alive.len())];
            let holder_steps = &mut planted[holder as usize - 1].steps;
            let Some(at) = (0..holder_steps.len()).find(|&at| holder_steps[at].branch.is_none())
            else {
                return planted;
            };
            let label = holder_steps[at].id;
            holder_steps[at].branch = Some(elsewhere);

            let pointers = &mut planted[holder as usize - 1].pointers;
            pointers.retain(|pointer| pointer.step != label);
            pointers.push(PlantedPointer::new(
                label,
                Some(elsewhere % count as u64 + 1),
            ));
        }
    }

    planted
}

// Ann's accounts as proptest generates them, every tree refreshed from each loader, the batches compared whole.
#[test]
fn a_refresh_from_its_neighbourhood_writes_the_batch_the_whole_account_writes_for_any_account() {
    let step = (
        prop::bool::weighted(0.8),
        prop::bool::weighted(0.45),
        prop::option::weighted(0.35, (any::<Index>(), prop::bool::weighted(0.85))),
    )
        .prop_map(|(alive, marked, opens)| StepChoice {
            alive,
            marked,
            opens,
        });
    let tree = (
        prop::collection::vec(step, 1..=4),
        prop::option::weighted(0.55, (any::<Index>(), any::<Index>())),
        0..10u8,
        prop::bool::weighted(0.12),
    )
        .prop_map(|(steps, seat, title, dies)| TreeChoice {
            steps,
            seat,
            title,
            dies,
        });
    let shape = prop_oneof![
        Just(Shape::Lawful),
        Just(Shape::SeatWithoutBranch),
        Just(Shape::TwoSeatedAtOneStep),
        Just(Shape::BranchToAnotherSeat),
    ];
    let account = (
        prop::collection::vec(tree, 2..=10),
        shape,
        any::<Index>(),
        any::<Index>(),
    );
    let binding = RoadmapBinding::new().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    let mut runner = TestRunner::deterministic();

    let outcome = runner.run(&account, |(trees, shape, first, second)| {
        let planted = planted_account(&trees, shape, first, second);

        let refreshed = runtime.block_on(refreshed(&planted, binding.codec(), &binding));

        prop_assert_eq!(refreshed.from_neighbourhood, refreshed.from_account);
        Ok(())
    });

    outcome.unwrap();
}
