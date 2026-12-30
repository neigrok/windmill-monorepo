use crate::account::Account;
use crate::batch::{Batch, VersionedBatch};
use crate::errors::RefreshError;
use crate::gallery::{Exhibit, OwnScopeEditedAt};
use crate::ids::TreeId;
use crate::reads::neighbourhood::Reach;
use crate::time::EpochMillis;

// The version a refresh was stored at: the store moves it at every write, and a write names the one it loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(u64);

impl Version {
    pub fn new(value: u64) -> Version {
        Version(value)
    }

    pub fn value(self) -> u64 {
        self.0
    }
}

// Why a listing is stale: `Counted` if the counts its openers read may have moved, `Shown` if only its own did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Staleness {
    Shown,
    Counted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshState {
    Stale(Staleness),
    Claimed {
        staleness: Staleness,
        until: EpochMillis,
    },
    Fresh,
}

impl RefreshState {
    pub fn staleness(self) -> Option<Staleness> {
        match self {
            RefreshState::Stale(staleness) | RefreshState::Claimed { staleness, .. } => {
                Some(staleness)
            }
            RefreshState::Fresh => None,
        }
    }
}

// The worker's unit of work: one tree's listing, stale, claimed for a lease or fresh, at the version last written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListingRefresh {
    tree: TreeId,
    state: RefreshState,
    version: Version,
}

impl ListingRefresh {
    pub const LEASE_MILLIS: u64 = 60_000;

