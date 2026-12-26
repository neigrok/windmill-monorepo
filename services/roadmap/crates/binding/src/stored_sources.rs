use std::collections::BTreeSet;
use std::sync::Arc;

use product_roadmap::gallery::Source;
use product_roadmap::ids::TreeId;
use sync_core::id::RecordKey;
use sync_server::ports::store::{ReadTransaction, RowAddress};

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::StoredAccountError;

// The roadmaps a gallery page's forks were copied from: their heads, then each living one's meta and tree record.
pub struct StoredSources {
    sources: Vec<Source>,
}

impl StoredSources {
    pub async fn find<R: ReadTransaction>(
        codec: &Arc<RecordCodec>,
        read: &mut R,
        trees: &BTreeSet<TreeId>,
    ) -> Result<StoredSources, StoredAccountError> {
        if trees.is_empty() {
            return Ok(StoredSources {
                sources: Vec::new(),
            });
        }

        let scopes: Vec<_> = trees.iter().map(|tree| codec.tree_scope(*tree)).collect();
        let heads = read.find_scopes(&scopes).await?;
        let meta_type = codec.type_decl(RoadmapType::Meta);
        let tree_type = codec.type_decl(RoadmapType::Tree);

        let mut sources = Vec::new();
        for head in heads.iter().filter(|head| head.is_alive()) {
            let tree = codec.held_tree(head.key());
            let metas = read.find_rows_by_ids(head.key(), meta_type, &[codec.meta_id()]).await?;
            let Some(meta_row) = metas.iter().find(|row| row.record().is_alive()) else {
                continue;
            };
            let meta_key = RecordKey::new(meta_type.id(), meta_row.id().clone());
            let meta = codec.meta(
                &RowAddress::new(head.key().clone(), meta_key),
                meta_row.record(),
            )?;

            let account_scope = codec.account_scope(head.owner());
            let ids = codec.tree_record_ids(&BTreeSet::from([tree]));
            let records = read.find_rows_by_ids(&account_scope, tree_type, &ids).await?;
            let Some(tree_row) = records.first() else {
                continue;
            };
            let tree_key = RecordKey::new(tree_type.id(), tree_row.id().clone());
            let record =
                codec.tree(&RowAddress::new(account_scope, tree_key), tree_row.record())?;

            sources.push(Source::new(record, meta));
        }

        Ok(StoredSources { sources })
    }

    pub fn into_sources(self) -> Vec<Source> {
        self.sources
    }
}
