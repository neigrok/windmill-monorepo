use std::sync::Arc;
use std::time::Duration;

use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_server::ports::inverse::NoInverses;
use sync_server::ports::product::{
    Binding, NoCommands, NothingElsewhere, RevisionsKept, TypeTable,
};
use sync_server::revisions::RevisionBudget;

use crate::declarations::JournalType;
use crate::errors::BindError;
use crate::page_codec::PageCodec;
use crate::projection::JournalProjection;
use crate::rules::JournalRules;
use crate::stored_pages::StoredPages;

// What the engine serves journal by, over the tables it was given.
pub type BoundJournal<T> =
    Binding<JournalRules, NoCommands, NoInverses, NothingElsewhere, JournalProjection<T>>;

// Journal bound to its registry: the rules, the projection and the pages read back over one set of declarations.
pub struct JournalBinding {
    registry: Arc<Registry>,
    declarations: Arc<TypeTable<JournalType>>,
}

impl JournalBinding {
    // The name journal goes by: its scope's, its schema's, and that of what it reports.
    pub const PRODUCT: &'static str = "journal";

    pub const REGISTRY: &'static [u8] =
        include_bytes!("../../../../../packages/api-contract/journal/sync/journal.registry.json");

    pub fn new() -> Result<Self, BindError> {
        let document = Json::parse(Self::REGISTRY).map_err(BindError::NotJson)?;
        let registry = Arc::new(Registry::load(&document).map_err(BindError::Registry)?);
        let declarations = Arc::new(TypeTable::new(Self::PRODUCT, Arc::clone(&registry))?);

        Ok(Self {
            registry,
            declarations,
        })
    }

    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    // The newest 10 older texts of a day, then of the account the newest 500, 8 MiB and 90 days.
    pub fn revisions_kept() -> RevisionsKept {
        let eight_mebibytes = ByteCount::new(8 * 1024 * 1024);
        let ninety_days = Duration::from_secs(90 * 24 * 60 * 60);

        RevisionsKept::Within(RevisionBudget::new(10, 500, eight_mebibytes, ninety_days))
    }

    pub fn stored_pages(&self) -> StoredPages {
        StoredPages::new(PageCodec::new(Arc::clone(&self.declarations)))
    }

    pub fn into_binding<T>(self, tables: T) -> Result<BoundJournal<T>, BindError> {
        let rules = JournalRules::new(Arc::clone(&self.declarations));
        let commands = NoCommands::new(&self.registry)?;
        let inverses = NoInverses::new(&self.registry)?;
        let projection = JournalProjection::new(PageCodec::new(self.declarations), tables);

        let binding = Binding::new(
            self.registry,
            rules,
            commands,
            inverses,
            NothingElsewhere,
            projection,
            Self::revisions_kept(),
        )?;
        Ok(binding)
    }
}
