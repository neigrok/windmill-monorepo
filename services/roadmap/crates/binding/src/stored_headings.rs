use std::collections::BTreeSet;
use std::sync::Arc;

use domain::ids::{AccountId as DomainAccount, TreeId};
use domain::reads::heading::Heading;
use sync_core::id::{RecordId, RecordKey};
use sync_server::ports::store::{ReadTransaction, RowAddress};

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::StoredAccountError;

// What the roadmaps named are called: their heads, then each living one's meta, its record and the step it hangs from.
pub struct StoredHeadings {
    headings: Vec<Heading>,
}

impl StoredHeadings {
    pub async fn find<R: ReadTransaction>(
        codec: &Arc<RecordCodec>,
        read: &mut R,
        trees: &BTreeSet<TreeId>,
    ) -> Result<StoredHeadings, StoredAccountError> {
        if trees.is_empty() {
            return Ok(StoredHeadings {
                headings: Vec::new(),
            });
        }

        let scopes: Vec<_> = trees.iter().map(|tree| codec.tree_scope(*tree)).collect();
        let heads = read.find_scopes(&scopes).await?;
        let meta_type = codec.type_decl(RoadmapType::Meta);
        let tree_type = codec.type_decl(RoadmapType::Tree);
        let step_type = codec.type_decl(RoadmapType::Node);

        let mut headings = Vec::new();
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

            let parent = record.parent().cloned();
            let heading = Heading::new(DomainAccount::new(head.owner().as_str()), record, meta);
            let Some(parent) = parent else {
                headings.push(heading);
                continue;
            };

            let holder_scope = codec.tree_scope(parent.tree());
            let step_id = RecordId::named(parent.step().as_str());
            let steps = read.find_rows_by_ids(&holder_scope, step_type, &[step_id]).await?;
            let Some(step_row) = steps.first() else {
                headings.push(heading);
                continue;
            };
            let step_key = RecordKey::new(step_type.id(), step_row.id().clone());
            let step = codec.step(&RowAddress::new(holder_scope, step_key), step_row.record())?;

            headings.push(heading.with_holder(step));
        }

        Ok(StoredHeadings { headings })
    }

    pub fn into_headings(self) -> Vec<Heading> {
        self.headings
    }
}
