use crate::account::Account;
use crate::errors::PlanError;
use crate::ids::TreeId;
use crate::intent::{
    AccountWrites, MetaRegister, OverlayWrites, RoadmapWrites, StepRegister, Write, Writes,
};
use crate::plans::planned::{Caller, Filing, Grant, Planned};
use crate::records::{Meta, Tree};
use crate::roadmap::Roadmap;
use crate::values::{GuideText, TreeTitle};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeEdit {
    title: Option<TreeTitle>,
    guide: Option<GuideText>,
    folder: Option<Filing>,
}

impl TreeEdit {
    pub fn new(
        title: Option<TreeTitle>,
        guide: Option<GuideText>,
        folder: Option<Filing>,
    ) -> Result<TreeEdit, PlanError> {
        if title.is_none() && guide.is_none() && folder.is_none() {
            return Err(PlanError::TreeEditEmpty);
        }

        if title.as_ref().is_some_and(TreeTitle::is_blank) {
            return Err(PlanError::BlankTitle);
        }

        Ok(TreeEdit {
            title,
            guide,
            folder,
        })
    }

    pub fn title(&self) -> Option<&TreeTitle> {
        self.title.as_ref()
    }

    pub fn guide(&self) -> Option<&GuideText> {
        self.guide.as_ref()
    }

    pub fn folder(&self) -> Option<Filing> {
        self.folder
    }

    pub fn step_writes(&self, account: &Account, tree: &Tree) -> Writes {
        let Some(title) = self.title() else {
            return Writes::default();
        };
        let Some(place) = tree.parent() else {
            return Writes::default();
        };

        let owning = account.roadmap(place.tree()).and_then(|holder| holder.step(place.step()));
        let Some(step) = owning.filter(|step| step.label() != title.as_str()) else {
            return Writes::default();
        };

        let renamed = step.clone().with_label(title.as_str().to_owned());
        let mut holder_writes = RoadmapWrites::default();
        holder_writes.add_step(Write::new(renamed, &[StepRegister::Label]));
        Writes::new(place.tree(), holder_writes, OverlayWrites::default())
    }

