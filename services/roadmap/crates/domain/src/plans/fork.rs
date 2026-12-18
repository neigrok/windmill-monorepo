use std::collections::BTreeMap;

use crate::account::{Account, Standing};
use crate::errors::{PlanError, RootWrite};
use crate::ids::{IdSeed, TreeId};
use crate::intent::{
    AccountWrites, EdgeRegister, KindRegister, MetaRegister, OverlayWrites, PointerRegister,
    RoadmapWrites, StepRegister, TreeRegister, Write, Writes,
};
use crate::plans::planned::{Caller, Grant, Planned};
use crate::records::{Branch, Edge, Kind, Life, Meta, Parent, Pointer, Step, Tree};
use crate::roadmap::Roadmap;
use crate::time::RecordStamp;
use crate::values::TreeTitle;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkRequest {
    source: TreeId,
    id: Option<TreeId>,
    title: Option<TreeTitle>,
}

impl ForkRequest {
    pub fn new(source: TreeId) -> ForkRequest {
        ForkRequest {
            source,
            id: None,
            title: None,
        }
    }

    pub fn with_id(self, id: TreeId) -> ForkRequest {
        ForkRequest {
            id: Some(id),
            ..self
        }
    }

    pub fn with_title(self, title: TreeTitle) -> ForkRequest {
        ForkRequest {
            title: Some(title),
            ..self
        }
    }

    pub fn source(&self) -> TreeId {
        self.source
    }

    pub fn id(&self) -> Option<TreeId> {
        self.id
    }

    pub fn title(&self) -> Option<&TreeTitle> {
        self.title.as_ref()
    }
}

pub struct ForkedBranch<'a> {
    source: &'a Account,
    root: TreeId,
    copies: BTreeMap<TreeId, TreeId>,
    depths: BTreeMap<TreeId, usize>,
    owns_source: bool,
}

impl<'a> ForkedBranch<'a> {
    pub fn new(
        source: &'a Account,
        origin: TreeId,
        root: TreeId,
        seed: &IdSeed,
        owns_source: bool,
    ) -> ForkedBranch<'a> {
        let depths: BTreeMap<TreeId, usize> = source
            .trees()
            .into_iter()
            .filter_map(|tree| match source.standing(tree.id()) {
                Standing::Stands { root, depth } if root == origin => Some((tree.id(), depth)),
                Standing::Stands { .. } | Standing::Hidden | Standing::Unknown => None,
            })
            .collect();
        let copies = depths
            .keys()
            .map(|&tree| {
                if tree == origin {
                    return (tree, root);
                }

                (tree, seed.copy(tree))
            })
            .collect();

