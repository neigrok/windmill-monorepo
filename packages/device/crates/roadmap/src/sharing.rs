use product_roadmap::account::{Account, Standing};
use product_roadmap::ids::TreeId;
use product_roadmap::records::{Meta, Visibility};

// Who can see a roadmap. That is said of the one at the top, and holds for each that its steps own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadmapSharing {
    is_at_top: bool,
    is_public: bool,
    is_heard: bool,
    has_subtrees: bool,
}

impl RoadmapSharing {
    // None of a roadmap that does not stand, or whose top was not read.
    pub fn new(account: &Account, tree: TreeId) -> Option<RoadmapSharing> {
        let Standing::Stands { root, .. } = account.standing(tree) else {
            return None;
        };
        let meta = account.roadmap(root)?.meta();
        let chosen = meta.map_or(Visibility::Private, Meta::visibility);
        let heard = meta.map_or(Visibility::Private, Meta::reach);

        Some(RoadmapSharing {
            is_at_top: root == tree,
            is_public: chosen == Visibility::Public,
            is_heard: chosen == heard,
            has_subtrees: account.branch(root).len() > 1,
        })
    }

    // Whether it is said of this roadmap itself, and not of one that it stands under.
    pub fn is_at_top(self) -> bool {
        self.is_at_top
    }

    // Whether everybody who has its link is to see it, or its owner alone.
    pub fn is_public(self) -> bool {
        self.is_public
    }

    // Whether the account was heard to hold that too. Until then the link does what it did before.
    pub fn is_heard(self) -> bool {
        self.is_heard
    }

    pub fn has_subtrees(self) -> bool {
        self.has_subtrees
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::ids::{AccountId, FracKey, StepId};
    use product_roadmap::records::{Branch, Parent, Step, Tree};
    use product_roadmap::roadmap::Roadmap;
    use product_roadmap::time::RecordStamp;

    use super::*;

    #[test]
    fn a_roadmap_is_seen_as_the_one_at_the_top_is_and_its_link_opens_once_the_account_holds_that() {
        let top = TreeId::new("t_0000000000000001").unwrap();
        let owned = TreeId::new("t_0000000000000002").unwrap();
        let alone = TreeId::new("t_0000000000000003").unwrap();
        let step = StepId::new("Big task").unwrap();
        let sharing = |meta: Meta, reach: Visibility| {
            let opener = Step::new(step.clone(), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a0"))
                .with_branch(Some(Branch::new(owned, RecordStamp::Unstamped)));
            // What the account says of the one below stands behind what the person chose above.
            let below = Meta::new("Small roadmap".to_owned()).with_reach(reach);
            let roadmap = |tree: TreeId, meta: Meta, steps: Vec<Step>| {
                Roadmap::new(tree, Some(meta), steps, vec![], vec![], vec![], vec![]).unwrap()
            };
            let roadmaps = vec![
                roadmap(top, meta.clone(), vec![opener]),
                roadmap(owned, below, vec![]),
                roadmap(alone, meta, vec![]),
            ];
            let trees = vec![
                Tree::new(top, None),
                Tree::new(owned, Some(Parent::new(top, step.clone()))),
                Tree::new(alone, None),
            ];
            let account = Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap();

            [top, owned, alone].map(|tree| {
                let sharing = RoadmapSharing::new(&account, tree).unwrap();
                assert_eq!(sharing.is_at_top(), tree != owned);
                (
                    sharing.is_public(),
                    sharing.is_heard(),
                    sharing.has_subtrees(),
                )
            })
        };
        let private = Meta::new("Big roadmap".to_owned());
        let public = private.clone().with_visibility(Visibility::Public);

        assert_eq!(
            sharing(private.clone(), Visibility::Private),
            [
                (false, true, true),
                (false, true, true),
                (false, true, false)
            ]
        );
        assert_eq!(
            sharing(public.clone(), Visibility::Private),
            [
                (true, false, true),
                (true, false, true),
                (true, false, false)
            ]
        );
        assert_eq!(
            sharing(public.with_reach(Visibility::Public), Visibility::Public),
            [(true, true, true), (true, true, true), (true, true, false)]
        );
        assert_eq!(
            sharing(private.with_reach(Visibility::Public), Visibility::Public),
            [
                (false, false, true),
                (false, false, true),
                (false, false, false)
            ]
        );
    }
}