    pub fn meta_write(&self, roadmap: &Roadmap, tree: &Tree) -> Option<Write<Meta>> {
        let mut meta = roadmap.meta().cloned().unwrap_or_else(|| Meta::new(String::new()));
        let mut registers = Vec::new();

        let retitled =
            self.title().filter(|title| tree.parent().is_none() && meta.title() != title.as_str());
        if let Some(title) = retitled {
            meta = meta.with_title(title.as_str().to_owned());
            registers.push(MetaRegister::Title);
        }

        let reguided = self.guide().filter(|guide| meta.guide() != guide.as_str());
        if let Some(guide) = reguided {
            meta = meta.with_guide(guide.as_str().to_owned()).with_guide_set_at(None);
            registers.push(MetaRegister::Guide);
        }

        if registers.is_empty() {
            return None;
        }

        Some(Write::new(meta, &registers))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeUpdated {
    tree: TreeId,
    unchanged: bool,
}

impl TreeUpdated {
    pub fn new(tree: TreeId, unchanged: bool) -> TreeUpdated {
        TreeUpdated { tree, unchanged }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn unchanged(&self) -> bool {
        self.unchanged
    }
}

pub fn plan(
    account: Account,
    caller: &Caller,
    tree: TreeId,
    edit: &TreeEdit,
) -> Result<Planned<TreeUpdated>, PlanError> {
    caller.require(Grant::Write)?;
    let roadmap = caller.writable_roadmap(&account, tree)?;
    let Some(record) = account.tree(tree) else {
        return Err(PlanError::NoSuchTree { tree });
    };

    let mut roadmap_writes = RoadmapWrites::default();
    if let Some(meta) = edit.meta_write(roadmap, record) {
        roadmap_writes.add_meta(meta);
    }

    let filed = match edit.folder() {
        Some(filing) => filing.tree_write(&account, record)?,
        None => None,
    };
    let mut account_writes = AccountWrites::default();
    if let Some(filed) = filed {
        account_writes.add_tree(filed);
    }

    let writes = edit
        .step_writes(&account, record)
        .merge(Writes::new(tree, roadmap_writes, OverlayWrites::default()))
        .with_account(account_writes);
    let updated = TreeUpdated::new(tree, writes.is_empty());
    Ok(Planned::new(writes, updated))
}

#[cfg(test)]
mod tests {
    use crate::errors::{PlanRefusal, Refusal, RootWrite};
    use crate::folders::{Folder, FolderName, Folders};
    use crate::ids::{AccountId, FolderId, FracKey, StepId};
    use crate::records::{Branch, Parent, Step, Tree, Visibility};
    use crate::roadmap::Roadmap;
    use crate::time::{RecordStamp, Stamp};

    use super::*;

    fn john_doe() -> Caller {
        Caller::new(AccountId::new("John Doe"), &[Grant::Read, Grant::Write])
    }

    fn account() -> Account {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let big_task = StepId::new("Big task").unwrap();

        let owning = Step::new(big_task.clone(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_label("Big task".to_owned())
            .with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped)));
        let root_meta = Meta::new("Original".to_owned())
            .with_guide("Slowly.".to_owned())
            .with_guide_inherited(true)
            .with_guide_set_at(Some(Stamp::new(1000, 0, "r_aaaaaaaaaaaa")))
            .with_reach(Visibility::Public);
        let held = Roadmap::new(
            root,
            Some(root_meta),
            vec![owning],
            vec![],
            vec![],
            vec![],
            vec![],
        );

        let subtree_meta = Meta::new(String::new())
            .with_guide("Below.".to_owned())
            .with_root(Some(root))
            .with_parent(Some(Parent::new(root, big_task.clone())))
            .with_depth(1)
            .with_reach(Visibility::Public);
        let below = Roadmap::new(
            subtree,
            Some(subtree_meta),
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        );

        let work = Folder::new(
            FolderId::new("f_0000000000000001").unwrap(),
            RecordStamp::Unstamped,
            FolderName::new("Work"),
        );
        Account::new(
            AccountId::new("John Doe"),
            vec![
                Tree::new(root, None),
                Tree::new(subtree, Some(Parent::new(root, big_task))),
            ],
            vec![held.unwrap(), below.unwrap()],
        )
        .unwrap()
        .with_folders(Folders::new(vec![work]).unwrap())
    }

    #[test]
    fn a_root_title_and_guide_are_written_only_when_they_differ_and_a_new_guide_clears_when_it_was_set()
     {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let title = |text: &str| Some(TreeTitle::new(text).unwrap());
        let guide = |text: &str| Some(GuideText::new(text).unwrap());
        let same = TreeEdit::new(title("Original"), guide("Slowly."), None).unwrap();
        let renamed = TreeEdit::new(title("Learn to sail"), None, None).unwrap();
        let reguided = TreeEdit::new(None, guide("Quickly."), None).unwrap();

        let same = plan(account(), &john_doe(), root, &same).unwrap();
        let renamed = plan(account(), &john_doe(), root, &renamed).unwrap();
        let reguided = plan(account(), &john_doe(), root, &reguided).unwrap();

        let meta_write = |planned: &Planned<TreeUpdated>| {
            planned.writes().roadmap(root).and_then(RoadmapWrites::meta).map(|write| {
                let meta = write.record();
                let registers: Vec<MetaRegister> = write.registers().iter().copied().collect();
                let guide_set_at = meta.guide_set_at().cloned();
                (
                    meta.title().to_owned(),
                    meta.guide().to_owned(),
                    guide_set_at,
                    registers,
                )
            })
        };

        assert_eq!(same.writes(), &Writes::default());
        assert_eq!(
            meta_write(&renamed),
            Some((
                "Learn to sail".to_owned(),
                "Slowly.".to_owned(),
                Some(Stamp::new(1000, 0, "r_aaaaaaaaaaaa")),
                vec![MetaRegister::Title]
            ))
        );
        assert_eq!(
            meta_write(&reguided),
            Some((
                "Original".to_owned(),
                "Quickly.".to_owned(),
                None,
                vec![MetaRegister::Guide]
            ))
        );
        assert_eq!(
            [same.receipt(), renamed.receipt(), reguided.receipt()],
            [
                &TreeUpdated::new(root, true),
                &TreeUpdated::new(root, false),
                &TreeUpdated::new(root, false),
            ]
        );
    }

    #[test]
    fn a_subtree_title_renames_its_owning_step_and_a_blank_guide_clears_the_guide() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let edit = TreeEdit::new(
            Some(TreeTitle::new("Bigger task").unwrap()),
            Some(GuideText::new(" \n\t").unwrap()),
            None,
        )
        .unwrap();
        let label_held =
            TreeEdit::new(Some(TreeTitle::new("Big task").unwrap()), None, None).unwrap();

        let planned = plan(account(), &john_doe(), subtree, &edit).unwrap();
        let held = plan(account(), &john_doe(), subtree, &label_held).unwrap();

        let after = account().with_writes(planned.writes());
        let owning: Vec<(&str, Vec<StepRegister>)> = planned
            .writes()
            .roadmap(root)
            .into_iter()
            .flat_map(|writes| writes.steps().writes())
            .map(|write| {
                (
                    write.record().label(),
                    write.registers().iter().copied().collect(),
                )
            })
            .collect();
        let guide = planned.writes().roadmap(subtree).and_then(RoadmapWrites::meta);

        assert_eq!(owning, [("Bigger task", vec![StepRegister::Label])]);
        assert_eq!(guide.map(|write| write.record().guide()), Some(""));
        assert_eq!(after.title(subtree), Some("Bigger task"));
        assert_eq!(held.receipt(), &TreeUpdated::new(subtree, true));
    }

    #[test]
    fn an_edit_is_refused_empty_with_a_blank_title_by_a_reader_and_when_it_files_a_subtree() {
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let work = FolderId::new("f_0000000000000001").unwrap();
        let jane_doe = Caller::new(AccountId::new("Jane Doe"), &[Grant::Read, Grant::Write]);
        let renamed =
            TreeEdit::new(Some(TreeTitle::new("Learn to sail").unwrap()), None, None).unwrap();
        let filed = TreeEdit::new(None, None, Some(Filing::Into(work))).unwrap();

        let empty = TreeEdit::new(None, None, None);
        let blank = TreeEdit::new(Some(TreeTitle::new(" \t").unwrap()), None, None);
        let by_reader = plan(account(), &jane_doe, root, &renamed);
        let subtree_filed = plan(account(), &john_doe(), subtree, &filed);

        assert_eq!(empty, Err(PlanError::TreeEditEmpty));
        assert_eq!(blank, Err(PlanError::BlankTitle));
        assert_eq!(
            by_reader,
            Err(PlanError::Forbidden {
                tree: root,
                owner: AccountId::new("John Doe"),
                writer: AccountId::new("Jane Doe"),
            })
        );
        assert_eq!(
            subtree_filed,
            Err(PlanError::Refused(PlanRefusal::Rule(Refusal::NotARoot {
                tree: subtree,
                place: Parent::new(root, StepId::new("Big task").unwrap()),
                root,
                write: RootWrite::Folder,
            })))
        );
    }
}
