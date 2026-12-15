use sync_core::clock::EpochMs;
use sync_core::id::{RecordId, TreeId};
use sync_core::json::Json;
use sync_server::ports::product::CommandCall;
use sync_server::refusal::{Refusal, RefusalCode};

// A call's arguments as its command reads them: step 2 checked each against the registry, so one
// that is not what the command declares is `invalid` and never a fault.
#[derive(Clone, Copy)]
pub struct Arguments<'c> {
    args: &'c Json,
}

impl<'c> Arguments<'c> {
    pub fn new(call: &CommandCall<'c>) -> Self {
        Self { args: call.args() }
    }

    pub fn invalid() -> Refusal {
        Refusal::new(RefusalCode::Invalid)
    }

    pub fn value(&self, name: &str) -> Option<&'c Json> {
        self.args.get(name)
    }

    pub fn text(&self, name: &str) -> Result<&'c str, Refusal> {
        self.value(name).and_then(Json::as_str).ok_or_else(Self::invalid)
    }

    pub fn time(&self, name: &str) -> Result<EpochMs, Refusal> {
        self.value(name).and_then(EpochMs::parse).ok_or_else(Self::invalid)
    }

    pub fn id(&self, name: &str) -> Result<RecordId, Refusal> {
        self.text(name).map(RecordId::named)
    }

    // The tree a board named here governs.
    pub fn tree(&self, name: &str) -> Result<TreeId, Refusal> {
        TreeId::new(self.text(name)?).map_err(|_| Self::invalid())
    }

    // The members of an argument that is itself an object.
    pub fn within(&self, name: &str) -> Result<Self, Refusal> {
        let args = self.value(name).ok_or_else(Self::invalid)?;
        Ok(Self { args })
    }
}
