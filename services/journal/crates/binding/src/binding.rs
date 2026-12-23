use std::sync::Arc;
use std::time::Duration;

use sync_core::declarations::registry::Registry;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::RecordKey;
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_server::errors::{BindingError, RuleError, StoreFault};
use sync_server::ports::inverse::NoInverses;
use sync_server::ports::product::{
    Binding, CommandCall, CommandOutcome, Commands, Declared, Discovery, Elsewhere, Locked,
    OwnScope, ResolvedPart, RevisionsKept, TypeTable,
};
use sync_server::revisions::RevisionBudget;

use crate::declarations::JournalType;
use crate::errors::BindError;
use crate::page_codec::PageCodec;
use crate::projection::JournalProjection;
use crate::rules::JournalRules;

// What the engine serves journal by, over the tables it was given.
pub type BoundJournal<P, S> =
    Binding<JournalRules, NoCommands, NoInverses, NothingElsewhere, JournalProjection<P, S>>;

// Journal bound to its registry.
pub struct JournalBinding {
    registry: Arc<Registry>,
}

impl JournalBinding {
    // The name journal goes by: its scope's, its schema's, and that of what it reports.
    pub const PRODUCT: &'static str = "journal";

    pub const REGISTRY: &'static [u8] =
        include_bytes!("../../../../../packages/api-contract/journal/sync/journal.registry.json");

    pub fn new() -> Result<Self, BindError> {
        let document = Json::parse(Self::REGISTRY).map_err(BindError::NotJson)?;
        let registry = Registry::load(&document).map_err(BindError::Registry)?;

        Ok(Self {
            registry: Arc::new(registry),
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

    pub fn into_binding<P, S>(self, pages: P, spans: S) -> Result<BoundJournal<P, S>, BindError> {
        let declarations: Arc<TypeTable<JournalType>> =
            Arc::new(TypeTable::new(Self::PRODUCT, Arc::clone(&self.registry))?);

        let rules = JournalRules::new(Arc::clone(&declarations));
        let commands = NoCommands::new(&self.registry)?;
        let inverses = NoInverses::new(&self.registry)?;
        let projection = JournalProjection::new(PageCodec::new(declarations), pages, spans);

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

// Every write of a page is a plain one. The engine refuses a command the registry does not declare before it asks.
pub struct NoCommands(RegistryFingerprint);

impl NoCommands {
    pub fn new(registry: &Registry) -> Result<Self, BindingError> {
        let mut commands = registry.commands().iter();
        match commands.find(|command| command.engine().is_none() && !command.inverse()) {
            Some(unbound) => Err(BindingError::UnboundCommand(unbound.name().into())),
            None => Ok(Self(registry.fingerprint())),
        }
    }
}

impl ResolvedPart for NoCommands {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.0)
    }
}

impl<T> Commands<T> for NoCommands {
    type Replay = ();

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        _own: &mut O,
    ) -> Result<Option<()>, RuleError> {
        unreachable!("the registry declares no command")
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        unreachable!("the registry declares no command")
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _replay: (),
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        unreachable!("the registry declares no command")
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        unreachable!("the registry declares no command")
    }
}

// Journal holds no id outside its scopes.
pub struct NothingElsewhere;

impl ResolvedPart for NothingElsewhere {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T> Elsewhere<T> for NothingElsewhere {
    async fn held<L: Locked<T>>(
        &self,
        _keys: &[RecordKey],
        _locked: &mut L,
    ) -> Result<Vec<RecordKey>, StoreFault> {
        Ok(Vec::new())
    }
}
