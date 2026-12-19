use std::collections::BTreeSet;

use crate::account::Account;
use crate::errors::{PlanError, RootWrite, RowList};
use crate::folders::{Folder, Folders, SentFolderName};
use crate::ids::{FolderId, IdSeed, TreeId};
use crate::intent::{AccountWrites, FolderRegister, TreeRegister, Write, Writes};
use crate::plans::delete_tree::RoadmapRemoval;
use crate::plans::planned::{Caller, Filing, Grant, Planned};
use crate::roadmap::Roadmap;
use crate::time::RecordStamp;
use crate::values::GuideText;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFolder {
    name: SentFolderName,
    guide: Option<GuideText>,
}

impl NewFolder {
    pub fn new(name: SentFolderName, guide: Option<GuideText>) -> NewFolder {
        NewFolder { name, guide }
    }

    pub fn planned(
        &self,
        account: &Account,
        seed: &IdSeed,
        row: usize,
    ) -> Result<Planned<FolderAnswer>, PlanError> {
        let folders = account.folders();
        self.name.refuse_taken(folders, None)?;

        let folder = seed.folder(row);
        if folders.folder(folder).is_some() {
            return Err(PlanError::FolderIdTaken { folder });
        }

        let created = Folder::new(folder, RecordStamp::Unstamped, self.name.name().clone());
        let mut account_writes = AccountWrites::default();
        match &self.guide {
            Some(guide) => account_writes.add_folder(Write::new(
                created.with_guide(guide.as_str().to_owned()),
                &[
                    FolderRegister::Life,
                    FolderRegister::Name,
                    FolderRegister::Guide,
                ],
            )),
            None => account_writes.add_folder(Write::new(
                created,
                &[FolderRegister::Life, FolderRegister::Name],
            )),
        }

        let writes = Writes::default().with_account(account_writes);
        Ok(Planned::new(writes, FolderAnswer::Created(folder)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderEdit {
    folder: FolderId,
    name: Option<SentFolderName>,
    guide: Option<GuideText>,
}

impl FolderEdit {
    pub fn new(
        folder: FolderId,
        name: Option<SentFolderName>,
        guide: Option<GuideText>,
    ) -> FolderEdit {
        FolderEdit {
            folder,
            name,
            guide,
        }
    }

    pub fn folder(&self) -> FolderId {
        self.folder
    }

    pub fn sets_nothing(&self) -> bool {
        self.name.is_none() && self.guide.is_none()
    }

    pub fn planned(&self, account: &Account) -> Result<Planned<FolderAnswer>, PlanError> {
        let folders = account.folders();
        let Some(eldest) = folders.read_as(self.folder) else {
            return Err(PlanError::NoSuchFolder {
                folder: self.folder,
            });
        };

        let mut account_writes = AccountWrites::default();
        for member in folders.group(self.folder) {
            let renamed = self
                .name
                .as_ref()
                .map(SentFolderName::name)
                .filter(|name| member.name().text() != name.text());
            let reguided = self
                .guide
                .as_ref()
                .filter(|guide| member.id() == eldest.id() && member.guide() != guide.as_str());

            let mut written = member.clone();
            let mut registers = Vec::new();
            if let Some(name) = renamed {
                written = written.with_name(name.clone());
                registers.push(FolderRegister::Name);
            }
            if let Some(guide) = reguided {
                written = written.with_guide(guide.as_str().to_owned());
                registers.push(FolderRegister::Guide);
            }

            if !registers.is_empty() {
                account_writes.add_folder(Write::new(written, &registers));
            }
        }

        if account_writes.is_empty() {
            let unchanged = FolderAnswer::Changed {
                folder: self.folder,
                unchanged: true,
            };
            return Ok(Planned::new(Writes::default(), unchanged));
        }

        if let Some(sent) = &self.name {
            sent.refuse_taken(folders, Some(eldest.id()))?;
        }

        let changed = FolderAnswer::Changed {
            folder: self.folder,
            unchanged: false,
        };
        Ok(Planned::new(
            Writes::default().with_account(account_writes),
            changed,
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderDeletion {
    folder: FolderId,
    roadmaps: BTreeSet<TreeId>,
}

impl FolderDeletion {
    pub fn new(folder: FolderId, roadmaps: BTreeSet<TreeId>) -> FolderDeletion {
        FolderDeletion { folder, roadmaps }
    }

    pub fn planned(&self, account: &Account) -> Result<Planned<FolderAnswer>, PlanError> {
        let branches = account.branches();
        let Some(eldest) = account.folders().read_as(self.folder) else {
            let still_standing = self
                .roadmaps
                .iter()
                .find_map(|&tree| account.tree(tree).filter(|_| account.standing(tree).stands()));

            return match still_standing {
                Some(record) => {
                    branches.refuse_subtree(record, RootWrite::Folder).map_err(PlanError::from)?;
                    Err(PlanError::NotInFolder {
                        tree: record.id(),
                        folder: self.folder,
                    })
                }
                None => {
                    let gone = FolderAnswer::Deleted {
                        folders: Vec::new(),
                        removal: RoadmapRemoval::new(account, Vec::new()),
                    };
                    Ok(Planned::new(Writes::default(), gone))
                }
            };
        };

        let mut account_writes = AccountWrites::default();
        for &tree in &self.roadmaps {
            let Some(record) = account.tree(tree) else {
                return Err(PlanError::NotInFolder {
                    tree,
                    folder: self.folder,
                });
            };
            branches.refuse_subtree(record, RootWrite::Folder).map_err(PlanError::from)?;

            let filed_here = account.folder(tree).is_some_and(|filed| filed.id() == eldest.id());
            if !filed_here {
                return Err(PlanError::NotInFolder {
                    tree,
                    folder: self.folder,
                });
            }

            account_writes.add_tree(Write::new(
                record.clone().with_present(false),
                &[TreeRegister::Life],
            ));
        }

        let group = account.folders().group(eldest.id());
        for member in &group {
            account_writes.add_folder(Write::new(
                (*member).clone().with_present(false),
                &[FolderRegister::Life],
            ));
        }

        let removal = RoadmapRemoval::new(account, self.roadmaps.iter().copied().collect());
        let counted = account.roadmaps().into_iter().map(Roadmap::tree).collect();
        let deleted = FolderAnswer::Deleted {
            folders: group.iter().map(|member| member.id()).collect(),
            removal,
        };
        let planned = Planned::new(Writes::default().with_account(account_writes), deleted);
        Ok(planned.with_counted(counted))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderRow {
    Create(NewFolder),
    Change(FolderEdit),
    File { tree: TreeId, filing: Filing },
    Delete(FolderDeletion),
    Ungroup(FolderId),
}

impl FolderRow {
    pub fn deletes(&self) -> bool {
        match self {
            FolderRow::Delete(_) | FolderRow::Ungroup(_) => true,
            FolderRow::Create(_) | FolderRow::Change(_) | FolderRow::File { .. } => false,
        }
    }

    pub fn planned(
        &self,
        account: &Account,
        caller: &Caller,
        seed: &IdSeed,
        row: usize,
    ) -> Result<Planned<FolderAnswer>, PlanError> {
        match self {
            FolderRow::Create(new_folder) => new_folder.planned(account, seed, row),
            FolderRow::Change(edit) => edit.planned(account),
            FolderRow::File { tree, filing } => {
                caller.writable_roadmap(account, *tree)?;
                let Some(record) = account.tree(*tree) else {
                    return Err(PlanError::NoSuchTree { tree: *tree });
                };

                let mut account_writes = AccountWrites::default();
                let write = filing.tree_write(account, record)?;
                let unchanged = write.is_none();
                if let Some(write) = write {
                    account_writes.add_tree(write);
                }

                let filed = FolderAnswer::Filed {
                    tree: *tree,
                    unchanged,
                };
                Ok(Planned::new(
                    Writes::default().with_account(account_writes),
                    filed,
                ))
            }
            FolderRow::Delete(deletion) => deletion.planned(account),
            FolderRow::Ungroup(folder) => {
                let group = account.folders().group(*folder);

                let mut account_writes = AccountWrites::default();
                for member in &group {
                    account_writes.add_folder(Write::new(
                        (*member).clone().with_present(false),
                        &[FolderRegister::Life],
                    ));
                }

                let ungrouped = FolderAnswer::Ungrouped {
                    folders: group.iter().map(|member| member.id()).collect(),
                };
                Ok(Planned::new(
                    Writes::default().with_account(account_writes),
                    ungrouped,
                ))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderRows {
    rows: Vec<FolderRow>,
}

impl FolderRows {
    pub const MAX_ROWS: usize = 200;

    pub fn new(rows: Vec<FolderRow>) -> Result<FolderRows, PlanError> {
        if rows.is_empty() || rows.len() > FolderRows::MAX_ROWS {
            return Err(PlanError::RowCount {
                list: RowList::FolderRows,
                rows: rows.len(),
                max_rows: FolderRows::MAX_ROWS,
            });
        }

        for (row, folder_row) in rows.iter().enumerate() {
            match folder_row {
                FolderRow::Change(edit) if edit.sets_nothing() => {
                    return Err(PlanError::FolderRowSetsNothing {
                        row,
                        folder: edit.folder(),
                    });
                }
                FolderRow::Create(_)
                | FolderRow::Change(_)
                | FolderRow::File { .. }
                | FolderRow::Delete(_)
                | FolderRow::Ungroup(_) => {}
            }
        }

        Ok(FolderRows { rows })
    }

    pub fn rows(&self) -> &[FolderRow] {
        &self.rows
    }

    pub fn deletes(&self) -> bool {
        self.rows.iter().any(FolderRow::deletes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderAnswer {
    Created(FolderId),
    Changed {
        folder: FolderId,
        unchanged: bool,
    },
    Filed {
        tree: TreeId,
        unchanged: bool,
    },
    Deleted {
        folders: Vec<FolderId>,
        removal: RoadmapRemoval,
    },
    Ungrouped {
        folders: Vec<FolderId>,
    },
}

pub fn plan(
    account: Account,
    caller: &Caller,
    seed: &IdSeed,
    rows: &FolderRows,
) -> Result<Planned<Vec<FolderAnswer>>, PlanError> {
    caller.require(Grant::Write)?;
    if rows.deletes() {
        caller.require(Grant::Delete)?;
    }

    let held_count = account.folders().alive_count();
    let mut after = account;
    let mut writes = Writes::default();
    let mut answers = Vec::new();
    let mut counted = BTreeSet::new();
    for (row, folder_row) in rows.rows().iter().enumerate() {
        let planned = folder_row.planned(&after, caller, seed, row)?;

        after = after.with_writes(planned.writes());
        writes = writes.merge(planned.writes().clone());
        answers.push(planned.receipt().clone());
        counted.extend(planned.counted());
    }

    let after_count = after.folders().alive_count();
    if after_count > Folders::MAX_FOLDERS && after_count > held_count {
        return Err(PlanError::FolderCapacity {
            after: after_count,
            max: Folders::MAX_FOLDERS,
        });
    }

    Ok(Planned::new(writes, answers).with_counted(counted))
}

#[cfg(test)]
mod tests {
    use crate::errors::{PlanRefusal, Refusal};
    use crate::folders::FolderName;
    use crate::ids::{AccountId, Entropy, FracKey, RequestId, StepId};
    use crate::records::{Branch, Life, Meta, Parent, Step, Tree};
    use crate::roadmap::Roadmap;
    use crate::time::Stamp;

    use super::*;

    fn tree(id: &str) -> TreeId {
        TreeId::new(id).unwrap()
    }

    fn folder(id: &str) -> FolderId {
        FolderId::new(id).unwrap()
    }

    fn sent(text: &str) -> SentFolderName {
        SentFolderName::new(text).unwrap()
    }

    fn seed() -> IdSeed {
        IdSeed::new(
            &AccountId::new("John Doe"),
            Some(&RequestId::new("req-1").unwrap()),
            Entropy::new([0; 16]),
        )
    }

    fn owner() -> Caller {
        Caller::new(
            AccountId::new("John Doe"),
            &[Grant::Read, Grant::Write, Grant::Delete],
        )
    }

    fn folders() -> Folders {
        let born = |millis: u64| RecordStamp::Minted(Stamp::new(millis, 0, "r_aaaaaaaaaaaa"));

        Folders::new(vec![
            Folder::new(
                folder("f_0000000000000001"),
                born(1000),
                FolderName::new("Work"),
            ),
            Folder::new(
                folder("f_0000000000000002"),
                born(2000),
                FolderName::new("work"),
            ),
            Folder::new(
                folder("f_0000000000000003"),
                born(3000),
                FolderName::new("Reading"),
            ),
            Folder::new(
                folder("f_0000000000000004"),
                born(4000),
                FolderName::new("Old"),
            )
            .with_present(false),
        ])
        .unwrap()
    }

    fn account() -> Account {
        let root = tree("t_0000000000000001");
        let subtree = tree("t_0000000000000002");
        let big_task = StepId::new("Big task").unwrap();
        let roadmap = |id: TreeId, title: &str, steps: Vec<Step>| {
            Roadmap::new(
                id,
                Some(Meta::new(title.to_owned())),
                steps,
                vec![],
                vec![],
                vec![],
                vec![],
            )
            .unwrap()
        };
        let owning = Step::new(big_task.clone(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped)));

        let trees = vec![
            Tree::new(root, None).with_folder(Some(folder("f_0000000000000001"))),
            Tree::new(subtree, Some(Parent::new(root, big_task))),
            Tree::new(tree("t_0000000000000003"), None)
                .with_folder(Some(folder("f_0000000000000002"))),
            Tree::new(tree("t_0000000000000004"), None)
                .with_folder(Some(folder("f_0000000000000004"))),
        ];
        let roadmaps = vec![
            roadmap(root, "Original", vec![owning]),
            roadmap(subtree, "", vec![]),
            roadmap(tree("t_0000000000000003"), "Other", vec![]),
            roadmap(tree("t_0000000000000004"), "Loose", vec![]),
        ];

        Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap().with_folders(folders())
    }

    fn folder_writes(
        planned: &Planned<Vec<FolderAnswer>>,
    ) -> Vec<(FolderId, bool, &str, &str, Vec<FolderRegister>)> {
        planned
            .writes()
            .account()
            .folders()
            .writes()
            .into_iter()
            .map(|write| {
                let written = write.record();
                let registers = write.registers().iter().copied().collect();
                (
                    written.id(),
                    written.present(),
                    written.name().text(),
                    written.guide(),
                    registers,
                )
            })
            .collect()
    }

    fn tree_writes(planned: &Planned<Vec<FolderAnswer>>) -> Vec<(TreeId, bool, Option<FolderId>)> {
        planned
            .writes()
            .account()
            .trees()
            .writes()
            .into_iter()
            .map(|write| {
                (
                    write.record().id(),
                    write.record().present(),
                    write.record().folder(),
                )
            })
            .collect()
    }

    #[test]
    fn rows_apply_in_order_so_one_call_creates_renames_and_files() {
        let created = folder("f_ec71b73708aec3bb");
        let unguided = folder("f_d22d9f390ee6beca");
        let reading = folder("f_0000000000000003");
        let rows = FolderRows::new(vec![
            FolderRow::Create(NewFolder::new(
                sent(" Big tasks "),
                Some(GuideText::new("Weekly.").unwrap()),
            )),
            FolderRow::Create(NewFolder::new(sent("Small tasks"), None)),
            FolderRow::Change(FolderEdit::new(reading, Some(sent("Reading list")), None)),
            FolderRow::File {
                tree: tree("t_0000000000000004"),
                filing: Filing::Into(reading),
            },
            FolderRow::File {
                tree: tree("t_0000000000000001"),
                filing: Filing::Into(folder("f_0000000000000002")),
            },
        ])
        .unwrap();

        let planned = plan(account(), &owner(), &seed(), &rows).unwrap();

        assert_eq!(
            planned.receipt(),
            &[
                FolderAnswer::Created(created),
                FolderAnswer::Created(unguided),
                FolderAnswer::Changed {
                    folder: reading,
                    unchanged: false
                },
                FolderAnswer::Filed {
                    tree: tree("t_0000000000000004"),
                    unchanged: false
                },
                FolderAnswer::Filed {
                    tree: tree("t_0000000000000001"),
                    unchanged: false
                },
            ]
        );
        assert_eq!(
            folder_writes(&planned),
            [
                (
                    reading,
                    true,
                    "Reading list",
                    "",
                    vec![FolderRegister::Name]
                ),
                (
                    unguided,
                    true,
                    "Small tasks",
                    "",
                    vec![FolderRegister::Life, FolderRegister::Name]
                ),
                (
                    created,
                    true,
                    "Big tasks",
                    "Weekly.",
                    vec![
                        FolderRegister::Life,
                        FolderRegister::Name,
                        FolderRegister::Guide
                    ]
                ),
            ]
        );
        assert_eq!(
            tree_writes(&planned),
            [
                (
                    tree("t_0000000000000001"),
                    true,
                    Some(folder("f_0000000000000002"))
                ),
                (tree("t_0000000000000004"), true, Some(reading)),
            ]
        );
    }

    #[test]
    fn a_rename_writes_every_twin_a_guide_only_the_eldest_and_an_edit_of_held_values_nothing_and_out_leaves_a_dead_folder()
     {
        let work = folder("f_0000000000000001");
        let twin = folder("f_0000000000000002");
        let reading = folder("f_0000000000000003");
        let rows = FolderRows::new(vec![
            FolderRow::Change(FolderEdit::new(
                twin,
                Some(sent("WORK")),
                Some(GuideText::new("Deep.").unwrap()),
            )),
            FolderRow::Change(FolderEdit::new(
                reading,
                Some(sent("Reading")),
                Some(GuideText::new("").unwrap()),
            )),
            FolderRow::File {
                tree: tree("t_0000000000000003"),
                filing: Filing::Into(twin),
            },
            FolderRow::File {
                tree: tree("t_0000000000000004"),
                filing: Filing::Out,
            },
        ])
        .unwrap();

        let planned = plan(account(), &owner(), &seed(), &rows).unwrap();

        assert_eq!(
            planned.receipt(),
            &[
                FolderAnswer::Changed {
                    folder: twin,
                    unchanged: false
                },
                FolderAnswer::Changed {
                    folder: reading,
                    unchanged: true
                },
                FolderAnswer::Filed {
                    tree: tree("t_0000000000000003"),
                    unchanged: true
                },
                FolderAnswer::Filed {
                    tree: tree("t_0000000000000004"),
                    unchanged: false
                },
            ]
        );
        assert_eq!(
            tree_writes(&planned),
            [(tree("t_0000000000000004"), true, None)]
        );
        assert_eq!(
            folder_writes(&planned),
            [
                (
                    work,
                    true,
                    "WORK",
                    "Deep.",
                    vec![FolderRegister::Name, FolderRegister::Guide]
                ),
                (twin, true, "WORK", "", vec![FolderRegister::Name]),
            ]
        );
    }

    #[test]
    fn a_deletion_takes_the_twins_and_exactly_the_roadmaps_named_and_an_ungroup_only_the_folders() {
        let work = folder("f_0000000000000001");
        let twin = folder("f_0000000000000002");
        let root = tree("t_0000000000000001");
        let deletion = FolderRows::new(vec![
            FolderRow::Delete(FolderDeletion::new(twin, BTreeSet::from([root]))),
            FolderRow::Delete(FolderDeletion::new(work, BTreeSet::from([root]))),
        ])
        .unwrap();
        let ungroup = FolderRows::new(vec![FolderRow::Ungroup(work)]).unwrap();

        let deleted = plan(account(), &owner(), &seed(), &deletion).unwrap();
        let ungrouped = plan(account(), &owner(), &seed(), &ungroup).unwrap();

        let after = account().with_writes(deleted.writes());

        assert_eq!(
            deleted.receipt(),
            &[
                FolderAnswer::Deleted {
                    folders: vec![work, twin],
                    removal: RoadmapRemoval::new(&account(), vec![root]),
                },
                FolderAnswer::Deleted {
                    folders: vec![],
                    removal: RoadmapRemoval::new(&after, vec![]),
                },
            ]
        );
        assert_eq!(RoadmapRemoval::new(&account(), vec![root]).subtrees(), 1);
        assert_eq!(tree_writes(&deleted), [(root, false, Some(work))]);
        assert_eq!(
            folder_writes(&deleted),
            [
                (work, false, "Work", "", vec![FolderRegister::Life]),
                (twin, false, "work", "", vec![FolderRegister::Life]),
            ]
        );
        assert_eq!(after.folder(tree("t_0000000000000003")), None);
        assert_eq!(folder_writes(&ungrouped), folder_writes(&deleted));
        assert_eq!(tree_writes(&ungrouped), []);
    }

    #[test]
    fn folder_rows_are_refused_past_their_count_on_a_name_held_on_a_subtree_a_dead_folder_a_roadmap_outside_and_a_spent_id()
     {
        let work = folder("f_0000000000000001");
        let reading = folder("f_0000000000000003");
        let old = folder("f_0000000000000004");
        let one_row = |row: FolderRow| {
            plan(
                account(),
                &owner(),
                &seed(),
                &FolderRows::new(vec![row]).unwrap(),
            )
        };
        let spent = Folder::new(
            folder("f_ec71b73708aec3bb"),
            RecordStamp::Unstamped,
            FolderName::new("Spent"),
        )
        .with_present(false);
        let spending = account().with_folders(Folders::new(vec![spent]).unwrap());

        let refused = [
            FolderRows::new(vec![]).map(|_| ()),
            FolderRows::new((0..201).map(|_| FolderRow::Ungroup(work)).collect()).map(|_| ()),
            FolderRows::new(vec![FolderRow::Change(FolderEdit::new(work, None, None))]).map(|_| ()),
            one_row(FolderRow::Create(NewFolder::new(sent("reading "), None))).map(|_| ()),
            one_row(FolderRow::Change(FolderEdit::new(
                reading,
                Some(sent(" WORK")),
                None,
            )))
            .map(|_| ()),
            one_row(FolderRow::File {
                tree: tree("t_0000000000000002"),
                filing: Filing::Into(reading),
            })
            .map(|_| ()),
            one_row(FolderRow::File {
                tree: tree("t_0000000000000004"),
                filing: Filing::Into(old),
            })
            .map(|_| ()),
            one_row(FolderRow::Change(FolderEdit::new(
                old,
                Some(sent("Big tasks")),
                None,
            )))
            .map(|_| ()),
            one_row(FolderRow::Delete(FolderDeletion::new(
                work,
                BTreeSet::from([tree("t_0000000000000004")]),
            )))
            .map(|_| ()),
            one_row(FolderRow::Delete(FolderDeletion::new(
                work,
                BTreeSet::from([tree("t_0000000000000002")]),
            )))
            .map(|_| ()),
            plan(
                account(),
                &Caller::new(AccountId::new("John Doe"), &[Grant::Read, Grant::Write]),
                &seed(),
                &FolderRows::new(vec![FolderRow::Ungroup(work)]).unwrap(),
            )
            .map(|_| ()),
            plan(
                spending,
                &owner(),
                &seed(),
                &FolderRows::new(vec![FolderRow::Create(NewFolder::new(
                    sent("Big tasks"),
                    None,
                ))])
                .unwrap(),
            )
            .map(|_| ()),
        ];

        assert_eq!(
            refused,
            [
                Err(PlanError::RowCount {
                    list: RowList::FolderRows,
                    rows: 0,
                    max_rows: 200
                }),
                Err(PlanError::RowCount {
                    list: RowList::FolderRows,
                    rows: 201,
                    max_rows: 200
                }),
                Err(PlanError::FolderRowSetsNothing {
                    row: 0,
                    folder: work
                }),
                Err(PlanError::FolderNameTaken {
                    name: "reading".to_owned(),
                    holder: reading,
                    holder_name: "Reading".to_owned()
                }),
                Err(PlanError::FolderNameTaken {
                    name: "WORK".to_owned(),
                    holder: work,
                    holder_name: "Work".to_owned()
                }),
                Err(PlanError::Refused(PlanRefusal::Rule(Refusal::NotARoot {
                    tree: tree("t_0000000000000002"),
                    place: Parent::new(
                        tree("t_0000000000000001"),
                        StepId::new("Big task").unwrap()
                    ),
                    root: tree("t_0000000000000001"),
                    write: RootWrite::Folder,
                }))),
                Err(PlanError::NoSuchFolder { folder: old }),
                Err(PlanError::NoSuchFolder { folder: old }),
                Err(PlanError::NotInFolder {
                    tree: tree("t_0000000000000004"),
                    folder: work
                }),
                Err(PlanError::Refused(PlanRefusal::Rule(Refusal::NotARoot {
                    tree: tree("t_0000000000000002"),
                    place: Parent::new(
                        tree("t_0000000000000001"),
                        StepId::new("Big task").unwrap()
                    ),
                    root: tree("t_0000000000000001"),
                    write: RootWrite::Folder,
                }))),
                Err(PlanError::NotGranted {
                    grant: Grant::Delete
                }),
                Err(PlanError::FolderIdTaken {
                    folder: folder("f_ec71b73708aec3bb")
                }),
            ]
        );
    }

    #[test]
    fn a_gone_folder_answers_no_folders_yet_refuses_a_named_roadmap_that_still_stands() {
        let work = folder("f_0000000000000001");
        let old = folder("f_0000000000000004");
        let root = tree("t_0000000000000001");
        let subtree = tree("t_0000000000000002");
        let ungroup_then_delete = FolderRows::new(vec![
            FolderRow::Ungroup(work),
            FolderRow::Delete(FolderDeletion::new(work, BTreeSet::from([root]))),
        ])
        .unwrap();
        let gone_rows = FolderRows::new(vec![
            FolderRow::Ungroup(old),
            FolderRow::Delete(FolderDeletion::new(old, BTreeSet::new())),
        ])
        .unwrap();
        let gone_subtree = FolderRows::new(vec![FolderRow::Delete(FolderDeletion::new(
            old,
            BTreeSet::from([subtree]),
        ))])
        .unwrap();

        let kept = plan(account(), &owner(), &seed(), &ungroup_then_delete).map(|_| ());
        let gone = plan(account(), &owner(), &seed(), &gone_rows).unwrap();
        let subtree_named = plan(account(), &owner(), &seed(), &gone_subtree).map(|_| ());

        assert_eq!(
            kept,
            Err(PlanError::NotInFolder {
                tree: root,
                folder: work
            })
        );
        assert_eq!(
            gone.receipt(),
            &[
                FolderAnswer::Ungrouped { folders: vec![] },
                FolderAnswer::Deleted {
                    folders: vec![],
                    removal: RoadmapRemoval::new(&account(), vec![]),
                },
            ]
        );
        assert_eq!(gone.writes(), &Writes::default());
        assert_eq!(
            subtree_named,
            Err(PlanError::Refused(PlanRefusal::Rule(Refusal::NotARoot {
                tree: subtree,
                place: Parent::new(root, StepId::new("Big task").unwrap()),
                root,
                write: RootWrite::Folder,
            })))
        );
    }

    #[test]
    fn the_folder_cap_holds_on_what_the_whole_call_leaves_and_never_refuses_a_call_that_adds_none()
    {
        let filled = |count: usize| {
            let folders: Vec<Folder> = (0..count)
                .map(|index| {
                    Folder::new(
                        FolderId::new(&format!("f_{index:016x}")).unwrap(),
                        RecordStamp::Unstamped,
                        FolderName::new(&format!("Folder {index}")),
                    )
                })
                .collect();
            account().with_folders(Folders::new(folders).unwrap())
        };
        let first = folder("f_0000000000000000");
        let create = || FolderRow::Create(NewFolder::new(sent("Big tasks"), None));
        let rows = |rows: Vec<FolderRow>| FolderRows::new(rows).unwrap();

        let create_then_ungroup = rows(vec![create(), FolderRow::Ungroup(first)]);
        let ungroup_then_create = rows(vec![FolderRow::Ungroup(first), create()]);
        let create_alone = rows(vec![create()]);

        let answers = [
            plan(filled(199), &owner(), &seed(), &create_alone).map(|_| ()),
            plan(filled(200), &owner(), &seed(), &create_then_ungroup).map(|_| ()),
            plan(filled(200), &owner(), &seed(), &ungroup_then_create).map(|_| ()),
            plan(filled(201), &owner(), &seed(), &ungroup_then_create).map(|_| ()),
            plan(filled(200), &owner(), &seed(), &create_alone).map(|_| ()),
        ];
        let most_rows = FolderRows::new(vec![FolderRow::Ungroup(first); 200]);

        assert_eq!(
            answers,
            [
                Ok(()),
                Ok(()),
                Ok(()),
                Ok(()),
                Err(PlanError::FolderCapacity {
                    after: 201,
                    max: 200
                }),
            ]
        );
        assert_eq!(most_rows.map(|rows| rows.rows().len()), Ok(200));
    }
}