        ForkedBranch {
            source,
            root,
            copies,
            depths,
            owns_source,
        }
    }

    pub fn copies(&self) -> &BTreeMap<TreeId, TreeId> {
        &self.copies
    }

    pub fn copied_place(&self, place: &Parent) -> Parent {
        let Some(&holder) = self.copies.get(&place.tree()) else {
            unreachable!("a subtree of the branch sits in a roadmap of the branch");
        };

        Parent::new(holder, place.step().clone())
    }

    pub fn tree_write(&self, tree: &Tree) -> Write<Tree> {
        let Some(&copy) = self.copies.get(&tree.id()) else {
            unreachable!("a fork writes the trees of its branch alone");
        };
        let Some(place) = tree.parent() else {
            return Write::new(Tree::new(copy, None), &[TreeRegister::Life]);
        };

        let copied = Tree::new(copy, Some(self.copied_place(place)));
        Write::new(copied, &[TreeRegister::Life, TreeRegister::Parent])
    }

    pub fn roadmap_writes(
        &self,
        tree: &Tree,
        roadmap: &Roadmap,
        root_title: &str,
    ) -> RoadmapWrites {
        let mut writes = RoadmapWrites::default();

        for kind in roadmap.kinds().iter().filter(|kind| kind.present()) {
            let mut copied = Kind::new(kind.id().clone(), RecordStamp::Unstamped)
                .with_hue(kind.hue())
                .with_label(kind.label().to_owned())
                .with_description(kind.description().to_owned());
            let mut registers = vec![
                KindRegister::Life,
                KindRegister::Hue,
                KindRegister::Label,
                KindRegister::Description,
            ];

            if let Some(ord) = kind.ord() {
                copied = copied.with_ord(ord.clone());
                registers.push(KindRegister::Ord);
            }

            writes.add_kind(Write::new(copied, &registers));
        }

        for step in roadmap.steps() {
            writes.add_step(self.step_write(tree.id(), step));
        }

        for edge in roadmap.edges().iter().filter(|edge| edge.present()) {
            let copied = Edge::new(edge.from().clone(), edge.to().clone());
            writes.add_edge(Write::new(copied, &[EdgeRegister::Life]));
        }

        writes.add_meta(self.meta_write(tree, roadmap, root_title));
        writes
    }

    pub fn step_write(&self, tree: TreeId, step: &Step) -> Write<Step> {
        let mut copied = Step::new(step.id().clone(), RecordStamp::Unstamped)
            .with_present(step.present())
            .with_label(step.label().to_owned())
            .with_icon(step.icon().to_owned());
        let mut registers = vec![StepRegister::Life, StepRegister::Label, StepRegister::Icon];

        if let Some(ord) = step.ord() {
            copied = copied.with_ord(ord.clone());
            registers.push(StepRegister::Ord);
        }

        if !step.description().is_empty() {
            copied = copied.with_description(step.description().to_owned());
            registers.push(StepRegister::Description);
        }

        if !step.links().is_empty() {
            copied = copied.with_links(step.links().to_vec());
            registers.push(StepRegister::Links);
        }

        if let Some(color) = step.written_color() {
            copied = copied.with_color(color);
            registers.push(StepRegister::Color);
        }

        let owned = self.source.owned_subtree(tree, step.id());
        if let Some(&subtree) = owned.and_then(|owned| self.copies.get(&owned)) {
            copied = copied.with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped)));
            registers.push(StepRegister::Branch);
        }

        Write::new(copied, &registers)
    }

    pub fn meta_write(&self, tree: &Tree, roadmap: &Roadmap, root_title: &str) -> Write<Meta> {
        let held = roadmap.meta().cloned().unwrap_or_else(|| Meta::new(String::new()));
        let inherited = !held.guide().is_empty() && (!self.owns_source || held.guide_inherited());
        let mut registers = vec![
            MetaRegister::Title,
            MetaRegister::Guide,
            MetaRegister::GuideInherited,
            MetaRegister::ForkedFrom,
        ];

        let Some(place) = tree.parent() else {
            let copied = Meta::new(root_title.to_owned())
                .with_guide(held.guide().to_owned())
                .with_guide_inherited(inherited)
                .with_forked_from(Some(tree.id()));
            return Write::new(copied, &registers);
        };

        let Some(&depth) = self.depths.get(&tree.id()) else {
            unreachable!("a fork describes the trees of its branch alone");
        };
        let copied = Meta::new(held.title().to_owned())
            .with_guide(held.guide().to_owned())
            .with_guide_inherited(inherited)
            .with_forked_from(Some(tree.id()))
            .with_root(Some(self.root))
            .with_parent(Some(self.copied_place(place)))
            .with_depth(depth);
        registers.extend([
            MetaRegister::Root,
            MetaRegister::Parent,
            MetaRegister::Depth,
        ]);
        Write::new(copied, &registers)
    }

    pub fn overlay_writes(&self, roadmap: &Roadmap) -> OverlayWrites {
        let mut writes = OverlayWrites::default();
        if !self.owns_source {
            return writes;
        }

        for pointer in roadmap.pointers().into_iter().filter(|pointer| pointer.present()) {
            let opens = self.copies.get(&pointer.opens()).copied().unwrap_or(pointer.opens());
            let copied = Pointer::new(pointer.step().clone(), opens, RecordStamp::Unstamped);
            writes.add_pointer(Write::new(
                copied,
                &[PointerRegister::Life, PointerRegister::Opens],
            ));
        }

        writes
    }

    pub fn writes(&self, root_title: &str) -> Writes {
        let mut account_writes = AccountWrites::default();
        let mut writes = Writes::default();
        for tree in self.source.trees() {
            let Some(&copy) = self.copies.get(&tree.id()) else {
                continue;
            };
            account_writes.add_tree(self.tree_write(tree));

            let Some(roadmap) = self.source.roadmap(tree.id()) else {
                continue;
            };
            let roadmap_writes = self.roadmap_writes(tree, roadmap, root_title);
            let overlay_writes = self.overlay_writes(roadmap);
            writes = writes.merge(Writes::new(copy, roadmap_writes, overlay_writes));
        }

        writes.with_account(account_writes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forked {
    tree: TreeId,
    copies: BTreeMap<TreeId, TreeId>,
}

impl Forked {
    pub fn new(tree: TreeId, copies: BTreeMap<TreeId, TreeId>) -> Forked {
        Forked { tree, copies }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn copies(&self) -> &BTreeMap<TreeId, TreeId> {
        &self.copies
    }
}

pub fn plan(
    source: &Account,
    forker: &Account,
    grants: &[Grant],
    seed: &IdSeed,
    request: &ForkRequest,
) -> Result<Planned<Forked>, PlanError> {
    let caller = Caller::new(forker.owner().clone(), grants);
    caller.require(Grant::Write)?;

    let origin = request.source();
    let roadmap = caller.readable_roadmap(source, origin)?;
    let Some(origin_record) = source.tree(origin) else {
        return Err(PlanError::NoSuchTree { tree: origin });
    };
    source.branches().refuse_subtree(origin_record, RootWrite::Fork).map_err(PlanError::from)?;

    let root = request.id().unwrap_or_else(|| seed.copy(origin));
    let owns_source = forker.owner() == source.owner();
    let branch = ForkedBranch::new(source, origin, root, seed, owns_source);
    let derived_at_root =
        branch.copies().iter().any(|(&tree, &copy)| tree != origin && copy == root);
    if derived_at_root {
        return Err(PlanError::TreeIdTaken { tree: root });
    }

    if let Some(&held) = branch.copies().values().find(|&&copy| forker.tree(copy).is_some()) {
        return Err(PlanError::TreeIdTaken { tree: held });
    }

    let title = match request.title() {
        Some(asked) => asked.as_str(),
        None => roadmap.meta().map_or("", Meta::title),
    };
    let writes = branch.writes(title);
    let forked = Forked::new(root, branch.copies().clone());
    Ok(Planned::new(writes, forked))
}

#[cfg(test)]
mod tests {
    use crate::errors::{PlanRefusal, Refusal};
    use crate::ids::{AccountId, Entropy, FracKey, KindId, RequestId, StepId};
    use crate::records::{Hue, Link, MarkStatus, Visibility};

    use super::*;

    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    fn tree(id: &str) -> TreeId {
        TreeId::new(id).unwrap()
    }

    fn seed(caller: &str) -> IdSeed {
        IdSeed::new(
            &AccountId::new(caller),
            Some(&RequestId::new("req-1").unwrap()),
            Entropy::new([0; 16]),
        )
    }

    fn janes_account(reach: Visibility) -> Account {
        let root = tree("t_0000000000000001");
        let subtree = tree("t_0000000000000002");
        let other = tree("t_0000000000000003");
        let new_step =
            |id: &str| Step::new(step(id), RecordStamp::Unstamped).with_ord(FracKey::new("a0"));
        let opening =
            |id: &str, opens: TreeId| Pointer::new(step(id), opens, RecordStamp::Unstamped);

        let steps = vec![
            new_step("Big task")
                .with_status(Some(MarkStatus::Complete))
                .with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped))),
            new_step("Small task")
                .with_color(Hue::Gold)
                .with_description("Weekly.".to_owned())
                .with_links(vec![Link::new(
                    "https://example.com".to_owned(),
                    "Example".to_owned(),
                )]),
            new_step("Lost task").with_present(false),
        ];
        let edges = vec![
            Edge::new(step("Big task"), step("Small task")),
            Edge::new(step("Small task"), step("Lost task")).with_present(false),
        ];
        let kinds = vec![
            Kind::new(KindId::new("build").unwrap(), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a0"))
                .with_hue(Hue::Olive)
                .with_label("Build".to_owned()),
            Kind::new(KindId::new("learn").unwrap(), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a1"))
                .with_hue(Hue::Gold)
                .with_present(false),
        ];
        let root_meta =
            Meta::new("Original".to_owned()).with_guide("Slowly.".to_owned()).with_reach(reach);
        let pointers = vec![
            opening("Small task", other),
            opening("Lost task", other).with_present(false),
        ];
        let held = Roadmap::new(root, Some(root_meta), steps, edges, kinds, vec![], pointers);

        let subtree_meta = Meta::new("Inner".to_owned())
            .with_root(Some(root))
            .with_parent(Some(Parent::new(root, step("Big task"))))
            .with_reach(reach);
        let below = Roadmap::new(
            subtree,
            Some(subtree_meta),
            vec![new_step("Inner task")],
            vec![],
            vec![],
            vec![],
            vec![opening("Inner task", root)],
        );

        let elsewhere = Roadmap::new(
            other,
            Some(Meta::new("Other".to_owned())),
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        );

        Account::new(
            AccountId::new("Jane Doe"),
            vec![
                Tree::new(root, None),
                Tree::new(subtree, Some(Parent::new(root, step("Big task")))),
                Tree::new(other, None),
            ],
            vec![held.unwrap(), below.unwrap(), elsewhere.unwrap()],
        )
        .unwrap()
    }

    fn johns_account() -> Account {
        Account::new(AccountId::new("John Doe"), vec![], vec![]).unwrap()
    }

    #[test]
    fn a_reader_forks_a_public_branch_into_copies_its_request_names_without_marks_or_pointers() {
        let source = janes_account(Visibility::Public);
        let grants = [Grant::Read, Grant::Write];
        let root_copy = tree("t_94ab180749bd289a");
        let subtree_copy = tree("t_6dd47fe2ce551ffd");

        let planned = plan(
            &source,
            &johns_account(),
            &grants,
            &seed("John Doe"),
            &ForkRequest::new(tree("t_0000000000000001")),
        )
        .unwrap();

        let after = johns_account().with_writes(planned.writes());
        let steps: Vec<_> = planned
            .writes()
            .roadmap(root_copy)
            .into_iter()
            .flat_map(|writes| writes.steps().writes())
            .map(|write| {
                let copied = write.record();
                let registers = write.registers().iter().copied().collect();
                (
                    copied.id().as_str(),
                    copied.present(),
                    copied.branch().map(Branch::tree),
                    copied.status(),
                    registers,
                )
            })
            .collect();
        let kinds: Vec<&str> = planned
            .writes()
            .roadmap(root_copy)
            .into_iter()
            .flat_map(|writes| writes.kinds().writes())
            .map(|write| write.record().id().as_str())
            .collect();
        let edges: Vec<(&str, &str)> = planned
            .writes()
            .roadmap(root_copy)
            .into_iter()
            .flat_map(|writes| writes.edges().writes())
            .map(|write| (write.record().from().as_str(), write.record().to().as_str()))
            .collect();
        let metas: Vec<_> = [root_copy, subtree_copy]
            .into_iter()
            .filter_map(|copy| after.roadmap(copy).and_then(Roadmap::meta))
            .map(|meta| {
                (
                    meta.title(),
                    meta.guide(),
                    meta.guide_inherited(),
                    meta.forked_from(),
                    meta.root(),
                    meta.depth(),
                )
            })
            .collect();
        let copied_records = [
            steps.len(),
            planned
                .writes()
                .overlay(root_copy)
                .map_or(0, |overlay| overlay.pointers().writes().len()),
            planned
                .writes()
                .overlay(subtree_copy)
                .map_or(0, |overlay| overlay.pointers().writes().len()),
        ];

        let plain = vec![
            StepRegister::Life,
            StepRegister::Label,
            StepRegister::Icon,
            StepRegister::Ord,
        ];
        let with_branch = [plain.clone(), vec![StepRegister::Branch]].concat();
        let with_texts = vec![
            StepRegister::Life,
            StepRegister::Label,
            StepRegister::Icon,
            StepRegister::Color,
            StepRegister::Ord,
            StepRegister::Description,
            StepRegister::Links,
        ];

        assert_eq!(
            planned.receipt(),
            &Forked::new(
                root_copy,
                BTreeMap::from([
                    (tree("t_0000000000000001"), root_copy),
                    (tree("t_0000000000000002"), subtree_copy),
                ])
            )
        );
        assert_eq!(
            steps,
            [
                ("Big task", true, Some(subtree_copy), None, with_branch),
                ("Lost task", false, None, None, plain),
                ("Small task", true, None, None, with_texts),
            ]
        );
        assert_eq!(kinds, ["build"]);
        assert_eq!(edges, [("Big task", "Small task")]);
        assert_eq!(
            metas,
            [
                (
                    "Original",
                    "Slowly.",
                    true,
                    Some(tree("t_0000000000000001")),
                    None,
                    0
                ),
                (
                    "Inner",
                    "",
                    false,
                    Some(tree("t_0000000000000002")),
                    Some(root_copy),
                    1
                ),
            ]
        );
        assert_eq!(copied_records, [3, 0, 0]);
        assert_eq!(
            after.standing(subtree_copy),
            Standing::Stands {
                root: root_copy,
                depth: 1
            }
        );
        assert_eq!(after.folder(root_copy).map(|folder| folder.id()), None);
    }

    #[test]
    fn the_owner_forks_with_its_pointers_reopened_on_the_copies_and_its_guide_kept_its_own() {
        let source = janes_account(Visibility::Private);
        let grants = [Grant::Read, Grant::Write];
        let root_copy = tree("t_1623d295ae71b8d3");
        let subtree_copy = tree("t_336965db91f53538");

        let planned = plan(
            &source,
            &source,
            &grants,
            &seed("Jane Doe"),
            &ForkRequest::new(tree("t_0000000000000001")),
        )
        .unwrap();

        let pointers: Vec<(TreeId, &str, TreeId)> = [root_copy, subtree_copy]
            .into_iter()
            .flat_map(|copy| {
                planned
                    .writes()
                    .overlay(copy)
                    .into_iter()
                    .flat_map(|overlay| overlay.pointers().writes())
                    .map(move |write| {
                        (copy, write.record().step().as_str(), write.record().opens())
                    })
            })
            .collect();
        let guide_inherited = planned
            .writes()
            .roadmap(root_copy)
            .and_then(RoadmapWrites::meta)
            .map(|write| write.record().guide_inherited());

        assert_eq!(
            pointers,
            [
                (root_copy, "Small task", tree("t_0000000000000003")),
                (subtree_copy, "Inner task", root_copy),
            ]
        );
        assert_eq!(guide_inherited, Some(false));
    }

    #[test]
    fn a_fork_takes_the_asked_id_and_title_and_is_refused_on_a_held_or_derived_id_a_subtree_and_a_private_source()
     {
        let root = tree("t_0000000000000001");
        let subtree = tree("t_0000000000000002");
        let asked = tree("t_00000000000000aa");
        let grants = [Grant::Read, Grant::Write];
        let request =
            ForkRequest::new(root).with_id(asked).with_title(TreeTitle::new("My copy").unwrap());
        let public = janes_account(Visibility::Public);

        let forked = plan(
            &public,
            &johns_account(),
            &grants,
            &seed("John Doe"),
            &request,
        )
        .unwrap();
        let holding = johns_account().with_writes(forked.writes());

        let subtree_copy = tree("t_6dd47fe2ce551ffd");
        let holding_subtree_copy = Account::new(
            AccountId::new("John Doe"),
            vec![Tree::new(subtree_copy, None)],
            vec![],
        )
        .unwrap();

        let title = holding.title(asked);
        let refused = [
            plan(&public, &holding, &grants, &seed("John Doe"), &request).map(|_| ()),
            plan(
                &public,
                &johns_account(),
                &grants,
                &seed("John Doe"),
                &ForkRequest::new(root).with_id(subtree_copy),
            )
            .map(|_| ()),
            plan(
                &public,
                &holding_subtree_copy,
                &grants,
                &seed("John Doe"),
                &ForkRequest::new(root),
            )
            .map(|_| ()),
            plan(
                &public,
                &johns_account(),
                &grants,
                &seed("John Doe"),
                &ForkRequest::new(subtree),
            )
            .map(|_| ()),
            plan(
                &janes_account(Visibility::Private),
                &johns_account(),
                &grants,
                &seed("John Doe"),
                &ForkRequest::new(root),
            )
            .map(|_| ()),
        ];

        assert_eq!(title, Some("My copy"));
        assert_eq!(
            refused,
            [
                Err(PlanError::TreeIdTaken { tree: asked }),
                Err(PlanError::TreeIdTaken { tree: subtree_copy }),
                Err(PlanError::TreeIdTaken { tree: subtree_copy }),
                Err(PlanError::Refused(PlanRefusal::Rule(Refusal::NotARoot {
                    tree: subtree,
                    place: Parent::new(root, step("Big task")),
                    root,
                    write: RootWrite::Fork,
                }))),
                Err(PlanError::NoSuchTree { tree: root }),
            ]
        );
    }
}
