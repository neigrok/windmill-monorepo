use std::collections::BTreeMap;

use crate::account::{Account, Counts, Opening, OpeningKind, OpeningStatus};
use crate::ids::{StepId, TreeId};
use crate::reads::reader::Reader;
use crate::records::{Branch, Mark, MarkStatus, Pointer, Step};
use crate::roadmap::Roadmap;
use crate::time::{DatedStamp, EpochMillis, RecordStamp};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DatedStep<'a> {
    step: &'a StepId,
    at: Option<EpochMillis>,
}

impl<'a> DatedStep<'a> {
    pub fn new(account: &Account, roadmap: &Roadmap, step: &'a Step) -> DatedStep<'a> {
        let mark = roadmap.mark(step.id());
        let marked_at = mark.and_then(Mark::at);
        // A mark that a person made dates its step, and so does each of a read elsewhere that says how far the roadmap is.
        let is_dated_by_mark = |opening: &Opening| {
            mark.filter(|mark| mark.is_complete()).is_some_and(|mark| {
                mark.stamp().minted().is_some() || account.is_told(opening.tree())
            })
        };

        let opening = match account.followed_opening(roadmap.tree(), step.id()) {
            Some(opening) if !is_dated_by_mark(opening) => opening,
            Some(_) | None => {
                return DatedStep {
                    step: step.id(),
                    at: marked_at,
                };
            }
        };

        let set_at = match opening.kind() {
            OpeningKind::Subtree => step.branch().map(Branch::set_at),
            OpeningKind::Pointer => roadmap.pointer(step.id()).map(Pointer::set_at),
        };
        let opened_at = set_at
            .and_then(RecordStamp::minted)
            .map(|stamp| DatedStamp::new(stamp.clone(), Some(stamp.epoch_millis())));
        let latest = DatedStamp::latest(account.latest_mark(opening.tree()).cloned(), opened_at);

        DatedStep {
            step: step.id(),
            at: latest.and_then(|latest| latest.at()),
        }
    }

    pub fn step(self) -> &'a StepId {
        self.step
    }

    pub fn at(self) -> Option<EpochMillis> {
        self.at
    }
}

pub struct Progress<'a> {
    completed: Vec<DatedStep<'a>>,
}

impl<'a> Progress<'a> {
    pub fn new(account: &'a Account, tree: TreeId) -> Option<Progress<'a>> {
        if !account.standing(tree).stands() {
            return None;
        }
        let roadmap = account.roadmap(tree)?;

        let completed = account
            .completed_steps(tree)
            .into_iter()
            .map(|step| DatedStep::new(account, roadmap, step))
            .collect();

        Some(Progress { completed })
    }

    pub fn completed(&self) -> &[DatedStep<'a>] {
        &self.completed
    }
}

// A loaded subtree's step, the roadmap it opens and how far that roadmap is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtreeCounts {
    step: StepId,
    tree: TreeId,
    counts: Counts,
}

impl SubtreeCounts {
    pub fn new(step: StepId, tree: TreeId, counts: Counts) -> SubtreeCounts {
        SubtreeCounts { step, tree, counts }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }
}

// A roadmap's marks as its reader is shown them, as C++ EngineReadModels shows them, and each loaded subtree's counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownProgress {
    marks: Vec<Mark>,
    subtrees: Vec<SubtreeCounts>,
}

