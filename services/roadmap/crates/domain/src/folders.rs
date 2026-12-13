use std::collections::BTreeMap;

use crate::errors::FolderError;
use crate::ids::FolderId;
use crate::records::Life;
use crate::time::Stamp;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderName {
    text: String,
    key: String,
}

impl FolderName {
    pub const BLANKS: [char; 25] = [
        '\u{0009}', '\u{000A}', '\u{000B}', '\u{000C}', '\u{000D}', '\u{0020}', '\u{00A0}',
        '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}',
        '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}', '\u{200A}', '\u{2028}', '\u{2029}',
        '\u{202F}', '\u{205F}', '\u{3000}', '\u{FEFF}',
    ];

    pub fn new(text: &str) -> FolderName {
        let key = text.trim_matches(&FolderName::BLANKS[..]).to_ascii_lowercase();

        FolderName {
            text: text.to_owned(),
            key,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn is_blank(&self) -> bool {
        self.key.is_empty()
    }

    pub fn collides(&self, other: &FolderName) -> bool {
        self.key == other.key
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    id: FolderId,
    present: bool,
    born: Stamp,
    name: FolderName,
    guide: String,
}

impl Folder {
    pub fn new(id: FolderId, born: Stamp, name: FolderName) -> Folder {
        Folder {
            id,
            present: true,
            born,
            name,
            guide: String::new(),
        }
    }

    pub fn with_present(self, present: bool) -> Folder {
        Folder { present, ..self }
    }

    pub fn with_name(self, name: FolderName) -> Folder {
        Folder { name, ..self }
    }

    pub fn with_guide(self, guide: String) -> Folder {
        Folder { guide, ..self }
    }

    pub fn id(&self) -> FolderId {
        self.id
    }

    pub fn born(&self) -> &Stamp {
        &self.born
    }

    pub fn name(&self) -> &FolderName {
        &self.name
    }

    pub fn guide(&self) -> &str {
        &self.guide
    }
}

impl Life for Folder {
    fn present(&self) -> bool {
        self.present
    }
}

#[derive(Default)]
pub struct Folders {
    alive: BTreeMap<FolderId, Folder>,
    eldest_twins: BTreeMap<FolderId, FolderId>,
}

impl Folders {
    pub fn new(folders: Vec<Folder>) -> Result<Folders, FolderError> {
        let mut known = BTreeMap::new();
        for folder in folders {
            let id = folder.id();
            if known.insert(id, folder).is_some() {
                return Err(FolderError::DuplicateFolder(id));
            }
        }

        let alive: BTreeMap<FolderId, Folder> =
            known.into_iter().filter(|(_, folder)| folder.present()).collect();

        let mut born_first: Vec<&Folder> = alive.values().collect();
        born_first
            .sort_by(|first, second| (first.born(), first.id()).cmp(&(second.born(), second.id())));

        let mut eldest_by_key: BTreeMap<&str, FolderId> = BTreeMap::new();
        let mut eldest_twins = BTreeMap::new();
        for folder in born_first {
            let eldest = *eldest_by_key.entry(folder.name().key()).or_insert(folder.id());
            eldest_twins.insert(folder.id(), eldest);
        }

        Ok(Folders {
            alive,
            eldest_twins,
        })
    }

    pub fn read_as(&self, folder: FolderId) -> Option<&Folder> {
        let eldest = self.eldest_twins.get(&folder)?;

        self.alive.get(eldest)
    }

    pub fn listed(&self) -> Vec<&Folder> {
        let mut listed: Vec<&Folder> = self
            .eldest_twins
            .iter()
            .filter(|(folder, eldest)| folder == eldest)
            .filter_map(|(folder, _)| self.alive.get(folder))
            .collect();
        listed.sort_by(|first, second| {
            (first.name().text(), first.id()).cmp(&(second.name().text(), second.id()))
        });

        listed
    }

    pub fn colliding(&self, name: &FolderName, renamed: Option<FolderId>) -> Option<&Folder> {
        self.listed()
            .into_iter()
            .filter(|folder| Some(folder.id()) != renamed)
            .find(|folder| folder.name().collides(name))
    }

    pub fn younger_twins(&self, folder: FolderId) -> Vec<&Folder> {
        self.eldest_twins
            .iter()
            .filter(|&(&twin, &eldest)| eldest == folder && twin != folder)
            .filter_map(|(twin, _)| self.alive.get(twin))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::account::Account;
    use crate::branches::Branches;
    use crate::changes::Changes;
    use crate::coach::Coach;
    use crate::ids::{AccountId, FracKey, StepId, TreeId};
    use crate::intent::{Origin, TreeWrite};
    use crate::records::{Branch, Parent, Pointer, Step, Tree};
    use crate::roadmap::Roadmap;
    use crate::rules::roadmap_death::RoadmapDeath;
    use crate::rules::writes::{refuse_deletion, refuse_folder};
    use crate::time::RecordStamp;

    use super::*;

    fn corpus_trees(filed: &[&str], folder: &str) -> Vec<Tree> {
        let place = |tree: &str, step: &str| {
            Some(Parent::new(
                TreeId::new(tree).unwrap(),
                StepId::new(step).unwrap(),
            ))
        };
        let trees = [
            ("t_0000000000000001", None, true),
            (
                "t_0000000000000002",
                place("t_0000000000000001", "ownership"),
                true,
            ),
            (
                "t_0000000000000003",
                place("t_0000000000000002", "lifetimes"),
                true,
            ),
            ("t_0000000000000004", None, true),
            (
                "t_0000000000000005",
                place("t_0000000000000001", "macros"),
                true,
            ),
            ("t_0000000000000006", None, false),
        ];

        trees
            .into_iter()
            .map(|(id, parent, present)| {
                let tree = Tree::new(TreeId::new(id).unwrap(), parent).with_present(present);
                if filed.contains(&id) {
                    return tree.with_folder(FolderId::new(folder).unwrap());
                }
                tree
            })
            .collect()
    }

    fn work_folder() -> Folder {
        let id = FolderId::new("f_0000000000000001").unwrap();
        let born = Stamp::new(1800, 0, "r_aaaaaaaaaaaa");

        Folder::new(id, born, FolderName::new("Work")).with_guide("Weekdays only.".to_owned())
    }

    #[test]
    fn names_collide_after_trimming_javascript_blanks_and_folding_ascii_case() {
        let work = FolderName::new("Work");
        let names = [
            " WORK ",
            "\u{FEFF}work\u{3000}",
            "\u{85}Work",
            "Wörk",
            "WÖRK",
        ];

        let collisions = names.map(|name| FolderName::new(name).collides(&work));
        let blanks = ["", " \t\n", "\u{85}"].map(|name| FolderName::new(name).is_blank());

        assert_eq!(collisions, [true, true, false, false, false]);
        assert!(FolderName::new("Wörk").collides(&FolderName::new("wörk")));
        assert_eq!(blanks, [true, true, false]);
    }

    #[test]
    fn twins_read_as_the_first_born_which_keeps_its_name_and_guide() {
        let elder = Folder::new(
            FolderId::new("f_0000000000000009").unwrap(),
            Stamp::new(1000, 0, "r_aaaaaaaaaaaa"),
            FolderName::new("Reading"),
        )
        .with_guide("Slowly.".to_owned());
        let twin = Folder::new(
            FolderId::new("f_0000000000000001").unwrap(),
            Stamp::new(2000, 0, "r_bbbbbbbbbbbb"),
            FolderName::new(" reading"),
        );
        let other = Folder::new(
            FolderId::new("f_000000000000000a").unwrap(),
            Stamp::new(3000, 0, "r_aaaaaaaaaaaa"),
            FolderName::new("Big tasks"),
        );
        let dead = Folder::new(
            FolderId::new("f_0000000000000003").unwrap(),
            Stamp::new(500, 0, "r_aaaaaaaaaaaa"),
            FolderName::new("READING"),
        )
        .with_present(false);
        let folders = Folders::new(vec![elder.clone(), twin.clone(), other.clone(), dead]).unwrap();

        let listed: Vec<&str> =
            folders.listed().iter().map(|folder| folder.name().text()).collect();
        let twins: Vec<FolderId> =
            folders.younger_twins(elder.id()).iter().map(|folder| folder.id()).collect();
        let read_as =
            folders.read_as(twin.id()).map(|folder| (folder.name().text(), folder.guide()));
        let named_as_the_elder =
            folders.colliding(&FolderName::new("READING "), Some(other.id())).map(Folder::id);
        let renamed_in_its_own_case =
            folders.colliding(&FolderName::new("reading"), Some(elder.id())).map(Folder::id);

        assert_eq!(listed, ["Big tasks", "Reading"]);
        assert_eq!(twins, [twin.id()]);
        assert_eq!(read_as, Some(("Reading", "Slowly.")));
        assert_eq!(named_as_the_elder, Some(elder.id()));
        assert_eq!(renamed_in_its_own_case, None);
    }

    #[test]
    fn a_dead_or_absent_folder_reads_as_no_folder() {
        let unknown = FolderId::new("f_00000000000000ff").unwrap();
        let elsewhere =
            Tree::new(TreeId::new("t_0000000000000007").unwrap(), None).with_folder(unknown);
        let trees = corpus_trees(&["t_0000000000000004"], "f_0000000000000001")
            .into_iter()
            .chain([elsewhere])
            .collect();
        let account = Account::new(AccountId::new("Ann"), trees, vec![])
            .unwrap()
            .with_folders(Folders::new(vec![work_folder().with_present(false)]).unwrap());

        let filed = ["t_0000000000000004", "t_0000000000000007"].map(|tree| {
            let tree = TreeId::new(tree).unwrap();
            let named = account.tree(tree).and_then(Tree::folder);
            let read = account.folder(tree).map(Folder::id);
            (named, read)
        });

        assert_eq!(
            filed,
            [(Some(work_folder().id()), None), (Some(unknown), None)]
        );
        assert_eq!(account.folders().listed(), Vec::<&Folder>::new());
    }

    #[test]
    fn a_folder_on_a_subtree_is_refused_not_a_root_and_a_losing_clear_is_admitted() {
        let trees = corpus_trees(&[], "f_0000000000000001");
        let branches = Branches::new(&trees);
        let root = &trees[0];
        let subtree = &trees[2];
        let filing = [TreeWrite::Folder(Some(work_folder().id()))];
        let filed_subtree = subtree.clone().with_folder(work_folder().id());

        let admitted = [
            refuse_folder(&branches, Some(root), root, &filing),
            refuse_folder(
                &branches,
                Some(&filed_subtree),
                &filed_subtree,
                &[TreeWrite::Folder(None)],
            ),
        ];
        let refused = refuse_folder(&branches, Some(subtree), subtree, &filing);

        assert_eq!(admitted, [Ok(()), Ok(())]);
        assert_eq!(
            refused.map_err(|refusal| (refusal.code(), refusal.to_string())),
            Err((
                "not-a-root",
                r#"t_0000000000000003 hangs from the step "lifetimes" of t_0000000000000002 under the root t_0000000000000001, and only a root takes a folder"#.to_owned()
            ))
        );
    }

    #[test]
    fn a_folder_deleted_with_the_roadmaps_the_device_saw_leaves_one_moved_in_meanwhile_in_no_folder()
     {
        let filed = ["t_0000000000000001", "t_0000000000000004"];
        let seen = TreeId::new("t_0000000000000004").unwrap();
        let moved_in = TreeId::new("t_0000000000000001").unwrap();
        let step = |id: &str| StepId::new(id).unwrap();

        let stored = corpus_trees(&filed, "f_0000000000000001");
        let after: Vec<Tree> = stored
            .iter()
            .map(|tree| {
                let present = tree.present() && tree.id() != seen;
                tree.clone().with_present(present)
            })
            .collect();
        let branches = Branches::new(&after);

        let learn_rust = Roadmap::new(
            moved_in,
            None,
            vec![
                Step::new(step("basics"), RecordStamp::Unstamped, FracKey::new("a0")),
                Step::new(
                    step("ownership"),
                    RecordStamp::Unstamped,
                    FracKey::new("a1"),
                )
                .with_branch(Some(Branch::new(
                    TreeId::new("t_0000000000000002").unwrap(),
                    RecordStamp::Unstamped,
                ))),
            ],
            vec![],
            vec![],
            vec![],
            vec![],
        )
        .unwrap();
        let reading = Roadmap::new(
            seen,
            None,
            vec![
                Step::new(step("rust"), RecordStamp::Unstamped, FracKey::new("a0")),
                Step::new(step("gone"), RecordStamp::Unstamped, FracKey::new("a1")),
                Step::new(step("other"), RecordStamp::Unstamped, FracKey::new("a2")),
            ],
            vec![],
            vec![],
            vec![],
            vec![
                Pointer::new(step("rust"), moved_in, RecordStamp::Unstamped),
                Pointer::new(step("gone"), moved_in, RecordStamp::Unstamped).with_present(false),
            ],
        )
        .unwrap();
        let roadmaps = vec![learn_rust, reading];

        let deletion = refuse_deletion(
            &branches,
            Origin::Replica,
            Some(&stored[3]),
            &after[3],
            &[TreeWrite::Death],
        );
        let consequences = RoadmapDeath::new(&branches, &roadmaps).end(&stored, &Coach::default());

        let account = Account::new(AccountId::new("Ann"), after, roadmaps)
            .unwrap()
            .with_folders(Folders::new(vec![work_folder().with_present(false)]).unwrap());

        assert_eq!(deletion, Ok(()));
        assert_eq!(consequences, Changes::default());
        assert_eq!(account.folder(moved_in), None);
        assert!(account.tree(moved_in).is_some_and(Tree::present));
    }
}
