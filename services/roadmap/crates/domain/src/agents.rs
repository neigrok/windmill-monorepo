use std::collections::{BTreeMap, BTreeSet};

use crate::account::{Account, Standing};
use crate::folders::Folder;
use crate::ids::{FolderId, TreeId};
use crate::reads::graph::{FollowGraph, StepState};
use crate::reads::legend::Legend;
use crate::reads::summaries::TreeDates;
use crate::records::{Kind, Parent};
use crate::time::EpochMillis;
use crate::values::NameKey;

// What an agent serves: the kinds of these names, in the roadmaps of one folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServedKinds {
    folder: FolderId,
    names: BTreeSet<NameKey>,
}

impl ServedKinds {
    // A blank name is no kind's, so it serves none.
    pub fn new(folder: FolderId, names: &[&str]) -> ServedKinds {
        let names =
            names.iter().map(|name| NameKey::new(name)).filter(|name| !name.is_blank()).collect();

        ServedKinds { folder, names }
    }

    pub fn folder(&self) -> FolderId {
        self.folder
    }

    // By the kind's label and never by its id, which can say anything.
    pub fn includes(&self, kind: &Kind) -> bool {
        self.names.contains(&NameKey::new(kind.label()))
    }
}

// What a step is to an agent, the first of these that holds, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStanding {
    Gone,
    Complete,
    Split,
    OtherKind,
    Locked,
    Workable,
}

// An account's steps as agents are told of them. Each standing roadmap is read once, for every step and agent asked of.
pub struct StepStandings<'a> {
    account: &'a Account,
    roadmaps: BTreeMap<TreeId, (FollowGraph<'a>, Legend<'a>)>,
}

impl<'a> StepStandings<'a> {
    pub fn new(account: &'a Account) -> StepStandings<'a> {
        let roadmaps = account
            .roadmaps()
            .into_iter()
            .filter(|roadmap| account.standing(roadmap.tree()).stands())
            .map(|roadmap| {
                let completed = account.completed_steps(roadmap.tree());
                let graph = FollowGraph::new(roadmap, &completed);
                (roadmap.tree(), (graph, Legend::new(roadmap)))
            })
            .collect();

        StepStandings { account, roadmaps }
    }

    pub fn standing(&self, served: &ServedKinds, place: &Parent) -> StepStanding {
        let Some((graph, legend)) = self.roadmaps.get(&place.tree()) else {
            return StepStanding::Gone;
        };
        let Some(state) = graph.state(place.step()) else {
            return StepStanding::Gone;
        };

        let filed_in = self.account.folder(place.tree()).map(Folder::id);
        let served_folder = self.account.folders().read_as(served.folder()).map(Folder::id);
        if served_folder.is_none() || filed_in != served_folder {
            return StepStanding::Gone;
        }

        if state == StepState::Complete {
            return StepStanding::Complete;
        }

        let opens = self.account.opening(place.tree(), place.step()).is_some();
        let holds_a_subtree = !self.account.branches().owned_by(place).is_empty();
        if opens || holds_a_subtree {
            return StepStanding::Split;
        }

        let kind = graph.roadmap().step(place.step()).and_then(|step| legend.owner(step.color()));
        if !kind.is_some_and(|kind| served.includes(kind)) {
            return StepStanding::OtherKind;
        }

        let shut_above = self.account.path(place.tree()).into_iter().any(|above| {
            let above_graph = self.roadmaps.get(&above.tree()).map(|(graph, _)| graph);
            above_graph.and_then(|graph| graph.state(above.step())) != Some(StepState::Available)
        });
        if state == StepState::Locked || shut_above {
            return StepStanding::Locked;
        }

        StepStanding::Workable
    }

    // The steps an agent could start on now, its folder's roadmaps the oldest first. The store dates every tree.
    pub fn workable(
        &self,
        served: &ServedKinds,
        dates: &BTreeMap<TreeId, TreeDates>,
    ) -> Vec<Parent> {
        let mut roots: Vec<(EpochMillis, TreeId)> = dates
            .iter()
            .filter(|&(&tree, _)| match self.account.standing(tree) {
                Standing::Stands { depth, .. } => depth == 0,
                Standing::Hidden | Standing::Unknown => false,
            })
            .map(|(&tree, dates)| (dates.created_at(), tree))
            .collect();
        roots.sort();

        roots.into_iter().flat_map(|(_, root)| self.workable_in(served, root)).collect()
    }

    // One roadmap's, in authored order, with a subtree's steps in place of the step that holds it.
    fn workable_in(&self, served: &ServedKinds, tree: TreeId) -> Vec<Parent> {
        let Some((graph, _)) = self.roadmaps.get(&tree) else {
            return Vec::new();
        };

        let mut workable = Vec::new();
        for step in graph.steps() {
            let place = Parent::new(tree, step.id().clone());
            match self.standing(served, &place) {
                StepStanding::Workable => workable.push(place),
                StepStanding::Split => {
                    for subtree in self.account.branches().owned_by(&place) {
                        workable.extend(self.workable_in(served, subtree));
                    }
                }
                StepStanding::Gone
                | StepStanding::Complete
                | StepStanding::OtherKind
                | StepStanding::Locked => {}
            }
        }

        workable
    }
}

#[cfg(test)]
mod tests {
    use crate::folders::{FolderName, Folders};
    use crate::ids::{AccountId, FracKey, KindId, StepId};
    use crate::records::{Branch, Edge, Hue, Mark, MarkStatus, Meta, Pointer, Step, Tree};
    use crate::roadmap::Roadmap;
    use crate::time::{RecordStamp, Stamp};

