use crate::account::Account;
use crate::errors::PlanError;
use crate::ids::{IdSeed, TreeId};
use crate::intent::{AccountWrites, MetaRegister, OverlayWrites, TreeRegister, Write, Writes};
use crate::plans::planned::{BornLegend, Caller, Filing, Grant, Planned};
use crate::records::{Meta, Tree};
use crate::values::TreeTitle;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewTree {
    title: TreeTitle,
    legend: BornLegend,
    folder: Filing,
}

impl NewTree {
    pub fn new(title: TreeTitle, legend: BornLegend) -> NewTree {
        NewTree {
            title,
            legend,
            folder: Filing::Out,
        }
    }

    pub fn with_folder(self, folder: Filing) -> NewTree {
        NewTree { folder, ..self }
    }

    pub fn title(&self) -> &TreeTitle {
        &self.title
    }

    pub fn legend(&self) -> &BornLegend {
        &self.legend
    }

    pub fn folder(&self) -> Filing {
        self.folder
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeCreated {
    tree: TreeId,
    legend: BornLegend,
}

impl TreeCreated {
    pub fn new(tree: TreeId, legend: BornLegend) -> TreeCreated {
        TreeCreated { tree, legend }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn legend(&self) -> &BornLegend {
        &self.legend
    }
}

pub fn plan(
    account: Account,
    caller: &Caller,
    seed: &IdSeed,
    new_tree: &NewTree,
) -> Result<Planned<TreeCreated>, PlanError> {
    caller.require(Grant::Write)?;

    let tree = seed.tree();
    if account.tree(tree).is_some() {
        return Err(PlanError::TreeIdTaken { tree });
    }

    let record = Tree::new(tree, None);
    let mut account_writes = AccountWrites::default();
    account_writes.add_tree(Write::new(record.clone(), &[TreeRegister::Life]));
    if let Some(filed) = new_tree.folder().tree_write(&account, &record)? {
        account_writes.add_tree(filed);
    }

    let meta = Meta::new(new_tree.title().as_str().to_owned());
    let mut roadmap_writes = new_tree.legend().kind_writes();
    roadmap_writes.add_meta(Write::new(meta, &[MetaRegister::Title]));

    let writes =
        Writes::new(tree, roadmap_writes, OverlayWrites::default()).with_account(account_writes);
    let created = TreeCreated::new(tree, new_tree.legend().clone());
    Ok(Planned::new(writes, created))
}

#[cfg(test)]
mod tests {
    use crate::account::Standing;
    use crate::folders::{Folder, FolderName, Folders};
    use crate::ids::{AccountId, Entropy, FolderId, FracKey, KindId, RequestId};
    use crate::intent::{KindRegister, RoadmapWrites};
    use crate::plans::planned::SentKind;
    use crate::records::{Hue, Kind};
    use crate::time::RecordStamp;
    use crate::values::{KindDescription, KindLabel};

    use super::*;

    fn seed(request: &str) -> IdSeed {
        IdSeed::new(
            &AccountId::new("John Doe"),
            Some(&RequestId::new(request).unwrap()),
            Entropy::new([0; 16]),
        )
    }

    fn empty_account() -> Account {
        Account::new(AccountId::new("John Doe"), vec![], vec![]).unwrap()
    }

    #[test]
    fn a_tree_is_born_under_the_id_its_request_names_with_its_title_and_the_genesis_legend() {
        let new_tree = NewTree::new(
            TreeTitle::new("Learn to sail").unwrap(),
            BornLegend::genesis(),
        );

        let planned = plan(
            empty_account(),
            &Caller::new(AccountId::new("John Doe"), &[Grant::Read, Grant::Write]),
            &seed("req-1"),
            &new_tree,
        )
        .unwrap();

        let tree = TreeId::new("t_70d118f439e6708f").unwrap();
        let planted: Vec<(&str, Hue, &str, &str, &str)> = planned
            .writes()
            .roadmap(tree)
            .map(RoadmapWrites::kinds)
            .into_iter()
            .flat_map(|kinds| kinds.writes())
            .map(|write| {
                let kind = write.record();
                (
                    kind.id().as_str(),
                    kind.hue(),
                    kind.label(),
                    kind.description(),
                    kind.ord().unwrap().as_str(),
                )
            })
            .collect();
        let after = empty_account().with_writes(planned.writes());

        assert_eq!(planned.receipt().tree(), tree);
        assert_eq!(
            planted,
            [
                ("build", Hue::Terracotta, "Build", "Things you make", "a0"),
                ("learn", Hue::Olive, "Learn", "Things you figure out", "a1"),
                (
                    "milestone",
                    Hue::Gold,
                    "Milestone",
                    "Moments that matter",
                    "a2"
                ),
            ]
        );
        assert_eq!(
            planned.writes().account().trees().get(&tree),
            Some(&Write::new(Tree::new(tree, None), &[TreeRegister::Life]))
        );
        assert_eq!(
            after.standing(tree),
            Standing::Stands {
                root: tree,
                depth: 0
            }
        );
        assert_eq!(after.title(tree), Some("Learn to sail"));
    }

    #[test]
    fn a_sent_legend_is_planted_alone_in_its_order_and_the_folder_named_files_the_root() {
        let folder = FolderId::new("f_0000000000000001").unwrap();
        let work = Folder::new(folder, RecordStamp::Unstamped, FolderName::new("Work"));
        let account = || empty_account().with_folders(Folders::new(vec![work.clone()]).unwrap());
        let legend = BornLegend::new(vec![
            SentKind::new(KindId::new("rest").unwrap(), Hue::Sky)
                .with_label(KindLabel::new("Rest").unwrap()),
            SentKind::new(KindId::new("race").unwrap(), Hue::Brick)
                .with_description(KindDescription::new("Race days").unwrap()),
        ])
        .unwrap();
        let new_tree =
            NewTree::new(TreeTitle::new("").unwrap(), legend).with_folder(Filing::Into(folder));

        let planned = plan(
            account(),
            &Caller::new(AccountId::new("John Doe"), &[Grant::Read, Grant::Write]),
            &seed("req-1"),
            &new_tree,
        )
        .unwrap();

        let tree = planned.receipt().tree();
        let kinds = planned.writes().roadmap(tree).map(RoadmapWrites::kinds).unwrap();
        let after = account().with_writes(planned.writes());

        assert_eq!(
            kinds.writes(),
            [
                &Write::new(
                    Kind::new(KindId::new("race").unwrap(), RecordStamp::Unstamped)
                        .with_ord(FracKey::new("a1"))
                        .with_hue(Hue::Brick)
                        .with_description("Race days".to_owned()),
                    &[
                        KindRegister::Life,
                        KindRegister::Hue,
                        KindRegister::Label,
                        KindRegister::Description,
                        KindRegister::Ord,
                    ],
                ),
                &Write::new(
                    Kind::new(KindId::new("rest").unwrap(), RecordStamp::Unstamped)
                        .with_ord(FracKey::new("a0"))
                        .with_hue(Hue::Sky)
                        .with_label("Rest".to_owned()),
                    &[
                        KindRegister::Life,
                        KindRegister::Hue,
                        KindRegister::Label,
                        KindRegister::Description,
                        KindRegister::Ord,
                    ],
                ),
            ]
        );
        assert_eq!(
            planned.writes().account().trees().get(&tree),
            Some(&Write::new(
                Tree::new(tree, None).with_folder(Some(folder)),
                &[TreeRegister::Life, TreeRegister::Folder]
            ))
        );
        assert_eq!(after.folder(tree).map(Folder::id), Some(folder));
    }

    #[test]
    fn a_legend_is_refused_empty_past_six_kinds_with_a_repeated_id_and_with_a_hue_twice() {
        let kind = |id: &str, hue: Hue| SentKind::new(KindId::new(id).unwrap(), hue);
        let seven: Vec<SentKind> = Hue::palette()
            .into_iter()
            .chain([Hue::Sky])
            .enumerate()
            .map(|(index, hue)| kind(&format!("kind-{index}"), hue))
            .collect();

        let refused = [
            BornLegend::new(vec![]),
            BornLegend::new(seven),
            BornLegend::new(vec![
                kind("rest", Hue::Sky),
                kind("race", Hue::Sky),
                kind("rest", Hue::Plum),
            ]),
            BornLegend::new(vec![kind("rest", Hue::Sky), kind("race", Hue::Sky)]),
        ];

        assert_eq!(
            refused,
            [
                Err(PlanError::EmptyLegend),
                Err(PlanError::RowCount {
                    list: crate::errors::RowList::Kinds,
                    rows: 7,
                    max_rows: 6
                }),
                Err(PlanError::RepeatedKind {
                    row: 2,
                    kind: KindId::new("rest").unwrap(),
                    first_row: 0
                }),
                Err(PlanError::HueTaken {
                    row: Some(1),
                    hue: Hue::Sky,
                    owner: KindId::new("rest").unwrap()
                }),
            ]
        );
    }

    #[test]
    fn a_tree_is_refused_without_the_write_grant_under_an_id_held_and_into_an_absent_folder() {
        let new_tree = NewTree::new(
            TreeTitle::new("Learn to sail").unwrap(),
            BornLegend::genesis(),
        );
        let held = TreeId::new("t_70d118f439e6708f").unwrap();
        let holding = Account::new(
            AccountId::new("John Doe"),
            vec![Tree::new(held, None).with_present(false)],
            vec![],
        )
        .unwrap();
        let absent = FolderId::new("f_00000000000000ff").unwrap();

        let refused = [
            plan(
                empty_account(),
                &Caller::new(AccountId::new("John Doe"), &[Grant::Read]),
                &seed("req-1"),
                &new_tree,
            )
            .map(|_| ()),
            plan(
                holding,
                &Caller::new(AccountId::new("John Doe"), &[Grant::Read, Grant::Write]),
                &seed("req-1"),
                &new_tree,
            )
            .map(|_| ()),
            plan(
                empty_account(),
                &Caller::new(AccountId::new("John Doe"), &[Grant::Read, Grant::Write]),
                &seed("req-1"),
                &new_tree.clone().with_folder(Filing::Into(absent)),
            )
            .map(|_| ()),
        ];

        assert_eq!(
            refused,
            [
                Err(PlanError::NotGranted {
                    grant: Grant::Write
                }),
                Err(PlanError::TreeIdTaken { tree: held }),
                Err(PlanError::NoSuchFolder { folder: absent }),
            ]
        );
    }
}
