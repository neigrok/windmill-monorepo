use std::sync::Arc;

use domain::account::Account;
use domain::ids::{AccountId as DomainAccount, TreeId, TreeSeq};
use domain::reads::head::{Neighbourhood, TreeHead};
use domain::records::Life;
use sync_core::id::{AccountId, RecordKey};
use sync_server::ports::store::{ReadTransaction, RowAddress};

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::StoredAccountError;
use crate::stored_roadmap::StoredRoadmap;

// One tree read by its keys: its head and meta decide whether its caller reads on into its owner's roadmaps around it.
pub struct StoredTree {
    owner: AccountId,
    head: TreeHead,
}

impl StoredTree {
    // None where no living scope holds the tree; its meta is read either way, so absent costs what closed does.
    pub async fn find<R: ReadTransaction>(
        codec: &Arc<RecordCodec>,
        read: &mut R,
        tree: TreeId,
    ) -> Result<Option<StoredTree>, StoredAccountError> {
        let scope = codec.tree_scope(tree);
        let meta_type = codec.type_decl(RoadmapType::Meta).id();

        let heads = read.find_scopes(std::slice::from_ref(&scope)).await?;
        let metas = read.find_rows_by_ids(&scope, meta_type, &[codec.meta_id()]).await?;

        let Some(head) = heads.into_iter().find(|head| head.is_alive()) else {
            return Ok(None);
        };

        let mut meta = None;
        for row in metas.iter().filter(|row| row.record().is_alive()) {
            let address =
                RowAddress::new(scope.clone(), RecordKey::new(meta_type, row.id().clone()));
            meta = Some(codec.meta(&address, row.record())?);
        }

        let owner = head.owner().clone();
        let seq = TreeSeq::new(head.seq().get());
        let head = TreeHead::new(tree, DomainAccount::new(owner.as_str()), seq, meta);

        Ok(Some(StoredTree { owner, head }))
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn head(&self) -> &TreeHead {
        &self.head
    }

    // The tree, what it opens in turn and every roadmap above, read by keys: it costs what that neighbourhood holds.
    pub async fn around<R: ReadTransaction>(
        &self,
        codec: &Arc<RecordCodec>,
        read: &mut R,
    ) -> Result<Account, StoredAccountError> {
        let account_scope = codec.account_scope(&self.owner);
        let tree_type = codec.type_decl(RoadmapType::Tree).id();

        let mut neighbourhood = Neighbourhood::new(self.head.owner().clone(), self.head.tree());
        while !neighbourhood.waiting().is_empty() {
            let ids = codec.tree_record_ids(neighbourhood.waiting());

            let mut trees = Vec::new();
            let mut roadmaps = Vec::new();
            for row in read.find_rows_by_ids(&account_scope, tree_type, &ids).await? {
                let key = RecordKey::new(tree_type, row.id().clone());
                let tree =
                    codec.tree(&RowAddress::new(account_scope.clone(), key), row.record())?;
                if tree.present() {
                    let stored = StoredRoadmap::find(codec, read, &self.owner, tree.id()).await?;
                    roadmaps.push(stored.into_roadmap());
                }
                trees.push(tree);
            }
            neighbourhood = neighbourhood.with_wave(trees, roadmaps);
        }

        Ok(neighbourhood.into_account()?)
    }
}
