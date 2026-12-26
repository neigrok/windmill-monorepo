use std::sync::Arc;

use product_roadmap::ids::{AccountId as DomainAccount, TreeId, TreeSeq};
use product_roadmap::reads::head::TreeHead;
use sync_core::id::{AccountId, RecordKey};
use sync_server::ports::store::{ReadTransaction, RowAddress};

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::StoredAccountError;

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
        let meta_type = codec.type_decl(RoadmapType::Meta);

        let heads = read.find_scopes(std::slice::from_ref(&scope)).await?;
        let metas = read.find_rows_by_ids(&scope, meta_type, &[codec.meta_id()]).await?;

        let Some(head) = heads.into_iter().find(|head| head.is_alive()) else {
            return Ok(None);
        };

        let mut meta = None;
        for row in metas.iter().filter(|row| row.record().is_alive()) {
            let address = RowAddress::new(
                scope.clone(),
                RecordKey::new(meta_type.id(), row.id().clone()),
            );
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
}
