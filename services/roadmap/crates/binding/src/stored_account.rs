use std::collections::BTreeMap;
use std::sync::Arc;

use domain::account::Account;
use domain::gallery::OwnScopeEditedAt;
use domain::ids::{AccountId as DomainAccount, TreeId};
use domain::records::Life;
use domain::roadmap::Roadmap;
use domain::time::EpochMillis;
use sync_core::id::{AccountId, RecordKey};
use sync_core::row::Row;
use sync_server::ports::store::{ReadTransaction, RowAddress};

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::StoredAccountError;

// The owner's account as one read of the store holds it, with when each tree's own scope was last edited.
pub struct StoredAccount {
    account: Account,
    edited_at: BTreeMap<TreeId, OwnScopeEditedAt>,
}

impl StoredAccount {
    pub async fn find<R: ReadTransaction>(
        codec: &Arc<RecordCodec>,
        read: &mut R,
        owner: &AccountId,
    ) -> Result<StoredAccount, StoredAccountError> {
        let type_id = |roadmap_type: RoadmapType| codec.type_decl(roadmap_type).id();
        let address = |scope, row: &Row| {
            RowAddress::new(
                scope,
                RecordKey::new(row.record().type_decl().id(), row.id().clone()),
            )
        };

        let types = [
            RoadmapType::Tree,
            RoadmapType::Meta,
            RoadmapType::Node,
            RoadmapType::Edge,
            RoadmapType::Kind,
            RoadmapType::Progress,
            RoadmapType::Pointer,
        ];
        let owned = read.find_owned_rows(owner, &types.map(type_id)).await?;

        let account_scope = codec.account_scope(owner);
        let mut trees = Vec::new();
        for row in owned.rows(&account_scope, type_id(RoadmapType::Tree)) {
            trees.push(codec.tree(&address(account_scope.clone(), row), row.record())?);
        }

        let mut roadmaps = Vec::new();
        let mut edited_at = BTreeMap::new();
        for tree in trees.iter().filter(|tree| tree.present()).map(|tree| tree.id()) {
            let scope = codec.tree_scope(tree);
            let overlay = codec.overlay_scope(owner, tree);

            let metas = owned.rows(&scope, type_id(RoadmapType::Meta));
            let nodes = owned.rows(&scope, type_id(RoadmapType::Node));
            let edges = owned.rows(&scope, type_id(RoadmapType::Edge));
            let kinds = owned.rows(&scope, type_id(RoadmapType::Kind));
            let progress = owned.rows(&overlay, type_id(RoadmapType::Progress));
            let pointers = owned.rows(&overlay, type_id(RoadmapType::Pointer));

            let own_rows = metas.iter().chain(nodes).chain(edges).chain(kinds);
            let latest = own_rows.map(|row| row.ru().get()).max().unwrap_or_default();
            edited_at.insert(tree, OwnScopeEditedAt::new(EpochMillis::new(latest)));

            let alive = |row: &&Row| row.record().is_alive();
            let mut meta = None;
            for row in metas.iter().filter(alive) {
                meta = Some(codec.meta(&address(scope.clone(), row), row.record())?);
            }
            let mut steps = Vec::new();
            for row in nodes.iter().filter(alive) {
                steps.push(codec.step(&address(scope.clone(), row), row.record())?);
            }
            let mut links = Vec::new();
            for row in edges.iter().filter(alive) {
                links.push(codec.edge(&address(scope.clone(), row), row.record())?);
            }
            let mut kind_records = Vec::new();
            for row in kinds.iter().filter(alive) {
                kind_records.push(codec.kind(&address(scope.clone(), row), row.record())?);
            }
            let mut marks = Vec::new();
            for row in progress.iter().filter(alive) {
                let mark = codec.mark(&address(overlay.clone(), row), row.record())?;
                marks.push(mark.with_recorded_at(EpochMillis::new(row.ru().get())));
            }
            let mut opened = Vec::new();
            for row in pointers.iter().filter(alive) {
                opened.extend(codec.pointer(&address(overlay.clone(), row), row.record())?);
            }

            roadmaps.push(Roadmap::new(
                tree,
                meta,
                steps,
                links,
                kind_records,
                marks,
                opened,
            )?);
        }

        let account = Account::new(DomainAccount::new(owner.as_str()), trees, roadmaps)?;

        Ok(StoredAccount { account, edited_at })
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    // The newest `ru` of the tree's own scope; a tree the account holds no roadmap of was never edited.
    pub fn edited_at(&self, tree: TreeId) -> OwnScopeEditedAt {
        let never = OwnScopeEditedAt::new(EpochMillis::new(0));
        self.edited_at.get(&tree).copied().unwrap_or(never)
    }
}
