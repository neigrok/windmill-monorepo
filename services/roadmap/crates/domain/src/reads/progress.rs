use crate::account::{Account, OpeningKind};
use crate::ids::{StepId, TreeId};
use crate::records::{Branch, Mark, Pointer, Step};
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
        let stamped_mark =
            mark.is_some_and(|mark| mark.is_complete() && mark.stamp().minted().is_some());

        let opening = match account.followed_opening(roadmap.tree(), step.id()) {
            Some(opening) if !stamped_mark => opening,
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

#[cfg(test)]
mod tests {
    use crate::ids::{AccountId, FracKey};
    use crate::records::{MarkStatus, Meta, Tree};
    use crate::time::{RecordStamp, Stamp};

    use super::*;

    #[test]
    fn a_mark_made_at_the_epoch_dates_by_when_it_was_recorded() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let big_task = StepId::new("big task").unwrap();
        let small_task = StepId::new("small task").unwrap();

        let steps = vec![
            Step::new(big_task.clone(), RecordStamp::Unstamped, FracKey::new("a0")),
            Step::new(
                small_task.clone(),
                RecordStamp::Unstamped,
                FracKey::new("a1"),
            ),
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

        let home_steps = vec![Step::new(
            open_goal.clone(),
            RecordStamp::Unstamped,
            FracKey::new("a0"),
        )];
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

        let goal_steps = vec![Step::new(
            big_task.clone(),
            RecordStamp::Unstamped,
            FracKey::new("a0"),
        )];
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
}
