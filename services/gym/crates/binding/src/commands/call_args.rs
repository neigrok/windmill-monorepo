use sync_core::codes::RefusalCode;
use sync_core::json::Json;
use sync_server::errors::RuleError;
use sync_server::refusal::Refusal;

use crate::wire::WireValue;

// A call's arguments by name, which admission has held to the registry; one that is still no gym value is `invalid`.
#[derive(Clone, Copy, Debug)]
pub struct CallArgs<'c>(&'c Json);

impl<'c> CallArgs<'c> {
    pub fn new(args: &'c Json) -> Self {
        Self(args)
    }

    pub fn required<V>(
        &self,
        name: &'static str,
        read: fn(WireValue<'c>) -> Option<V>,
    ) -> Result<V, RuleError> {
        self.optional(name, read)?.ok_or_else(Self::invalid)
    }

    // None where the argument is absent, or null where it may be.
    pub fn optional<V>(
        &self,
        name: &'static str,
        read: fn(WireValue<'c>) -> Option<V>,
    ) -> Result<Option<V>, RuleError> {
        let sent = self.0.get(name).filter(|value| **value != Json::Null);
        let Some(sent) = sent else {
            return Ok(None);
        };
        read(WireValue::new(sent)).map(Some).ok_or_else(Self::invalid)
    }

    pub fn list(&self, name: &'static str) -> Result<Vec<CallArgs<'c>>, RuleError> {
        let items = self.0.get(name).and_then(Json::as_array).ok_or_else(Self::invalid)?;
        Ok(items.iter().map(CallArgs).collect())
    }

    pub fn invalid() -> RuleError {
        RuleError::Refused(Refusal::new(RefusalCode::Invalid))
    }
}
