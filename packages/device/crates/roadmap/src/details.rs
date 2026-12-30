use std::cmp::Reverse;

use product_roadmap::account::Account;
use product_roadmap::errors::Capacity;
use product_roadmap::folders::Folder;
use product_roadmap::ids::{FolderId, TreeId};
use product_roadmap::reads::guides::{Guide, GuideSource, Guides};
use product_roadmap::reads::legend::Legend;
use product_roadmap::records::{Hue, Meta};

use crate::open::LegendRow;

// A guide that a roadmap above this one has, which holds here too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuideAbove {
    title: String,
    text: String,
}

impl GuideAbove {
    pub fn new(guide: Guide<'_>) -> GuideAbove {
        GuideAbove {
            title: guide.title().to_owned(),
            text: guide.text().to_owned(),
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

// What a roadmap says of itself beside its steps: its guide, its kinds, and the folder it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadmapDetails {
    is_owned_by_step: bool,
    guide: String,
    guides_above: Vec<GuideAbove>,
    kinds: Vec<LegendRow>,
    next_hue: Option<Hue>,
    folders: Vec<Folder>,
    folder: Option<FolderId>,
}

impl RoadmapDetails {
    // None of a roadmap that was not read.
    pub fn new(account: &Account, tree: TreeId) -> Option<RoadmapDetails> {
        let roadmap = account.roadmap(tree)?;
        let guides = Guides::new(account, tree);
        let above = guides.farthest_first().iter().enumerate();
        let above = above.filter(|(_, guide)| guide.source() != GuideSource::Roadmap(tree));
        let mut above: Vec<(usize, &Guide<'_>)> = above.collect();
        above.sort_by_key(|&(place, guide)| match guide.source() {
            GuideSource::Folder(_) => (0, Reverse(place)),
            GuideSource::Roadmap(_) => (1, Reverse(place)),
        });

        let legend = Legend::new(roadmap);
        let kinds = legend.shown().into_iter();
        let kinds = kinds.map(|entry| LegendRow::new(entry, legend.owner(entry.hue())));
        let after = roadmap.present_kinds().len() + 1;
        let takes_kind = roadmap.refuse_growth(Capacity::Kinds, after).is_ok();

        let is_owned_by_step = account.tree(tree)?.parent().is_some();
        let folders = account.folders().listed().into_iter().cloned();
        let folders = if is_owned_by_step {
            Vec::new()
        } else {
            folders.collect()
        };
        let folder = account.folder(tree).map(Folder::id).filter(|_| !is_owned_by_step);

        Some(RoadmapDetails {
            is_owned_by_step,
            guide: roadmap.meta().map_or("", Meta::guide).to_owned(),
            guides_above: above.into_iter().map(|(_, &guide)| GuideAbove::new(guide)).collect(),
            kinds: kinds.collect(),
            next_hue: legend.free_hue().filter(|_| takes_kind),
            folders,
            folder,
        })
    }

    // Such a roadmap is named as its step is, and goes with it.
    pub fn is_owned_by_step(&self) -> bool {
        self.is_owned_by_step
    }

    pub fn guide(&self) -> &str {
        &self.guide
    }

    // The one of its folder first, which each roadmap there reads before all others, and then the nearest.
    pub fn guides_above(&self) -> &[GuideAbove] {
        &self.guides_above
    }

    // In the legend's order, and after them the hues that steps wear and no kind has claimed.
    pub fn kinds(&self) -> &[LegendRow] {
        &self.kinds
    }

    // What one more kind would wear, or none where there is no room for it.
    pub fn next_hue(&self) -> Option<Hue> {
        self.next_hue
    }

    // Those it can be moved to, by name. None where a step owns it: such a roadmap is wherever the one of its step is.
    pub fn folders(&self) -> &[Folder] {
        &self.folders
    }

    // The one it is read in, which of twins is the eldest.
    pub fn folder(&self) -> Option<FolderId> {
        self.folder
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::folders::{FolderName, Folders};
    use product_roadmap::ids::{AccountId, FracKey, KindId, StepId};
    use product_roadmap::records::{Branch, Kind, Parent, Step, Tree};
    use product_roadmap::roadmap::Roadmap;
    use product_roadmap::time::{RecordStamp, Stamp};

    use super::*;

    fn tree(id: usize) -> TreeId {
        TreeId::new(&format!("t_000000000000000{id}")).unwrap()
    }

    // Each roadmap is owned by a step of the one before it, and the first one is in the folder.
    fn details(account_of: Vec<Roadmap>, folder: Option<Folder>) -> Vec<RoadmapDetails> {
        let step = StepId::new("Big task").unwrap();
        let trees = (0..account_of.len()).map(|id| {
            let parent = id.checked_sub(1).map(|above| Parent::new(tree(above), step.clone()));
            let filed = folder.as_ref().map(Folder::id).filter(|_| parent.is_none());
            Tree::new(tree(id), parent).with_folder(filed)
        });
        let trees: Vec<Tree> = trees.collect();
        let ids: Vec<TreeId> = trees.iter().map(Tree::id).collect();
        let account = Account::new(AccountId::new("John Doe"), trees, account_of).unwrap();
        let account = account.with_folders(Folders::new(folder.into_iter().collect()).unwrap());

        ids.into_iter().map(|id| RoadmapDetails::new(&account, id).unwrap()).collect()
    }

    fn guided(id: usize, title: &str, guide: &str, owns: Option<usize>) -> Roadmap {
        let branch = owns.map(|owned| Branch::new(tree(owned), RecordStamp::Unstamped));
        let step = Step::new(StepId::new("Big task").unwrap(), RecordStamp::Unstamped)
            .with_label(format!("Step of {title}"))
            .with_ord(FracKey::new("a0"))
            .with_branch(branch);
        let meta = Meta::new(title.to_owned()).with_guide(guide.to_owned());

        Roadmap::new(
            tree(id),
            Some(meta),
            vec![step],
            vec![],
            vec![],
            vec![],
            vec![],
        )
        .unwrap()
    }

    #[test]
    fn the_guides_above_a_roadmap_begin_with_its_folders_and_the_nearest_and_its_own_is_apart() {
        let born = RecordStamp::Minted(Stamp::new(1, 0, "r_aaaaaaaaaaaa"));
        let folder = Folder::new(FolderId::derived(1), born, FolderName::new("Work"));
        let folder = folder.with_guide("The folder's.".to_owned());
        let roadmaps = vec![
            guided(0, "Original roadmap", "The farthest.", Some(1)),
            guided(1, "Second roadmap", "The nearest.", Some(2)),
            guided(2, "Third roadmap", "Its own.", None),
        ];
        let details = details(roadmaps, Some(folder));

        let [first, _, third] = &details[..] else {
            panic!("three roadmaps have details");
        };
        assert!(!first.is_owned_by_step());
        let above = first.guides_above().iter().map(GuideAbove::title);
        assert_eq!(above.collect::<Vec<_>>(), ["Work"]);
        assert!(third.is_owned_by_step());
        assert_eq!(third.guide(), "Its own.");
        let above = third.guides_above().iter().map(|guide| (guide.title(), guide.text()));
        assert_eq!(
            above.collect::<Vec<_>>(),
            [
                ("Work", "The folder's."),
                ("Step of Original roadmap", "The nearest."),
                ("Original roadmap", "The farthest."),
            ]
        );
    }

    #[test]
    fn a_roadmap_tells_the_folders_it_can_be_moved_to_unless_a_step_owns_it() {
        let folder = |digits: u64, name: &str| {
            let born = RecordStamp::Minted(Stamp::new(digits, 0, "r_aaaaaaaaaaaa"));
            Folder::new(FolderId::derived(digits), born, FolderName::new(name))
        };
        let folders = vec![folder(1, "Work"), folder(2, "work"), folder(3, "Reading")];

        let place = Parent::new(tree(0), StepId::new("Big task").unwrap());
        let trees = vec![
            Tree::new(tree(0), None).with_folder(Some(FolderId::derived(2))),
            Tree::new(tree(1), Some(place)),
        ];
        let roadmaps = vec![
            guided(0, "Original roadmap", "", Some(1)),
            guided(1, "Second roadmap", "", None),
        ];
        let account = Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap();
        let account = account.with_folders(Folders::new(folders).unwrap());

        let told = [0, 1].map(|id| {
            let details = RoadmapDetails::new(&account, tree(id)).unwrap();
            let names = details.folders().iter().map(|folder| folder.name().text().to_owned());
            (names.collect::<Vec<String>>(), details.folder())
        });
        let names = ["Reading", "Work"].map(String::from).to_vec();
        assert_eq!(
            told,
            [(names, Some(FolderId::derived(1))), (Vec::new(), None)]
        );
    }

    #[test]
    fn a_kind_goes_while_no_step_wears_it_and_a_full_roadmap_offers_no_other() {
        let kinds = |hues: &[Hue]| {
            let kinds = hues.iter().enumerate().map(|(place, &hue)| {
                let id = KindId::new(&format!("kind-{place}")).unwrap();
                Kind::new(id, RecordStamp::Unstamped)
                    .with_hue(hue)
                    .with_ord(FracKey::new(&format!("a{place}")))
            });
            let step = Step::new(StepId::new("Big task").unwrap(), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a0"))
                .with_color(Hue::Olive);
            let made = Roadmap::new(
                tree(0),
                None,
                vec![step],
                vec![],
                kinds.collect(),
                vec![],
                vec![],
            );
            details(vec![made.unwrap()], None).remove(0)
        };

        let some = kinds(&[Hue::Sky, Hue::Olive]);
        let shown = some.kinds().iter().map(|kind| (kind.hue(), kind.is_removable()));
        assert_eq!(
            shown.collect::<Vec<_>>(),
            [(Hue::Sky, true), (Hue::Olive, false)]
        );
        assert_eq!(some.next_hue(), Some(Hue::Terracotta));

        let twice = [
            Hue::Sky,
            Hue::Sky,
            Hue::Olive,
            Hue::Gold,
            Hue::Plum,
            Hue::Brick,
        ];
        assert_eq!(kinds(&twice).next_hue(), None);
        let bare = kinds(&[Hue::Sky]);
        assert!(!bare.kinds()[1].is_removable());
    }
}
