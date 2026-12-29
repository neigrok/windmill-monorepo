use product_roadmap::account::{Account, Counts, Opening, OpeningKind, OpeningStatus};
use product_roadmap::ids::TreeId;
use product_roadmap::records::Tree;

use crate::roadmap_names::RoadmapNames;

// The roadmap a step opens, and how far it is done where the phone has read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedRoadmap {
    tree: TreeId,
    kind: OpeningKind,
    status: OpeningStatus,
    title: Option<String>,
    home: Option<String>,
    has_namesake: bool,
    counts: Option<Counts>,
    loops_back: bool,
}

impl OpenedRoadmap {
    // What a step of a roadmap opens, as the account holds it. One the phone does not know may be in the part of the list still to come.
    pub fn new(
        account: &Account,
        names: &RoadmapNames,
        tree: TreeId,
        opening: &Opening,
        is_list_whole: bool,
    ) -> OpenedRoadmap {
        let opened = opening.tree();
        let (title, home) = match opening.kind() {
            OpeningKind::Pointer => {
                let parent = account.tree(opened).and_then(Tree::parent);
                let home = parent.and_then(|parent| account.title(parent.tree()));
                (account.title(opened), home)
            }
            OpeningKind::Subtree => (None, None),
        };

        let status = match opening.status() {
            OpeningStatus::Unknown if !is_list_whole => OpeningStatus::Unread,
            OpeningStatus::Loaded
            | OpeningStatus::Unread
            | OpeningStatus::Unknown
            | OpeningStatus::Dangling => opening.status(),
        };

        OpenedRoadmap {
            tree: opened,
            kind: opening.kind(),
            status,
            title: title.map(str::to_owned),
            home: home.map(str::to_owned),
            has_namesake: title.is_some_and(|title| names.is_shared(title)),
            counts: account.counts(opened),
            loops_back: account.shares_a_loop(tree, opened) && !account.is_complete(opened),
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    // Whether it was made under the step, stands in its roadmap and goes with it.
    pub fn is_owned(&self) -> bool {
        match self.kind {
            OpeningKind::Subtree => true,
            OpeningKind::Pointer => false,
        }
    }

    pub fn status(&self) -> OpeningStatus {
        self.status
    }

    // None of one the step owns, which is named as the step is, and of one the phone has not read.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    // The title of the roadmap it stands in, where it belongs to a step elsewhere.
    pub fn home(&self) -> Option<&str> {
        self.home.as_deref()
    }

    // Another of the person's roadmaps goes by the same title, so its own says too little.
    pub fn has_namesake(&self) -> bool {
        self.has_namesake
    }

    pub fn counts(&self) -> Option<Counts> {
        self.counts
    }

    // It leads back to the roadmap the step stands in, so neither is ever done.
    pub fn loops_back(&self) -> bool {
        self.loops_back
    }
}
