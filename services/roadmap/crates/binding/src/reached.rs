use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use product_roadmap::branches::Branches;
use product_roadmap::ids::TreeId;
use product_roadmap::records::{Parent, Tree};
use product_roadmap::rules::roadmap_death::RoadmapDeath;
use sync_core::id::{AccountId, RecordId, ScopeKey, TreeId as ScopeTree};
use sync_server::errors::RuleError;
use sync_server::ports::product::{Discovery, Locked};
use sync_server::ports::store::{ScopeHead, ScopeState};

use crate::codec::{RecordCodec, RoadmapLink, RoadmapType};
use crate::held::HeldRows;

// The scopes roadmap's consequences reach: declared from discovery's reads, read again under the locks.
pub struct ReachedScopes {
    codec: Arc<RecordCodec>,
}

impl ReachedScopes {
    pub fn new(codec: Arc<RecordCodec>) -> Self {
        Self { codec }
    }

    // His account's tree records, dead ones included, as discovery reads them.
    pub async fn find_trees<T, D: Discovery<T>>(
        &self,
        discovery: &mut D,
    ) -> Result<Vec<Tree>, RuleError> {
        let rows = discovery.find_own_rows(self.codec.type_decl(RoadmapType::Tree)).await?;

        let mut trees = Vec::new();
        for (address, row) in &rows {
            trees.push(self.codec.tree(address, row.record())?);
        }
        Ok(trees)
    }

    // These trees' scopes to declare: his own where they stand, another's or an absent one by id, judged at its lock.
    pub async fn find_tree_targets<T, D: Discovery<T>>(
        &self,
        discovery: &mut D,
        trees: &[TreeId],
    ) -> Result<BTreeSet<ScopeKey>, RuleError> {
        let named: Vec<_> = trees.iter().map(|&tree| self.codec.scope_tree(tree)).collect();
        let heads = discovery.find_own_trees(&named).await?;
        let own: BTreeMap<&ScopeKey, &ScopeHead> =
            heads.iter().map(|head| (head.key(), head)).collect();

        let scopes = trees.iter().map(|&tree| self.codec.tree_scope(tree));
        let targets = scopes.filter(|scope| match own.get(scope).map(|head| head.state()) {
            Some(ScopeState::Alive) | None => true,
            Some(ScopeState::Dead { .. } | ScopeState::Purged { .. }) => false,
        });
        Ok(targets.collect())
    }

    // A death's scopes: the overlay, tree and branch of each of his steps that `RoadmapDeath::openers` names.
    pub async fn find_opener_scopes<T, D: Discovery<T>>(
        &self,
        discovery: &mut D,
        owner: &AccountId,
        trees: &[Tree],
        dying: &[TreeId],
        uprooted: Option<&Parent>,
    ) -> Result<BTreeSet<ScopeKey>, RuleError> {
        let branches = Branches::new(trees.iter().collect());
        let death = RoadmapDeath::new(&branches, Vec::new());
        let lost = death.lost(dying);
        if lost.is_empty() {
            return Ok(BTreeSet::new());
        }

        let staying: Vec<ScopeTree> =
            death.staying(&lost).into_iter().map(|tree| self.codec.scope_tree(tree)).collect();
        let opens = self.codec.ref_field(RoadmapLink::PointerOpens);
        let lost_ids = self.codec.tree_record_ids(&lost);
        let pointers = discovery.find_own_by_ref(&staying, opens, &lost_ids).await?;
        let pointed = HeldRows::new().with_addressed(pointers).stored(&self.codec)?;
        let pointing =
            RoadmapDeath::new(&branches, pointed.roadmaps().iter().collect()).pointing(&lost);

        let mut step_ids: BTreeMap<ScopeTree, BTreeSet<RecordId>> = BTreeMap::new();
        for place in &pointing {
            let step = RecordId::named(place.step().as_str());
            step_ids.entry(self.codec.scope_tree(place.tree())).or_default().insert(step);
        }
        let node_type = self.codec.type_decl(RoadmapType::Node);
        let steps = discovery.find_own_tree_rows(node_type, &step_ids).await?;
        let stepped = HeldRows::new().with_addressed(steps).stored(&self.codec)?;
        let openers = RoadmapDeath::new(&branches, stepped.roadmaps().iter().collect())
            .openers_among(&pointing, uprooted);

        let overlays = openers.iter().map(|place| self.codec.overlay_scope(owner, place.tree()));
        let overlays: BTreeSet<ScopeKey> = overlays.collect();
        let opened: BTreeSet<TreeId> = openers
            .iter()
            .flat_map(|place| [place.tree()].into_iter().chain(branches.hanging_from(place)))
            .collect();
        let opened: Vec<TreeId> = opened.into_iter().collect();
        let trees = self.find_tree_targets(discovery, &opened).await?;
        Ok(overlays.into_iter().chain(trees).collect())
    }

    // The declared overlays' alive pointers to a lost roadmap and the steps they sit on, under the locks.
    pub async fn find_opener_rows<T, L: Locked<T>>(
        &self,
        locked: &mut L,
        owner: &AccountId,
        branches: &Branches,
        lost: &BTreeSet<TreeId>,
        rows: HeldRows,
    ) -> Result<HeldRows, RuleError> {
        if lost.is_empty() {
            return Ok(rows);
        }

        let opens = self.codec.ref_field(RoadmapLink::PointerOpens);
        let node_type = self.codec.type_decl(RoadmapType::Node);
        let lost_ids = self.codec.tree_record_ids(lost);
        let staying = RoadmapDeath::new(branches, Vec::new()).staying(lost);

        let mut rows = rows;
        let mut opened = Vec::new();
        for tree in staying {
            let overlay = self.codec.overlay_scope(owner, tree);
            let scope = self.codec.tree_scope(tree);
            if !locked.declares(&overlay) || !locked.declares(&scope) {
                continue;
            }

            let overlay = locked.declared(&overlay)?;
            let pointers = locked.find_by_ref(&overlay, opens, &lost_ids).await?;
            rows = rows.with_stored(overlay.key(), pointers);
            opened.push(locked.declared(&scope)?);
        }

        let held = rows.stored(&self.codec)?;
        let pointing = RoadmapDeath::new(branches, held.roadmaps().iter().collect()).pointing(lost);

        for scope in opened {
            let tree = self.codec.held_tree(scope.key());
            let steps: Vec<RecordId> = pointing
                .iter()
                .filter(|place| place.tree() == tree)
                .map(|place| RecordId::named(place.step().as_str()))
                .collect();
            if steps.is_empty() {
                continue;
            }

            let found = locked.find_stored(&scope, node_type, &steps).await?;
            rows = rows.with_found(scope.key(), found);
        }
        Ok(rows)
    }
}
