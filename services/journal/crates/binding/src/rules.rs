use std::sync::Arc;

use sync_core::codes::RefusalCode;
use sync_core::digest::RegistryFingerprint;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    Change, Declared, Discovery, Effects, IntentView, Locked, ResolvedPart, Rules, ServerDelta,
    TypeTable,
};
use sync_server::refusal::Refusal;

use crate::declarations::JournalType;
use crate::page_codec::PageCodec;

// Journal's one rule beside its registry: a page's day exists.
pub struct JournalRules {
    declarations: Arc<TypeTable<JournalType>>,
}

impl JournalRules {
    pub fn new(declarations: Arc<TypeTable<JournalType>>) -> Self {
        Self { declarations }
    }
}

impl ResolvedPart for JournalRules {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.declarations.registry().fingerprint())
    }
}

impl<T: Send> Rules<T> for JournalRules {
    // Every record of journal's lives in its account's one scope, which the admission holds already.
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn check<L: Locked<T>>(
        &self,
        intent: &IntentView<'_>,
        _joined: &[Change],
        _locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        for delta in intent.deltas() {
            match self.declarations.product_type(delta.type_decl().id()) {
                JournalType::Page if PageCodec::day(delta.id()).is_err() => {
                    return Err(Refusal::new(RefusalCode::Invalid).into());
                }
                JournalType::Page | JournalType::Invitations => {}
            }
        }

        Ok(Effects::new())
    }
}
