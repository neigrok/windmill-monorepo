use std::sync::Arc;

use domain::ids::{AccountId as DomainAccount, TreeId};
use domain::records::Mark;
use domain::time::EpochMillis;
use sync_core::id::RecordKey;
use sync_server::ports::store::{ReadTransaction, RowAddress};

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::StoredAccountError;

// An account's own marks on a roadmap, read from its overlay; an account the store cannot name has none.
pub struct StoredMarks {
    marks: Vec<Mark>,
}

impl StoredMarks {
    pub async fn find<R: ReadTransaction>(
        codec: &Arc<RecordCodec>,
        read: &mut R,
        account: &DomainAccount,
        tree: TreeId,
    ) -> Result<StoredMarks, StoredAccountError> {
        let Some(account) = codec.engine_account(account) else {
            return Ok(StoredMarks { marks: Vec::new() });
        };
        let overlay = codec.overlay_scope(&account, tree);
        let progress = codec.type_decl(RoadmapType::Progress).id();
        let rows = read.find_rows(&overlay, progress).await?;

        let mut marks = Vec::new();
        for row in rows.iter().filter(|row| row.record().is_alive()) {
            let key = RecordKey::new(row.record().type_decl().id(), row.id().clone());
            let address = RowAddress::new(overlay.clone(), key);
            let mark = codec.mark(&address, row.record())?;
            marks.push(mark.with_recorded_at(EpochMillis::new(row.ru().get())));
        }

        Ok(StoredMarks { marks })
    }

    pub fn into_marks(self) -> Vec<Mark> {
        self.marks
    }
}
