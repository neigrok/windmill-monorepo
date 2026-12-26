use product_roadmap::commands::create_roadmap::Founding;
use product_roadmap::ids::TreeId;
use sync_core::codes::RefusalCode;
use sync_core::id::{AccountId as EngineAccount, ScopeRef, TreeId as ScopeTree};
use sync_core::json::{Json, ObjectBuilder};
use sync_server::errors::{RuleError, StoreFault, TransientCause};
use sync_server::ports::product::{Locked, ProductCommand, ServerDelta};

use crate::calls::built::{BuiltCall, CallPart, Opened};
use crate::codec::RecordCodec;
use crate::commands::create_roadmap::CreateRoadmap;
use crate::commands::dispatch::RoadmapCommand;
use crate::errors::{RoadmapRefusal, StoredRefusal};

// A top-level roadmap as one call: the command that founds it whole, so a call cut short leaves nothing of it.
pub struct RoadmapCall {
    opening: RoadmapOpening,
    args: Json,
    scope: ScopeRef,
}

// What a founding opens with: the command its plan made, or, as its plan refused, a decline in its owner's account.
pub enum RoadmapOpening {
    Founds(Founding),
    Declines { owner: EngineAccount },
}

// A founding has no stage after its command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoadmapStage {}

impl RoadmapCall {
    pub fn new(opening: RoadmapOpening, args: &str) -> Self {
        let Ok(scope) = ScopeRef::new("self/roadmap") else {
            unreachable!("the caller's roadmap scope is a scope reference");
        };

        Self {
            opening,
            args: Json::String(args.into()),
            scope,
        }
    }
}

impl BuiltCall for RoadmapCall {
    type Receipt = TreeId;
    type Stage = RoadmapStage;
    type Refusal = RoadmapRefusal;

    fn tool(&self) -> &'static str {
        "create_tree"
    }

    fn args(&self) -> Json {
        self.args.clone()
    }

    fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    fn trees(&self) -> &[ScopeTree] {
        &[]
    }

    // A refused plan declines in the caller's account, transient and unstored: only a founding its request stored answers.
    async fn open<T, L: Locked<T>>(
        &self,
        codec: &RecordCodec,
        _locked: &mut L,
    ) -> Result<Opened<TreeId>, RuleError> {
        let founding = match &self.opening {
            RoadmapOpening::Founds(founding) => founding,
            RoadmapOpening::Declines { owner } => {
                let scopes = vec![codec.account_scope(owner)];
                return Err(RuleError::Store(StoreFault::Transient(
                    TransientCause::Declined { scopes },
                )));
            }
        };

        // `{scope, cmd: {name, args}}`: the command the opening admits, its arguments as the command takes them.
        let command = ObjectBuilder::new()
            .str("name", RoadmapCommand::CreateRoadmap.name())
            .json("args", CreateRoadmap::args(founding))
            .object();
        let intent = ObjectBuilder::new()
            .str("scope", &self.scope.to_string())
            .json("cmd", command)
            .object();
        Ok(Opened::Commanded { intent })
    }

    // The roadmap the command's `write` names.
    fn opened(&self, answer: &Json) -> Option<TreeId> {
        let written = answer.get("write")?.as_array()?.first()?.get("id")?.as_str()?;
        TreeId::new(written).ok()
    }

    fn stages(&self, _receipt: &TreeId, _finished: &[RoadmapStage]) -> Vec<RoadmapStage> {
        Vec::new()
    }

    fn stage_scope(&self, _codec: &RecordCodec, stage: &RoadmapStage) -> ScopeRef {
        match *stage {}
    }

    async fn missing<T, L: Locked<T>>(
        &self,
        _codec: &RecordCodec,
        _receipt: &TreeId,
        stage: &RoadmapStage,
        _locked: &mut L,
    ) -> Result<Vec<ServerDelta>, RuleError> {
        match *stage {}
    }

    fn refusal(&self, stored: &StoredRefusal) -> Option<RoadmapRefusal> {
        stored.is(&RefusalCode::IdTaken).then_some(RoadmapRefusal::IdTaken)
    }
}

impl CallPart for TreeId {
    fn to_json(&self) -> Json {
        Json::String(self.text().into())
    }

    fn decode(part: &Json) -> Option<Self> {
        TreeId::new(part.as_str()?).ok()
    }
}

impl CallPart for RoadmapStage {
    fn to_json(&self) -> Json {
        match *self {}
    }

    fn decode(_part: &Json) -> Option<Self> {
        None
    }
}
