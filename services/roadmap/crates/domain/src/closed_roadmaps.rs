use std::cmp::Reverse;
use std::collections::BTreeSet;

use crate::ids::{AccountId, TreeId};
use crate::reads::heading::Heading;
use crate::records::{Meta, Visibility};
use crate::time::EpochMillis;
use crate::values::PageAsk;

// A top-level roadmap closed over a report: with all under it, its owner's alone until it is opened again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosedRoadmap {
    root: TreeId,
    owner: AccountId,
    at: EpochMillis,
}

impl ClosedRoadmap {
    pub fn new(root: TreeId, owner: AccountId, at: EpochMillis) -> ClosedRoadmap {
        ClosedRoadmap { root, owner, at }
    }

    pub fn root(&self) -> TreeId {
        self.root
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn at(&self) -> EpochMillis {
        self.at
    }
}

// Which of the roots a decision reads are closed, and so how far each may be shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClosedRoots {
    roots: BTreeSet<TreeId>,
}

impl ClosedRoots {
    pub fn new(closed: &[ClosedRoadmap]) -> ClosedRoots {
        ClosedRoots {
            roots: closed.iter().map(ClosedRoadmap::root).collect(),
        }
    }

    pub fn contains(&self, root: TreeId) -> bool {
        self.roots.contains(&root)
    }

    // How far a root is shown: as its owner's visibility says, which a closing overrules and never writes.
    pub fn reach(&self, root: TreeId, meta: &Meta) -> Visibility {
        if self.contains(root) {
            return Visibility::Private;
        }

        meta.visibility()
    }
}

// How a reported roadmap stands, and the copies made of it that anybody may read; one its owner deleted has no owner.
pub struct ReportedRoadmap {
    root: TreeId,
    owner: Option<AccountId>,
    reach: Visibility,
    closed: Option<ClosedRoadmap>,
    copies: Vec<PublicCopy>,
    count: usize,
}

// A public copy of a roadmap, for whoever acts on a report to read and to close as well.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicCopy {
    tree: TreeId,
    owner: AccountId,
    born_at: Option<EpochMillis>,
}

impl ReportedRoadmap {
    // `copies` are the roadmaps forked from it, private ones among them; the newest of the public ones comes first.
    pub fn new(
        root: TreeId,
        heading: Option<&Heading>,
        closed: Option<ClosedRoadmap>,
        copies: &[Heading],
        asked: PageAsk,
    ) -> ReportedRoadmap {
        let public = copies.iter().filter(|copy| copy.reach() == Visibility::Public);
        let mut public: Vec<PublicCopy> = public
            .map(|copy| PublicCopy {
                tree: copy.tree(),
                owner: copy.owner().clone(),
                born_at: copy.born_at(),
            })
            .collect();
        public.sort_by_key(|copy| (Reverse(copy.born_at), copy.tree));
        let count = public.len();

        ReportedRoadmap {
            root,
            owner: heading.map(|heading| heading.owner().clone()),
            reach: heading.map_or(Visibility::Private, Heading::reach),
            closed,
            copies: asked.page(public),
            count,
        }
    }

    pub fn root(&self) -> TreeId {
        self.root
    }

    pub fn owner(&self) -> Option<&AccountId> {
        self.owner.as_ref()
    }

    pub fn reach(&self) -> Visibility {
        self.reach
    }

    pub fn closed_at(&self) -> Option<EpochMillis> {
        self.closed.as_ref().map(ClosedRoadmap::at)
    }

    pub fn copies(&self) -> &[PublicCopy] {
        &self.copies
    }

    pub fn count(&self) -> usize {
        self.count
    }
}

impl PublicCopy {
    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn born_at(&self) -> Option<EpochMillis> {
        self.born_at
    }
}

#[cfg(test)]
mod tests {
    use crate::records::Tree;
    use crate::time::{RecordStamp, Stamp};

    use super::*;

    #[test]
    fn a_reported_roadmap_tells_its_public_copies_the_newest_first_and_counts_them_past_its_page() {
        let heading = |owner: &str, tree: Tree, born: u64, reach: Visibility| {
            let born = RecordStamp::Minted(Stamp::new(born, 0, "srv"));
            let meta = Meta::new("Secret plan".to_owned()).with_reach(reach);
            Heading::new(AccountId::new(owner), tree.with_born(born), meta)
        };
        let id = TreeId::derived;
        let public = Visibility::Public;
        let private = Visibility::Private;
        let gone = Tree::new(id(5), None).with_present(false);
        let root = heading("John Doe", Tree::new(id(1), None), 1_000, private);
        let copies = [
            heading("Jane Doe", Tree::new(id(2), None), 3_000, public),
            heading("Bob Roe", Tree::new(id(3), None), 5_000, public),
            heading("Ann Poe", Tree::new(id(4), None), 6_000, private),
            heading("Tim Low", gone, 7_000, public),
        ];
        let told = |offset: Option<&str>, limit: Option<&str>| {
            let closed =
                ClosedRoadmap::new(id(1), AccountId::new("John Doe"), EpochMillis::new(9_000));
            let asked = PageAsk::new(offset, limit, "copies").unwrap();
            let reported = ReportedRoadmap::new(id(1), Some(&root), Some(closed), &copies, asked);
            let copies: Vec<(TreeId, String, u64)> = reported
                .copies()
                .iter()
                .map(|copy| {
                    let owner = copy.owner().as_str().to_owned();
                    (copy.tree(), owner, copy.born_at().unwrap().millis())
                })
                .collect();
            (copies, reported.count(), reported.closed_at())
        };

        let whole = told(None, None);
        let second = told(Some("1"), Some("1"));

        let bobs = (id(3), "Bob Roe".to_owned(), 5_000);
        let janes = (id(2), "Jane Doe".to_owned(), 3_000);
        let closed_at = Some(EpochMillis::new(9_000));
        assert_eq!(whole, (vec![bobs, janes.clone()], 2, closed_at));
        assert_eq!(second, (vec![janes], 2, closed_at));
    }
}