    use super::*;

    fn tree_id(number: u64) -> TreeId {
        TreeId::new(&format!("t_{number:016}")).unwrap()
    }

    fn folder_id(number: u64) -> FolderId {
        FolderId::new(&format!("f_{number:016}")).unwrap()
    }

    fn folder(number: u64, name: &str) -> Folder {
        let born = RecordStamp::Minted(Stamp::new(1000 * number, 0, "r_aaaaaaaaaaaa"));

        Folder::new(folder_id(number), born, FolderName::new(name))
    }

    fn step_id(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    fn place(tree: u64, step: &str) -> Parent {
        Parent::new(tree_id(tree), step_id(step))
    }

    fn step(id: &str) -> Step {
        Step::new(step_id(id), RecordStamp::Unstamped).with_color(Hue::Gold)
    }

    fn holder(id: &str, subtree: u64) -> Step {
        let branch = Branch::new(tree_id(subtree), RecordStamp::Unstamped);

        step(id).with_branch(Some(branch))
    }

    fn developer() -> Kind {
        Kind::new(KindId::new("build").unwrap(), RecordStamp::Unstamped)
            .with_hue(Hue::Gold)
            .with_label("Developer".to_owned())
    }

    fn roadmap(
        tree: u64,
        steps: Vec<Step>,
        edges: Vec<Edge>,
        marks: Vec<Mark>,
        pointers: Vec<Pointer>,
    ) -> Roadmap {
        let meta = Some(Meta::new(format!("Roadmap {tree}")));

        Roadmap::new(
            tree_id(tree),
            meta,
            steps,
            edges,
            vec![developer()],
            marks,
            pointers,
        )
        .unwrap()
    }

    fn account(trees: Vec<Tree>, roadmaps: Vec<Roadmap>, folders: Vec<Folder>) -> Account {
        Account::new(AccountId::new("John Doe"), trees, roadmaps)
            .unwrap()
            .with_folders(Folders::new(folders).unwrap())
    }

    fn dates(created: &[(u64, u64)]) -> BTreeMap<TreeId, TreeDates> {
        created
            .iter()
            .map(|&(tree, created_at)| {
                let created_at = EpochMillis::new(created_at);
                (tree_id(tree), TreeDates::new(created_at, created_at))
            })
            .collect()
    }

    #[test]
    fn a_step_is_left_out_that_waits_or_waits_above_opens_a_roadmap_or_is_of_another_kind() {
        let kind = |id: &str, hue: Hue, label: &str| {
            Kind::new(KindId::new(id).unwrap(), RecordStamp::Unstamped)
                .with_hue(hue)
                .with_label(label.to_owned())
        };
        let kinds = vec![
            kind("backend", Hue::Gold, "\tDEVELOPER "),
            kind("developer", Hue::Brick, "Owner"),
            kind("blank", Hue::Sky, " "),
            kind("second-gold", Hue::Gold, "Owner"),
        ];
        let steps = vec![
            step("big-task"),
            step("small-task"),
            step("done-task"),
            step("deleted-task").with_present(false),
            step("owner-task").with_color(Hue::Brick),
            step("waiting-owner-task").with_color(Hue::Brick),
            step("blank-kind-task").with_color(Hue::Sky),
            step("no-kind-task").with_color(Hue::Plum),
            step("pointing-task"),
            step("dangling-task"),
            holder("open-group", 2),
            holder("locked-group", 3),
        ];
        let edges = vec![
            Edge::new(step_id("big-task"), step_id("small-task")),
            Edge::new(step_id("big-task"), step_id("locked-group")),
            Edge::new(step_id("big-task"), step_id("waiting-owner-task")),
        ];
        let marks = vec![Mark::new(
            step_id("done-task"),
            MarkStatus::Complete,
            RecordStamp::Unstamped,
        )];
        let pointers = vec![
            Pointer::new(step_id("pointing-task"), tree_id(5), RecordStamp::Unstamped),
            Pointer::new(step_id("dangling-task"), tree_id(7), RecordStamp::Unstamped),
        ];
        let meta = Some(Meta::new("Original roadmap".to_owned()));
        let roadmaps = vec![
            Roadmap::new(tree_id(1), meta, steps, edges, kinds, marks, pointers).unwrap(),
            roadmap(
                2,
                vec![step("inner-task"), holder("inner-locked-group", 8)],
                vec![Edge::new(
                    step_id("inner-task"),
                    step_id("inner-locked-group"),
                )],
                vec![],
                vec![],
            ),
            roadmap(8, vec![step("far-task")], vec![], vec![], vec![]),
            roadmap(3, vec![holder("inner-group", 4)], vec![], vec![], vec![]),
            roadmap(4, vec![step("deep-task")], vec![], vec![], vec![]),
            roadmap(5, vec![step("unfiled-task")], vec![], vec![], vec![]),
            roadmap(6, vec![step("other-folder-task")], vec![], vec![], vec![]),
        ];
        let trees = vec![
            Tree::new(tree_id(1), None).with_folder(Some(folder_id(1))),
            Tree::new(tree_id(2), Some(place(1, "open-group"))),
            Tree::new(tree_id(3), Some(place(1, "locked-group"))),
            Tree::new(tree_id(4), Some(place(3, "inner-group"))),
            Tree::new(tree_id(5), None),
            Tree::new(tree_id(6), None).with_folder(Some(folder_id(2))),
            Tree::new(tree_id(7), None).with_present(false),
            Tree::new(tree_id(8), Some(place(2, "inner-locked-group"))),
        ];
        let account = account(
            trees,
            roadmaps,
            vec![folder(1, "Work"), folder(2, "Reading")],
        );
        let served = ServedKinds::new(folder_id(1), &["developer", "Designer", ""]);
        let standings = StepStandings::new(&account);

        let stood = [
            (1, "big-task"),
            (1, "small-task"),
            (1, "done-task"),
            (1, "deleted-task"),
            (1, "unknown-task"),
            (1, "owner-task"),
            (1, "waiting-owner-task"),
            (1, "blank-kind-task"),
            (1, "no-kind-task"),
            (1, "pointing-task"),
            (1, "dangling-task"),
            (1, "open-group"),
            (1, "locked-group"),
            (2, "inner-task"),
            (3, "inner-group"),
            (4, "deep-task"),
            (8, "far-task"),
            (5, "unfiled-task"),
            (6, "other-folder-task"),
            (7, "big-task"),
        ]
        .map(|(tree, step)| (step, standings.standing(&served, &place(tree, step))));
        let all_dates = dates(&[
            (1, 1000),
            (2, 1000),
            (3, 1000),
            (4, 1000),
            (5, 1000),
            (6, 1000),
            (7, 1000),
        ]);
        let workable = standings.workable(&served, &all_dates);

        assert_eq!(
            stood,
            [
                ("big-task", StepStanding::Workable),
                ("small-task", StepStanding::Locked),
                ("done-task", StepStanding::Complete),
                ("deleted-task", StepStanding::Gone),
                ("unknown-task", StepStanding::Gone),
                ("owner-task", StepStanding::OtherKind),
                ("waiting-owner-task", StepStanding::OtherKind),
                ("blank-kind-task", StepStanding::OtherKind),
                ("no-kind-task", StepStanding::OtherKind),
                ("pointing-task", StepStanding::Split),
                ("dangling-task", StepStanding::Split),
                ("open-group", StepStanding::Split),
                ("locked-group", StepStanding::Split),
                ("inner-task", StepStanding::Workable),
                ("inner-group", StepStanding::Split),
                ("deep-task", StepStanding::Locked),
                ("far-task", StepStanding::Locked),
                ("unfiled-task", StepStanding::Gone),
                ("other-folder-task", StepStanding::Gone),
                ("big-task", StepStanding::Gone),
            ]
        );
        assert_eq!(workable, [place(1, "big-task"), place(2, "inner-task")]);
    }

    #[test]
    fn the_oldest_roadmap_comes_first_and_a_subtrees_steps_stand_in_the_place_of_its_holder() {
        let at = |step: Step, ord: &str| step.with_ord(FracKey::new(ord));
        let roadmaps = vec![
            roadmap(1, vec![step("younger-task")], vec![], vec![], vec![]),
            roadmap(2, vec![step("twin-task")], vec![], vec![], vec![]),
            roadmap(
                8,
                vec![
                    at(step("a-last"), "a2"),
                    at(holder("b-group", 3), "a1"),
                    at(step("c-first"), "a0"),
                ],
                vec![],
                vec![],
                vec![],
            ),
            roadmap(
                3,
                vec![at(step("d-inner"), "a1"), at(step("e-inner"), "a0")],
                vec![],
                vec![],
                vec![],
            ),
        ];
        let filed = |tree: u64| Tree::new(tree_id(tree), None).with_folder(Some(folder_id(1)));
        let trees = vec![
            filed(1),
            filed(2),
            filed(8),
            Tree::new(tree_id(3), Some(place(8, "b-group"))),
        ];
        let account = account(trees, roadmaps, vec![folder(1, "Work")]);
        let served = ServedKinds::new(folder_id(1), &["Developer"]);
        let edited_last = TreeDates::new(EpochMillis::new(1000), EpochMillis::new(9000));
        let mut dates = dates(&[(1, 2000), (2, 2000), (3, 500)]);
        dates.insert(tree_id(8), edited_last);

        let workable = StepStandings::new(&account).workable(&served, &dates);

        assert_eq!(
            workable,
            [
                place(8, "c-first"),
                place(3, "e-inner"),
                place(3, "d-inner"),
                place(8, "a-last"),
                place(1, "younger-task"),
                place(2, "twin-task"),
            ]
        );
    }

    #[test]
    fn folders_of_one_name_are_served_as_one_and_a_deleted_folder_serves_nothing() {
        let filed = |tree: u64, folder: u64| {
            Tree::new(tree_id(tree), None).with_folder(Some(folder_id(folder)))
        };
        let roadmaps = [1, 2, 3]
            .map(|tree| roadmap(tree, vec![step("big-task")], vec![], vec![], vec![]))
            .into();
        let folders = vec![
            folder(1, "Work"),
            folder(2, " work"),
            folder(3, "Reading").with_present(false),
        ];
        let account = account(
            vec![filed(1, 1), filed(2, 2), filed(3, 3)],
            roadmaps,
            folders,
        );
        let standings = StepStandings::new(&account);
        let dates = dates(&[(1, 1000), (2, 2000), (3, 3000)]);

        let workable = [1, 2, 3].map(|folder| {
            let served = ServedKinds::new(folder_id(folder), &["Developer"]);
            standings.workable(&served, &dates)
        });

        let both = vec![place(1, "big-task"), place(2, "big-task")];
        assert_eq!(workable, [both.clone(), both, vec![]]);
    }

    #[test]
    fn a_locked_pointer_shuts_nothing_and_a_subtree_hangs_from_its_seat_whatever_the_branch_names()
    {
        let complete =
            |step: &str| Mark::new(step_id(step), MarkStatus::Complete, RecordStamp::Unstamped);
        let roadmaps = vec![
            roadmap(
                1,
                vec![
                    step("big-task"),
                    step("locked-pointer"),
                    step("seat"),
                    step("done-seat"),
                ],
                vec![Edge::new(step_id("big-task"), step_id("locked-pointer"))],
                vec![complete("done-seat")],
                vec![Pointer::new(
                    step_id("locked-pointer"),
                    tree_id(2),
                    RecordStamp::Unstamped,
                )],
            ),
            roadmap(2, vec![step("pointed-task")], vec![], vec![], vec![]),
            roadmap(3, vec![step("seated-task")], vec![], vec![], vec![]),
            roadmap(4, vec![step("left-task")], vec![], vec![], vec![]),
        ];
        let trees = vec![
            Tree::new(tree_id(1), None).with_folder(Some(folder_id(1))),
            Tree::new(tree_id(2), None).with_folder(Some(folder_id(1))),
            Tree::new(tree_id(3), Some(place(1, "seat"))),
            Tree::new(tree_id(4), Some(place(1, "done-seat"))),
        ];
        let account = account(trees, roadmaps, vec![folder(1, "Work")]);
        let served = ServedKinds::new(folder_id(1), &["Developer"]);
        let standings = StepStandings::new(&account);

        let stood = [(1, "seat"), (1, "done-seat"), (4, "left-task")]
            .map(|(tree, step)| standings.standing(&served, &place(tree, step)));
        let workable = standings.workable(&served, &dates(&[(1, 1000), (2, 2000)]));

        assert_eq!(
            stood,
            [
                StepStanding::Split,
                StepStanding::Complete,
                StepStanding::Locked
            ]
        );
        assert_eq!(
            workable,
            [
                place(1, "big-task"),
                place(3, "seated-task"),
                place(2, "pointed-task")
            ]
        );
    }
}