impl ShownProgress {
    // None where the reader may not read the tree, or it does not stand.
    pub fn new(account: &Account, tree: TreeId, reader: &Reader) -> Option<ShownProgress> {
        let roadmap = reader.readable_roadmap(account, tree).ok()?;
        let progress = Progress::new(account, tree)?;

        let subtrees = account
            .openings(tree)
            .into_iter()
            .filter(|opening| opening.kind() == OpeningKind::Subtree)
            .filter(|opening| opening.status() == OpeningStatus::Loaded)
            .filter_map(|opening| {
                let counts = account.counts(opening.tree())?;
                Some(SubtreeCounts::new(
                    opening.step().clone(),
                    opening.tree(),
                    counts,
                ))
            })
            .collect();

        if reader.owns(account.owner()) {
            let marks = roadmap.marks().into_iter().cloned().collect();
            return Some(ShownProgress { marks, subtrees });
        }

        let mut shown: BTreeMap<&StepId, Mark> = roadmap
            .marks()
            .into_iter()
            .filter(|mark| account.followed_opening(tree, mark.step()).is_none())
            .map(|mark| (mark.step(), mark.clone()))
            .collect();
        for dated in progress.completed() {
            if account.followed_opening(tree, dated.step()).is_none() {
                continue;
            }

            let own_complete = roadmap.mark(dated.step()).filter(|mark| mark.is_complete());
            let stamp = own_complete.map_or(RecordStamp::Unstamped, |mark| mark.stamp().clone());
            let complete = Mark::new(dated.step().clone(), MarkStatus::Complete, stamp);
            let complete = match dated.at() {
                Some(at) => complete.with_recorded_at(at),
                None => complete,
            };
            shown.insert(dated.step(), complete);
        }

        Some(ShownProgress {
            marks: shown.into_values().collect(),
            subtrees,
        })
    }

    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    pub fn subtrees(&self) -> &[SubtreeCounts] {
        &self.subtrees
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::{AccountId, FracKey};
    use crate::records::{MarkStatus, Meta, Parent, Tree, Visibility};
    use crate::time::{RecordStamp, Stamp};

    use super::*;

    #[test]
    fn a_mark_made_at_the_epoch_dates_by_when_it_was_recorded() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let big_task = StepId::new("big task").unwrap();
        let small_task = StepId::new("small task").unwrap();

        let steps = vec![
            Step::new(big_task.clone(), RecordStamp::Unstamped).with_ord(FracKey::new("a0")),
            Step::new(small_task.clone(), RecordStamp::Unstamped).with_ord(FracKey::new("a1")),
        ];
        let marks = vec![
            Mark::new(
                big_task,
                MarkStatus::Complete,
                RecordStamp::Minted(Stamp::new(1000, 0, "john")),
            )
            .with_device_at(EpochMillis::new(0))
            .with_recorded_at(EpochMillis::new(7000)),
            Mark::new(
                small_task,
                MarkStatus::Complete,
                RecordStamp::Minted(Stamp::new(2000, 0, "john")),
            )
            .with_device_at(EpochMillis::new(5000))
            .with_recorded_at(EpochMillis::new(9000)),
        ];
        let meta = Meta::new("Home".to_owned());
        let roadmap = Roadmap::new(home, Some(meta), steps, vec![], vec![], marks, vec![]).unwrap();

        let account = Account::new(
            AccountId::new("John Doe"),
            vec![Tree::new(home, None)],
            vec![roadmap],
        )
        .unwrap();

        let progress = Progress::new(&account, home).unwrap();

        let dates: Vec<(&str, Option<u64>)> = progress
            .completed()
            .iter()
            .map(|dated| (dated.step().as_str(), dated.at().map(EpochMillis::millis)))
            .collect();
        assert_eq!(
            dates,
            [("big task", Some(7000)), ("small task", Some(5000))]
        );
    }

    #[test]
    fn a_pointer_set_at_the_opened_roadmap_s_latest_mark_dates_by_that_mark() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let goal = TreeId::new("t_0000000000000002").unwrap();
        let open_goal = StepId::new("open goal").unwrap();
        let big_task = StepId::new("big task").unwrap();
        let latest = RecordStamp::Minted(Stamp::new(40000, 0, "john"));

        let home_steps =
            vec![Step::new(open_goal.clone(), RecordStamp::Unstamped).with_ord(FracKey::new("a0"))];
        let home_pointers = vec![Pointer::new(open_goal, goal, latest.clone())];
        let home_meta = Meta::new("Home".to_owned());
        let home_roadmap = Roadmap::new(
            home,
            Some(home_meta),
            home_steps,
            vec![],
            vec![],
            vec![],
            home_pointers,
        )
        .unwrap();

        let goal_steps =
            vec![Step::new(big_task.clone(), RecordStamp::Unstamped).with_ord(FracKey::new("a0"))];
        let goal_marks = vec![
            Mark::new(big_task, MarkStatus::Complete, latest)
                .with_device_at(EpochMillis::new(50000)),
        ];
        let goal_meta = Meta::new("Goal".to_owned());
        let goal_roadmap = Roadmap::new(
            goal,
            Some(goal_meta),
            goal_steps,
            vec![],
            vec![],
            goal_marks,
            vec![],
        )
        .unwrap();

        let account = Account::new(
            AccountId::new("John Doe"),
            vec![Tree::new(home, None), Tree::new(goal, None)],
            vec![home_roadmap, goal_roadmap],
        )
        .unwrap();

        let progress = Progress::new(&account, home).unwrap();