    pub fn new(tree: TreeId, state: RefreshState, version: Version) -> ListingRefresh {
        ListingRefresh {
            tree,
            state,
            version,
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn state(&self) -> RefreshState {
        self.state
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn is_fresh(&self) -> bool {
        self.state == RefreshState::Fresh
    }

    // How far around its tree it reads: a `Counted` one marks the roots its counts reach, a `Shown` one only its tree.
    pub fn reach(&self) -> Reach {
        match self.state.staleness() {
            Some(Staleness::Counted) => Reach::CountingRoots,
            Some(Staleness::Shown) | None => Reach::Tree,
        }
    }

    // Held for one worker until the lease ends; a claim whose lease has ended is taken over.
    pub fn claim(self, now: EpochMillis) -> Result<ListingRefresh, RefreshError> {
        let staleness = match self.state {
            RefreshState::Stale(staleness) => staleness,
            RefreshState::Claimed { staleness, until } if until <= now => staleness,
            RefreshState::Claimed { until, .. } => {
                return Err(RefreshError::Held {
                    tree: self.tree,
                    until,
                });
            }
            RefreshState::Fresh => return Err(RefreshError::Fresh { tree: self.tree }),
        };

        let until = EpochMillis::new(now.millis() + ListingRefresh::LEASE_MILLIS);
        let state = RefreshState::Claimed { staleness, until };

        Ok(ListingRefresh { state, ..self })
    }

    // The listing written or deleted and the refresh fresh; a `Counted` one marks every root its counts reach.
    pub fn refresh(
        self,
        account: &Account,
        forks: usize,
        edited_at: OwnScopeEditedAt,
    ) -> VersionedBatch {
        let mut batch = Batch::new();

        match Exhibit::new(account, self.tree, forks, edited_at) {
            Exhibit::Listed(listing) => batch.put_listing(listing),
            Exhibit::Unlisted(_) => batch.remove_listing(self.tree),
        }

        match self.reach() {
            Reach::Tree => {}
            Reach::CountingRoots => {
                let other_roots =
                    account.roots_counting(self.tree).into_iter().filter(|root| *root != self.tree);
                for root in other_roots {
                    batch.mark_stale(root, Staleness::Shown);
                }
            }
        }

        let fresh = ListingRefresh {
            state: RefreshState::Fresh,
            ..self
        };
        let mut saved = VersionedBatch::new(batch);
        saved.save_refresh(fresh);

        saved
    }

    // The listing and this refresh of a tree the store holds no head of deleted; its other rows are its purge's.
    pub fn forget(self) -> VersionedBatch {
        let mut batch = Batch::new();
        batch.remove_listing(self.tree);

        let mut saved = VersionedBatch::new(batch);
        saved.forget_refresh(self);

        saved
    }

    // The listing deleted and the refresh fresh, for a tree whose owner is erased while its scope stands.
    pub fn unlist(self) -> VersionedBatch {
        let mut batch = Batch::new();
        batch.remove_listing(self.tree);

        let fresh = ListingRefresh {
            state: RefreshState::Fresh,
            ..self
        };
        let mut saved = VersionedBatch::new(batch);
        saved.save_refresh(fresh);

        saved
    }
}

#[cfg(test)]
mod tests {
    use crate::account::Counts;
    use crate::gallery::{Cover, Listing, Ranking};
    use crate::ids::{AccountId, FracKey, StepId};
    use crate::records::{
        Branch, Hue, Mark, MarkStatus, Meta, Parent, Pointer, Step, Tree, Visibility,
    };
    use crate::roadmap::Roadmap;
    use crate::time::RecordStamp;

    use super::*;

    fn id(number: u64) -> TreeId {
        TreeId::new(&format!("t_{number:016x}")).unwrap()
    }

    fn step(id: &str) -> Step {
        Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new(id))
            .with_color(Hue::Sky)
    }

    fn holding(id: &str, subtree: TreeId) -> Step {
        step(id).with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped)))
    }

    fn done(id: &str) -> Mark {
        Mark::new(
            StepId::new(id).unwrap(),
            MarkStatus::Complete,
            RecordStamp::Unstamped,
        )
    }

    fn opens(step: &str, tree: TreeId) -> Pointer {
        Pointer::new(StepId::new(step).unwrap(), tree, RecordStamp::Unstamped)
    }

    fn roadmap(
        tree: TreeId,
        title: &str,
        steps: Vec<Step>,
        marks: Vec<Mark>,
        pointers: Vec<Pointer>,
    ) -> Roadmap {
        let meta = Meta::new(title.to_owned()).with_reach(Visibility::Public);
        Roadmap::new(tree, Some(meta), steps, vec![], vec![], marks, pointers).unwrap()
    }

    fn listed_done(account: &Account, tree: TreeId) -> usize {
        let edited_at = OwnScopeEditedAt::new(EpochMillis::new(1000));
        match Exhibit::new(account, tree, 0, edited_at) {
            Exhibit::Listed(listing) => listing.cover().counts().done(),
            Exhibit::Unlisted(reason) => panic!("{reason:?}"),
        }
    }

    fn counted_marks(account: &Account, tree: TreeId) -> Vec<(TreeId, Staleness)> {
        let edited_at = OwnScopeEditedAt::new(EpochMillis::new(1000));
        let refresh = ListingRefresh::new(
            tree,
            RefreshState::Stale(Staleness::Counted),
            Version::new(1),
        );
        let saved = refresh.refresh(account, 0, edited_at);
        saved.batch().stale().iter().map(|(tree, staleness)| (*tree, *staleness)).collect()
    }

    #[test]
    fn a_claim_holds_a_stale_refresh_for_its_lease_and_takes_over_one_whose_lease_ended() {
        let stale = ListingRefresh::new(
            id(1),
            RefreshState::Stale(Staleness::Counted),
            Version::new(7),
        );

        let claimed = stale.claim(EpochMillis::new(1000)).unwrap();
        let held = claimed.claim(EpochMillis::new(60_999));
        let taken_over = claimed.claim(EpochMillis::new(61_000));
        let fresh = ListingRefresh::new(id(1), RefreshState::Fresh, Version::new(8))
            .claim(EpochMillis::new(1000));

        let claimed_until = |until: u64| RefreshState::Claimed {
            staleness: Staleness::Counted,
            until: EpochMillis::new(until),
        };
        assert_eq!(
            claimed,
            ListingRefresh::new(id(1), claimed_until(61_000), Version::new(7))
        );
        assert_eq!(
            held,
            Err(RefreshError::Held {
                tree: id(1),
                until: EpochMillis::new(61_000),
            })
        );
        assert_eq!(
            taken_over,
            Ok(ListingRefresh::new(
                id(1),
                claimed_until(121_000),
                Version::new(7)
            ))
        );
        assert_eq!(fresh, Err(RefreshError::Fresh { tree: id(1) }));
    }

    #[test]
    fn a_counted_refresh_marks_the_root_of_every_roadmap_that_opens_it_and_a_shown_one_marks_none()
    {
        let holder = id(1);
        let subtree = id(2);
        let pointing = id(3);
        let unrelated = id(4);
        let trees = vec![
            Tree::new(holder, None),
            Tree::new(
                subtree,
                Some(Parent::new(holder, StepId::new("Alpha").unwrap())),
            ),
            Tree::new(pointing, None),
            Tree::new(unrelated, None),
        ];
        let roadmaps = vec![
            roadmap(
                holder,
                "Big plan",
                vec![holding("Alpha", subtree), step("Bravo"), step("Charlie")],
                vec![],
                vec![],
            ),
            roadmap(subtree, "", vec![step("Small task")], vec![], vec![]),
            roadmap(
                pointing,
                "Other plan",
                vec![step("Delta")],
                vec![],
                vec![opens("Delta", holder)],
            ),
            roadmap(unrelated, "Lone plan", vec![step("Echo")], vec![], vec![]),
        ];
        let account = Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap();
        let edited_at = OwnScopeEditedAt::new(EpochMillis::new(1000));

        let claimed = RefreshState::Claimed {
            staleness: Staleness::Counted,
            until: EpochMillis::new(61_000),
        };
        let counted =
            ListingRefresh::new(subtree, claimed, Version::new(3)).refresh(&account, 0, edited_at);
        let shown = ListingRefresh::new(
            holder,
            RefreshState::Stale(Staleness::Shown),
            Version::new(4),
        )
        .refresh(&account, 2, edited_at);

        let mut subtree_batch = Batch::new();
        subtree_batch.remove_listing(subtree);
        subtree_batch.mark_stale(holder, Staleness::Shown);
        subtree_batch.mark_stale(pointing, Staleness::Shown);
        let mut subtree_saved = VersionedBatch::new(subtree_batch);
        subtree_saved.save_refresh(ListingRefresh::new(
            subtree,
            RefreshState::Fresh,
            Version::new(3),
        ));
        assert_eq!(counted, subtree_saved);

        let mut holder_batch = Batch::new();
        holder_batch.put_listing(Listing::new(
            holder,
            AccountId::new("John Doe"),
            Cover::new("Big plan".to_owned(), Counts::new(0, 3), Some(Hue::Sky)),
            Ranking::new(2, EpochMillis::new(1000)),
            None,
            Visibility::Public,
        ));
        let mut holder_saved = VersionedBatch::new(holder_batch);
        holder_saved.save_refresh(ListingRefresh::new(
            holder,
            RefreshState::Fresh,
            Version::new(4),
        ));
        assert_eq!(shown, holder_saved);
    }

    #[test]
    fn a_mark_two_openings_down_marks_the_outer_root_through_one_counted_refresh() {
        let outer = id(1);
        let middle = id(2);
        let inner = id(3);
        let trees = vec![
            Tree::new(outer, None),
            Tree::new(middle, None),
            Tree::new(
                inner,
                Some(Parent::new(middle, StepId::new("Delta").unwrap())),
            ),
        ];
        let account = |inner_marks: Vec<Mark>| {
            let roadmaps = vec![
                roadmap(
                    outer,
                    "Big plan",
                    vec![step("Alpha"), step("Bravo"), step("Charlie")],
                    vec![],
                    vec![opens("Alpha", middle)],
                ),
                roadmap(
                    middle,
                    "Middle plan",
                    vec![holding("Delta", inner), step("Echo"), step("Foxtrot")],
                    vec![done("Echo"), done("Foxtrot")],
                    vec![],
                ),
                roadmap(inner, "", vec![step("Small task")], inner_marks, vec![]),
            ];
            Account::new(AccountId::new("John Doe"), trees.clone(), roadmaps).unwrap()
        };

        let before = account(vec![]);
        let after = account(vec![done("Small task")]);

        assert_eq!(
            counted_marks(&after, inner),
            [(outer, Staleness::Shown), (middle, Staleness::Shown)]
        );
        assert_eq!(counted_marks(&after, middle), [(outer, Staleness::Shown)]);
        assert_eq!(
            [listed_done(&before, outer), listed_done(&after, outer)],
            [0, 1]
        );
    }

    #[test]
    fn a_holder_step_s_death_marks_the_roadmap_whose_pointer_opens_the_subtree_it_hid() {
        let holder = id(1);
        let subtree = id(2);
        let pointing = id(3);
        let trees = vec![
            Tree::new(holder, None),
            Tree::new(
                subtree,
                Some(Parent::new(holder, StepId::new("Alpha").unwrap())),
            ),
            Tree::new(pointing, None),
        ];
        let account = |holder_steps: Vec<Step>| {
            let roadmaps = vec![
                roadmap(holder, "Big plan", holder_steps, vec![], vec![]),
                roadmap(
                    subtree,
                    "",
                    vec![step("Small task")],
                    vec![done("Small task")],
                    vec![],
                ),
                roadmap(
                    pointing,
                    "Other plan",
                    vec![step("Delta"), step("Echo"), step("Foxtrot")],
                    vec![],
                    vec![opens("Delta", subtree)],
                ),
            ];
            Account::new(AccountId::new("John Doe"), trees.clone(), roadmaps).unwrap()
        };

        let before = account(vec![
            holding("Alpha", subtree),
            step("Bravo"),
            step("Charlie"),
        ]);
        let after = account(vec![step("Bravo"), step("Charlie")]);

        assert_eq!(
            [
                listed_done(&before, pointing),
                listed_done(&after, pointing)
            ],
            [1, 0]
        );
        assert_eq!(
            counted_marks(&after, holder),
            [(pointing, Staleness::Shown)]
        );
        assert_eq!(
            counted_marks(&after, subtree),
            [(pointing, Staleness::Shown)]
        );
    }
}
