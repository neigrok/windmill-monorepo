use std::collections::BTreeMap;

use crate::account::{Account, Standing};
use crate::errors::{Capacity, CopyId, ForkError};
use crate::ids::{IdSeed, TreeId, TreeSeq};
use crate::intent::{
    AccountWrites, EdgeRegister, KindRegister, MetaRegister, OverlayWrites, PointerRegister,
    RoadmapWrites, StepRegister, TreeRegister, Write, Writes,
};
use crate::plans::planned::{Caller, Grant};
use crate::records::{Branch, Edge, Kind, Life, Meta, Parent, Pointer, Step, Tree, Visibility};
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

    // A blank title asks for none, as C++ DoorForks read it, so the two digest and plan alike.
    pub fn with_title(self, title: TreeTitle) -> ForkRequest {
        ForkRequest {
            title: Some(title).filter(|title| !title.as_str().is_empty()),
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

    // The root's copy: the id asked for, else the one the seed derives from the source.
    pub fn root(&self, seed: &IdSeed) -> TreeId {
        self.id.unwrap_or_else(|| seed.copy(self.source))
    }

    pub fn copy_id(&self, copy: TreeId) -> CopyId {
        if self.id == Some(copy) {
            return CopyId::Asked;
        }

        CopyId::Derived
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
        let depths = source.branch(origin);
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

    pub fn depths(&self) -> &BTreeMap<TreeId, usize> {
        &self.depths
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

    // The heads of what the fork copies: its trees', and its owner's overlays' where it copies the pointers.
    pub fn copied_heads(&self, read: &SourceHeads) -> SourceHeads {
        let copied = |heads: &BTreeMap<TreeId, TreeSeq>| -> BTreeMap<TreeId, TreeSeq> {
            let held = heads.iter().filter(|&(tree, _)| self.copies.contains_key(tree));
            held.map(|(&tree, &seq)| (tree, seq)).collect()
        };

        let trees = copied(read.trees());
        if !self.owns_source {
            return SourceHeads::new(trees, BTreeMap::new());
        }

        SourceHeads::new(trees, copied(read.overlays()))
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

// The heads one read of a fork's source saw, by tree: each source tree's, and its owner's overlay of each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceHeads {
    trees: BTreeMap<TreeId, TreeSeq>,
    overlays: BTreeMap<TreeId, TreeSeq>,
}

impl SourceHeads {
    pub fn new(
        trees: BTreeMap<TreeId, TreeSeq>,
        overlays: BTreeMap<TreeId, TreeSeq>,
    ) -> SourceHeads {
        SourceHeads { trees, overlays }
    }

    pub fn trees(&self) -> &BTreeMap<TreeId, TreeSeq> {
        &self.trees
    }

    pub fn overlays(&self) -> &BTreeMap<TreeId, TreeSeq> {
        &self.overlays
    }

    // The first tree whose head, then whose overlay's, a later read holds otherwise or holds where this saw none.
    pub fn moved(&self, later: &SourceHeads) -> Option<TreeId> {
        let changed = |earlier: &BTreeMap<TreeId, TreeSeq>, later: &BTreeMap<TreeId, TreeSeq>| {
            let changed = earlier.iter().find(|&(tree, seq)| later.get(tree) != Some(seq));
            changed.map(|(&tree, _)| tree)
        };
        let added = |earlier: &BTreeMap<TreeId, TreeSeq>, later: &BTreeMap<TreeId, TreeSeq>| {
            later.keys().find(|tree| !earlier.contains_key(tree)).copied()
        };

        changed(&self.trees, &later.trees)
            .or_else(|| changed(&self.overlays, &later.overlays))
            .or_else(|| added(&self.trees, &later.trees))
            .or_else(|| added(&self.overlays, &later.overlays))
    }
}

// The fork's receipt: the root's copy, each source tree's copy, and the heads the read that planned them saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forked {
    tree: TreeId,
    copies: BTreeMap<TreeId, TreeId>,
    heads: SourceHeads,
}

impl Forked {
    pub fn new(tree: TreeId, copies: BTreeMap<TreeId, TreeId>, heads: SourceHeads) -> Forked {
        Forked {
            tree,
            copies,
            heads,
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn copies(&self) -> &BTreeMap<TreeId, TreeId> {
        &self.copies
    }

    pub fn heads(&self) -> &SourceHeads {
        &self.heads
    }
}

// One admit after a fork's opening: a copy's content, meta or pointers, or a moved source's deaths and refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForkStage {
    Content { copy: TreeId },
    Meta { copy: TreeId },
    Pointers { copy: TreeId },
    Deaths,
    SourceMoved { tree: TreeId },
}

// The fork as one read of its source plans it: the receipt, every write of its copies, and each copy's depth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkPlan {
    receipt: Forked,
    writes: Writes,
    depths: BTreeMap<TreeId, usize>,
}

impl ForkPlan {
    pub fn receipt(&self) -> &Forked {
        &self.receipt
    }

    pub fn writes(&self) -> &Writes {
        &self.writes
    }

    // C++ DoorForks' order: contents root first, subtree metas deepest first, owner's pointers, the root's meta last.
    pub fn stages(&self) -> Vec<ForkStage> {
        let mut by_depth: Vec<(usize, TreeId)> =
            self.depths.iter().map(|(&copy, &depth)| (depth, copy)).collect();
        by_depth.sort();

        let mut stages: Vec<ForkStage> =
            by_depth.iter().map(|&(_, copy)| ForkStage::Content { copy }).collect();

        let subtrees = by_depth.iter().rev().filter(|&&(_, copy)| copy != self.receipt.tree());
        stages.extend(subtrees.map(|&(_, copy)| ForkStage::Meta { copy }));

        let pointed = by_depth.iter().filter(|&&(_, copy)| {
            self.writes.overlay(copy).is_some_and(|overlay| !overlay.is_empty())
        });
        stages.extend(pointed.map(|&(_, copy)| ForkStage::Pointers { copy }));

        stages.push(ForkStage::Meta {
            copy: self.receipt.tree(),
        });
        stages
    }
}

// One send's read of a fork's source: the heads it read, the root's copy its request names, and the plan or refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkRead {
    source: TreeId,
    copy: TreeId,
    heads: SourceHeads,
    planned: Result<ForkPlan, ForkError>,
}

impl ForkRead {
    pub fn new(
        source: Option<&Account>,
        heads: SourceHeads,
        caller: &Caller,
        seed: &IdSeed,
        request: &ForkRequest,
    ) -> ForkRead {
        let planned = match source {
            Some(source) => plan(source, &heads, caller, seed, request),
            None => Err(ForkError::NoSuchTree {
                tree: request.source(),
            }),
        };

        ForkRead {
            source: request.source(),
            copy: request.root(seed),
            heads,
            planned,
        }
    }

    pub fn copy(&self) -> TreeId {
        self.copy
    }

    pub fn heads(&self) -> &SourceHeads {
        &self.heads
    }

    pub fn planned(&self) -> Result<&ForkPlan, &ForkError> {
        self.planned.as_ref()
    }

    // A resume goes on from the receipt this read plans until deaths are stored; else it ends moved, naming what moved.
    pub fn stages(&self, receipt: &Forked, finished: &[ForkStage]) -> Vec<ForkStage> {
        let deaths_stored = finished.contains(&ForkStage::Deaths);
        let tree = match &self.planned {
            Ok(plan) if plan.receipt() == receipt && !deaths_stored => return plan.stages(),
            Ok(plan) => receipt.heads().moved(plan.receipt().heads()).unwrap_or(self.source),
            Err(_) => self.source,
        };

        vec![ForkStage::Deaths, ForkStage::SourceMoved { tree }]
    }
}

// What a fork link shows of its source to someone not yet signed up: an open root that stands, its title and steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkDescription {
    title: String,
    steps: usize,
}

impl ForkDescription {
    pub fn new(source: &Account, tree: TreeId) -> Option<ForkDescription> {
        let Standing::Stands { root, .. } = source.standing(tree) else {
            return None;
        };
        let roadmap = source.roadmap(tree)?;
        let meta = roadmap.meta()?;
        if root != tree || meta.reach() != Visibility::Public {
            return None;
        }

        Some(ForkDescription {
            title: meta.title().to_owned(),
            steps: roadmap.present_steps(),
        })
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn steps(&self) -> usize {
        self.steps
    }
}

// A fork writes, so its caller holds the write grant before anything of its source is read.
pub fn require_write(caller: &Caller) -> Result<(), ForkError> {
    if caller.require(Grant::Write).is_err() {
        return Err(ForkError::NotGranted);
    }

    Ok(())
}

pub fn plan(
    source: &Account,
    heads: &SourceHeads,
    caller: &Caller,
    seed: &IdSeed,
    request: &ForkRequest,
) -> Result<ForkPlan, ForkError> {
    require_write(caller)?;

    let origin = request.source();
    let Ok(roadmap) = caller.readable_roadmap(source, origin) else {
        return Err(ForkError::NoSuchTree { tree: origin });
    };
    let Some(origin_record) = source.tree(origin) else {
        return Err(ForkError::NoSuchTree { tree: origin });
    };
    if let Some(place) = origin_record.parent() {
        let root = source.branches().root(place.tree());
        let place = place.clone();
        return Err(ForkError::NotARoot {
            tree: origin,
            place,
            root,
        });
    }

    let root = request.root(seed);
    let owns_source = caller.account() == source.owner();
    let branch = ForkedBranch::new(source, origin, root, seed, owns_source);
    let derived_at_root =
        branch.copies().iter().find(|&(&tree, &copy)| tree != origin && copy == root);
    if let Some((_, &copy)) = derived_at_root {
        return Err(ForkError::TreeIdTaken {
            tree: copy,
            id: request.copy_id(copy),
        });
    }

    for &tree in branch.copies().keys() {
        let Some(copied) = source.roadmap(tree) else {
            continue;
        };
        let counts = [
            (Capacity::Steps, copied.present_steps(), Roadmap::MAX_STEPS),
            (Capacity::Edges, copied.present_edges(), Roadmap::MAX_EDGES),
            (
                Capacity::Kinds,
                copied.present_kinds().len(),
                Roadmap::MAX_KINDS,
            ),
        ];
        if let Some(&(capacity, count, max)) = counts.iter().find(|(_, count, max)| count > max) {
            return Err(ForkError::OverCapacity {
                source: tree,
                capacity,
                count,
                max,
            });
        }
    }

    let title = match request.title() {
        Some(asked) => asked.as_str(),
        None => roadmap.meta().map_or("", Meta::title),
    };
    let writes = branch.writes(title);

    let receipt = Forked::new(root, branch.copies().clone(), branch.copied_heads(heads));
    let depths = branch
        .copies()
        .iter()
        .filter_map(|(source, &copy)| Some((copy, *branch.depths().get(source)?)))
        .collect();

    Ok(ForkPlan {
        receipt,
        writes,
        depths,
    })
}

#[cfg(test)]
mod tests {
    use crate::ids::{AccountId, Entropy, FracKey, KindId, RequestId, StepId};
    use crate::records::{Hue, Link, MarkStatus, Visibility};

    use super::*;

    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    fn tree(id: &str) -> TreeId {
        TreeId::new(id).unwrap()
    }

    fn heads(trees: &[&str]) -> SourceHeads {
        let read: BTreeMap<TreeId, TreeSeq> =
            trees.iter().map(|&id| (tree(id), TreeSeq::new(1))).collect();
        SourceHeads::new(read.clone(), read)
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
            &heads(&["t_0000000000000001", "t_0000000000000002"]),
            &Caller::new(AccountId::new("John Doe"), &grants),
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
                ]),
                SourceHeads::new(
                    BTreeMap::from([
                        (tree("t_0000000000000001"), TreeSeq::new(1)),
                        (tree("t_0000000000000002"), TreeSeq::new(1)),
                    ]),
                    BTreeMap::new(),
                ),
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
    fn a_fork_link_describes_an_open_root_by_its_title_and_present_steps_and_nothing_else() {
        let public = janes_account(Visibility::Public);
        let private = janes_account(Visibility::Private);

        let described = [
            ForkDescription::new(&public, tree("t_0000000000000001")),
            ForkDescription::new(&public, tree("t_0000000000000002")),
            ForkDescription::new(&public, tree("t_0000000000000003")),
            ForkDescription::new(&private, tree("t_0000000000000001")),
            ForkDescription::new(&public, tree("t_00000000000000ff")),
        ];

        let described = described.map(|described| {
            described.map(|described| (described.title().to_owned(), described.steps()))
        });
        assert_eq!(
            described,
            [Some(("Original".to_owned(), 2)), None, None, None, None]
        );
    }

    #[test]
    fn the_owner_forks_with_its_pointers_reopened_on_the_copies_and_its_guide_kept_its_own() {
        let source = janes_account(Visibility::Private);
        let grants = [Grant::Read, Grant::Write];
        let root_copy = tree("t_1623d295ae71b8d3");
        let subtree_copy = tree("t_336965db91f53538");

        let planned = plan(
            &source,
            &heads(&["t_0000000000000001", "t_0000000000000002"]),
            &Caller::new(AccountId::new("Jane Doe"), &grants),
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
    fn a_fork_takes_the_asked_id_and_title_reads_a_blank_title_as_none_and_is_refused_a_derived_id_a_subtree_a_private_source_and_no_grant()
     {
        let root = tree("t_0000000000000001");
        let subtree = tree("t_0000000000000002");
        let asked = tree("t_00000000000000aa");
        let subtree_copy = tree("t_6dd47fe2ce551ffd");
        let john = AccountId::new("John Doe");
        let grants = [Grant::Read, Grant::Write];
        let request =
            ForkRequest::new(root).with_id(asked).with_title(TreeTitle::new("My copy").unwrap());
        let public = janes_account(Visibility::Public);

        let branch = heads(&["t_0000000000000001", "t_0000000000000002"]);
        let granted = Caller::new(john.clone(), &grants);
        let forked = plan(&public, &branch, &granted, &seed("John Doe"), &request).unwrap();
        let holding = johns_account().with_writes(forked.writes());

        let blank = ForkRequest::new(root).with_title(TreeTitle::new("").unwrap());

        let refused = [
            plan(
                &public,
                &branch,
                &granted,
                &seed("John Doe"),
                &ForkRequest::new(root).with_id(subtree_copy),
            ),
            plan(
                &public,
                &branch,
                &granted,
                &seed("John Doe"),
                &ForkRequest::new(subtree),
            ),
            plan(
                &janes_account(Visibility::Private),
                &branch,
                &granted,
                &seed("John Doe"),
                &ForkRequest::new(root),
            ),
            plan(
                &public,
                &branch,
                &Caller::new(john.clone(), &[Grant::Read]),
                &seed("John Doe"),
                &ForkRequest::new(root),
            ),
        ]
        .map(|planned| planned.map(|_| ()));

        assert_eq!(holding.title(asked), Some("My copy"));
        assert_eq!(blank, ForkRequest::new(root));
        assert_eq!(
            refused,
            [
                Err(ForkError::TreeIdTaken {
                    tree: subtree_copy,
                    id: CopyId::Asked
                }),
                Err(ForkError::NotARoot {
                    tree: subtree,
                    place: Parent::new(root, step("Big task")),
                    root,
                }),
                Err(ForkError::NoSuchTree { tree: root }),
                Err(ForkError::NotGranted),
            ]
        );
    }

    #[test]
    fn a_fork_copies_a_roadmap_that_holds_as_many_kinds_as_one_may() {
        let source = tree("t_0000000000000001");
        let kinds = (0..Roadmap::MAX_KINDS)
            .map(|ord| {
                Kind::new(
                    KindId::new(&format!("k{ord}")).unwrap(),
                    RecordStamp::Unstamped,
                )
                .with_ord(FracKey::new(&format!("a{ord}")))
                .with_hue(Hue::Olive)
                .with_label(format!("Kind {ord}"))
            })
            .collect();
        let meta = Meta::new("Original".to_owned()).with_reach(Visibility::Public);
        let roadmap = Roadmap::new(source, Some(meta), vec![], vec![], kinds, vec![], vec![]);
        let full = Account::new(
            AccountId::new("Jane Doe"),
            vec![Tree::new(source, None)],
            vec![roadmap.unwrap()],
        )
        .unwrap();
        let caller = Caller::new(AccountId::new("John Doe"), &[Grant::Write]);

        let planned = plan(
            &full,
            &heads(&["t_0000000000000001"]),
            &caller,
            &seed("John Doe"),
            &ForkRequest::new(source),
        );

        let kinds = planned.map(|planned| {
            let copied = planned.writes().roadmap(planned.receipt().tree());
            copied.map_or(0, |writes| writes.kinds().writes().len())
        });
        assert_eq!(kinds, Ok(Roadmap::MAX_KINDS));
    }

    #[test]
    fn a_resume_goes_on_only_from_the_receipt_its_read_plans_before_any_death_and_else_kills_every_copy_and_names_what_moved()
     {
        let root = tree("t_0000000000000001");
        let subtree = tree("t_0000000000000002");
        let root_copy = tree("t_1623d295ae71b8d3");
        let subtree_copy = tree("t_336965db91f53538");
        let jane = Caller::new(AccountId::new("Jane Doe"), &[Grant::Write]);
        let john = Caller::new(AccountId::new("John Doe"), &[Grant::Write]);
        let request = ForkRequest::new(root);
        let branch = heads(&["t_0000000000000001", "t_0000000000000002"]);
        let source = janes_account(Visibility::Private);

        let opened = ForkRead::new(
            Some(&source),
            branch.clone(),
            &jane,
            &seed("Jane Doe"),
            &request,
        );
        let receipt = opened.planned().map(|plan| plan.receipt().clone()).unwrap();

        let at_one = BTreeMap::from([(root, TreeSeq::new(1)), (subtree, TreeSeq::new(1))]);
        let at_two = BTreeMap::from([(root, TreeSeq::new(1)), (subtree, TreeSeq::new(2))]);
        let written = SourceHeads::new(at_two.clone(), at_one.clone());
        let repointed = SourceHeads::new(at_one, at_two);
        let after_a_write =
            ForkRead::new(Some(&source), written, &jane, &seed("Jane Doe"), &request);
        let after_a_pointer =
            ForkRead::new(Some(&source), repointed, &jane, &seed("Jane Doe"), &request);
        let unread = ForkRead::new(Some(&source), branch, &john, &seed("Jane Doe"), &request);
        let gone = ForkRead::new(
            None,
            SourceHeads::default(),
            &jane,
            &seed("Jane Doe"),
            &request,
        );

        let before_the_subtree_and_any_overlay = Forked::new(
            root_copy,
            BTreeMap::from([(root, root_copy)]),
            SourceHeads::new(BTreeMap::from([(root, TreeSeq::new(1))]), BTreeMap::new()),
        );

        let reads = [&opened, &after_a_write, &after_a_pointer, &unread, &gone];
        let stages = reads.map(|read| read.stages(&receipt, &[]));
        let grown = opened.stages(&before_the_subtree_and_any_overlay, &[]);
        let after_deaths = opened.stages(
            &receipt,
            &[ForkStage::Content { copy: root_copy }, ForkStage::Deaths],
        );
        assert_eq!(
            stages,
            [
                vec![
                    ForkStage::Content { copy: root_copy },
                    ForkStage::Content { copy: subtree_copy },
                    ForkStage::Meta { copy: subtree_copy },
                    ForkStage::Pointers { copy: root_copy },
                    ForkStage::Pointers { copy: subtree_copy },
                    ForkStage::Meta { copy: root_copy },
                ],
                vec![ForkStage::Deaths, ForkStage::SourceMoved { tree: subtree }],
                vec![ForkStage::Deaths, ForkStage::SourceMoved { tree: subtree }],
                vec![ForkStage::Deaths, ForkStage::SourceMoved { tree: root }],
                vec![ForkStage::Deaths, ForkStage::SourceMoved { tree: root }],
            ]
        );
        assert_eq!(
            grown,
            [ForkStage::Deaths, ForkStage::SourceMoved { tree: subtree }]
        );
        assert_eq!(
            after_deaths,
            [ForkStage::Deaths, ForkStage::SourceMoved { tree: root }]
        );
    }
}