        let dates: Vec<(&str, Option<u64>)> = progress
            .completed()
            .iter()
            .map(|dated| (dated.step().as_str(), dated.at().map(EpochMillis::millis)))
            .collect();
        assert_eq!(dates, [("open goal", Some(50000))]);
    }

    #[test]
    fn a_reader_is_shown_a_subtree_step_complete_where_its_roadmap_is_and_the_owner_his_own_marks()
    {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let goal = TreeId::new("t_0000000000000002").unwrap();
        let big_task = StepId::new("big task").unwrap();
        let open_goal = StepId::new("open goal").unwrap();
        let small_task = StepId::new("small task").unwrap();

        let home_steps = vec![
            Step::new(big_task.clone(), RecordStamp::Unstamped).with_ord(FracKey::new("a0")),
            Step::new(open_goal.clone(), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a1"))
                .with_branch(Some(Branch::new(goal, RecordStamp::Unstamped))),
        ];
        let home_marks = vec![
            Mark::new(
                big_task,
                MarkStatus::Complete,
                RecordStamp::Minted(Stamp::new(1000, 0, "john")),
            )
            .with_recorded_at(EpochMillis::new(1000)),
            Mark::new(
                open_goal.clone(),
                MarkStatus::Unmarked,
                RecordStamp::Minted(Stamp::new(2000, 0, "john")),
            )
            .with_recorded_at(EpochMillis::new(2000)),
        ];
        let home_meta = Meta::new("Home".to_owned()).with_reach(Visibility::Public);
        let home_roadmap = Roadmap::new(
            home,
            Some(home_meta),
            home_steps,
            vec![],
            vec![],
            home_marks,
            vec![],
        )
        .unwrap();

        let goal_steps = vec![
            Step::new(small_task.clone(), RecordStamp::Unstamped).with_ord(FracKey::new("a0")),
        ];
        let goal_marks = vec![
            Mark::new(
                small_task,
                MarkStatus::Complete,
                RecordStamp::Minted(Stamp::new(3000, 0, "john")),
            )
            .with_recorded_at(EpochMillis::new(3000)),
        ];
        let goal_roadmap = Roadmap::new(
            goal,
            Some(Meta::new("Goal".to_owned())),
            goal_steps,
            vec![],
            vec![],
            goal_marks,
            vec![],
        )
        .unwrap();

        let john = AccountId::new("John Doe");
        let account = Account::new(
            john.clone(),
            vec![
                Tree::new(home, None),
                Tree::new(goal, Some(Parent::new(home, open_goal))),
            ],
            vec![home_roadmap, goal_roadmap],
        )
        .unwrap();

        let shown = |reader: Reader| {
            let progress = ShownProgress::new(&account, home, &reader).unwrap();
            let marks: Vec<(String, MarkStatus, String, Option<u64>)> = progress
                .marks()
                .iter()
                .map(|mark| {
                    (
                        mark.step().as_str().to_owned(),
                        mark.status(),
                        mark.stamp().text(),
                        mark.recorded_at().map(EpochMillis::millis),
                    )
                })
                .collect();
            let subtrees: Vec<(String, TreeId, usize, usize)> = progress
                .subtrees()
                .iter()
                .map(|subtree| {
                    (
                        subtree.step().as_str().to_owned(),
                        subtree.tree(),
                        subtree.counts().done(),
                        subtree.counts().total(),
                    )
                })
                .collect();
            (marks, subtrees)
        };

        let (owners_marks, owners_subtrees) = shown(Reader::Account(john));
        let (readers_marks, readers_subtrees) = shown(Reader::Anonymous);

        assert_eq!(
            owners_marks,
            [
                (
                    "big task".to_owned(),
                    MarkStatus::Complete,
                    "1000:0:john".to_owned(),
                    Some(1000)
                ),
                (
                    "open goal".to_owned(),
                    MarkStatus::Unmarked,
                    "2000:0:john".to_owned(),
                    Some(2000)
                ),
            ]
        );
        assert_eq!(
            readers_marks,
            [
                (
                    "big task".to_owned(),
                    MarkStatus::Complete,
                    "1000:0:john".to_owned(),
                    Some(1000)
                ),
                (
                    "open goal".to_owned(),
                    MarkStatus::Complete,
                    "0:0:".to_owned(),
                    Some(3000)
                ),
            ]
        );
        assert_eq!(owners_subtrees, [("open goal".to_owned(), goal, 1, 1)]);
        assert_eq!(readers_subtrees, owners_subtrees);
    }

    #[test]
    fn a_private_roadmap_shows_a_stranger_no_progress() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let roadmap = Roadmap::new(
            home,
            Some(Meta::new("Home".to_owned())),
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        )
        .unwrap();
        let account = Account::new(
            AccountId::new("John Doe"),
            vec![Tree::new(home, None)],
            vec![roadmap],
        )
        .unwrap();

        let stranger = Reader::Account(AccountId::new("Jane Doe"));

        assert_eq!(ShownProgress::new(&account, home, &stranger), None);
        assert_eq!(ShownProgress::new(&account, home, &Reader::Anonymous), None);
    }
}
