use std::cmp::Reverse;

use crate::account::Account;
use crate::ids::{FolderId, TreeId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GuideSource {
    Folder(FolderId),
    Roadmap(TreeId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guide<'a> {
    source: GuideSource,
    title: &'a str,
    text: &'a str,
    own: bool,
}

impl<'a> Guide<'a> {
    pub fn new(source: GuideSource, title: &'a str, text: &'a str, own: bool) -> Guide<'a> {
        Guide {
            source,
            title,
            text,
            own,
        }
    }

    pub fn source(self) -> GuideSource {
        self.source
    }

    pub fn title(self) -> &'a str {
        self.title
    }

    pub fn text(self) -> &'a str {
        self.text
    }

    pub fn own(self) -> bool {
        self.own
    }
}

pub struct Guides<'a> {
    farthest_first: Vec<Guide<'a>>,
}

impl<'a> Guides<'a> {
    pub const READ: usize = 8;

    pub fn new(account: &'a Account, tree: TreeId) -> Guides<'a> {
        let mut nearest: Vec<(usize, Guide<'a>)> = account
            .ways_back(tree)
            .into_iter()
            .filter_map(|(above, way)| {
                let meta = account.roadmap(above)?.meta()?;
                if meta.guide().is_empty() {
                    return None;
                }

                let title = account.title(above).unwrap_or("");
                let source = GuideSource::Roadmap(above);
                let guide = Guide::new(source, title, meta.guide(), !meta.guide_inherited());
                Some((way.distance(), guide))
            })
            .collect();
        nearest.sort_by_key(|&(distance, guide)| (distance, guide.source()));
        nearest.truncate(Self::READ);
        nearest.sort_by_key(|&(distance, guide)| (Reverse(distance), guide.source()));

        let folder_guide =
            account.folder(tree).filter(|folder| !folder.guide().is_empty()).map(|folder| {
                let source = GuideSource::Folder(folder.id());
                Guide::new(source, folder.name().text(), folder.guide(), true)
            });

        Guides {
            farthest_first: folder_guide
                .into_iter()
                .chain(nearest.into_iter().map(|(_, guide)| guide))
                .collect(),
        }
    }

    pub fn farthest_first(&self) -> &[Guide<'a>] {
        &self.farthest_first
    }
}

#[cfg(test)]
mod tests {
    use crate::folders::{Folder, FolderName, Folders};
    use crate::ids::{AccountId, FracKey, StepId};
    use crate::records::{Branch, Meta, Parent, Step, Tree};
    use crate::roadmap::Roadmap;
    use crate::time::{RecordStamp, Stamp};

    use super::*;

    #[test]
    fn a_roadmaps_folder_guide_reads_first_then_the_guides_above_it_farthest_first() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let folder = FolderId::new("f_0000000000000001").unwrap();
        let owning = StepId::new("Big task").unwrap();
        let trees = vec![
            Tree::new(root, None).with_folder(Some(folder)),
            Tree::new(subtree, Some(Parent::new(root, owning.clone()))),
        ];
        let guided = |title: &str, guide: &str| {
            Some(Meta::new(title.to_owned()).with_guide(guide.to_owned()))
        };
        let roadmaps = vec![
            Roadmap::new(
                root,
                guided("Original", "Root guide."),
                vec![
                    Step::new(owning.clone(), RecordStamp::Unstamped)
                        .with_ord(FracKey::new("a0"))
                        .with_label("Big task".to_owned())
                        .with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped))),
                ],
                vec![],
                vec![],
                vec![],
                vec![],
            )
            .unwrap(),
            Roadmap::new(
                subtree,
                guided("", "Own guide."),
                vec![],
                vec![],
                vec![],
                vec![],
                vec![],
            )
            .unwrap(),
        ];
        let work = Folder::new(
            folder,
            RecordStamp::Minted(Stamp::new(1000, 0, "r_aaaaaaaaaaaa")),
            FolderName::new("Work"),
        )
        .with_guide("Weekdays only.".to_owned());
        let account = Account::new(AccountId::new("John Doe"), trees, roadmaps)
            .unwrap()
            .with_folders(Folders::new(vec![work]).unwrap());

        let guides = Guides::new(&account, subtree);

        let read: Vec<(GuideSource, &str, &str, bool)> = guides
            .farthest_first()
            .iter()
            .map(|guide| (guide.source(), guide.title(), guide.text(), guide.own()))
            .collect();
        assert_eq!(
            read,
            [
                (GuideSource::Folder(folder), "Work", "Weekdays only.", true),
                (GuideSource::Roadmap(root), "Original", "Root guide.", true),
                (
                    GuideSource::Roadmap(subtree),
                    "Big task",
                    "Own guide.",
                    true
                ),
            ]
        );
    }
}
