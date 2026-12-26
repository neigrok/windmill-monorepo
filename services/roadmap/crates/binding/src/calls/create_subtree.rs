use std::collections::BTreeMap;

use product_roadmap::commands::create_subtree::Planting;
use product_roadmap::ids::{TreeId, TreeSeq};
use product_roadmap::plans::planned::BornLegend;
use sync_core::codes::RefusalCode;
use sync_core::id::{RecordKey, ScopeRef, TreeId as ScopeTree};
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_server::errors::{RuleError, StoreFault, TransientCause};
use sync_server::ports::product::{Locked, ProductCommand, ServerDelta};
use sync_server::ports::store::RowAddress;

use crate::calls::built::{BuiltCall, CallPart, Opened};
use crate::codec::{RecordCodec, RoadmapType};
use crate::commands::dispatch::RoadmapCommand;
use crate::errors::{StoredRefusal, SubtreeRefusal};

// A step's subtree as one call: the command that plants it whole, then the sent legend over the one it planted.
pub struct SubtreeCall {
    opening: SubtreeOpening,
    legend: Option<BornLegend>,
    args: Json,
    scope: ScopeRef,
}

// What a planting opens with: the command its plan placed, or, as its plan refused, a decline on the holder.
pub enum SubtreeOpening {
    Plants(Planting),
    Declines { holder: TreeId, proposed: TreeId },
}

impl SubtreeCall {
    pub fn new(opening: SubtreeOpening, legend: Option<BornLegend>, args: &str) -> Self {
        let Ok(scope) = ScopeRef::new("self/roadmap") else {
            unreachable!("the caller's roadmap scope is a scope reference");
        };

        Self {
            opening,
            legend,
            args: Json::String(args.into()),
            scope,
        }
    }

    pub fn holder(&self) -> TreeId {
        match &self.opening {
            SubtreeOpening::Plants(planting) => planting.tree(),
            SubtreeOpening::Declines { holder, .. } => *holder,
        }
    }

    pub fn proposed(&self) -> TreeId {
        match &self.opening {
            SubtreeOpening::Plants(planting) => planting.subtree(),
            SubtreeOpening::Declines { proposed, .. } => *proposed,
        }
    }
}

impl BuiltCall for SubtreeCall {
    type Receipt = SubtreePlanted;
    type Stage = SubtreeStage;
    type Refusal = SubtreeRefusal;

    fn tool(&self) -> &'static str {
        "create_subtree"
    }

    fn args(&self) -> Json {
        self.args.clone()
    }

    fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    // The command declares the holder and the branch itself, under its own locks.
    fn trees(&self) -> &[ScopeTree] {
        &[]
    }

    // A refused plan declines on its holder, transient and unstored: only a planting its request stored answers it.
    async fn open<T, L: Locked<T>>(
        &self,
        codec: &RecordCodec,
        _locked: &mut L,
    ) -> Result<Opened<SubtreePlanted>, RuleError> {
        let planting = match &self.opening {
            SubtreeOpening::Plants(planting) => planting,
            SubtreeOpening::Declines { holder, .. } => {
                let scopes = vec![codec.tree_scope(*holder)];
                return Err(RuleError::Store(StoreFault::Transient(
                    TransientCause::Declined { scopes },
                )));
            }
        };

        // `{scope, cmd: {name, args}}`: the command the opening admits, its arguments as the command takes them.
        let text = |tree: TreeId| Json::String(tree.text().into());
        let args = BTreeMap::from([
            (Box::from("tree"), text(planting.tree())),
            (Box::from("root"), text(planting.root())),
            (
                Box::from("step"),
                Json::String(planting.step().as_str().into()),
            ),
            (Box::from("subtree"), text(planting.subtree())),
        ]);
        let command = BTreeMap::from([
            (
                Box::from("name"),
                Json::String(RoadmapCommand::CreateSubtree.name().into()),
            ),
            (Box::from("args"), Json::Object(Object::new(args))),
        ]);
        let intent = BTreeMap::from([
            (
                Box::from("scope"),
                Json::String(self.scope.to_string().into()),
            ),
            (Box::from("cmd"), Json::Object(Object::new(command))),
        ]);
        Ok(Opened::Commanded {
            intent: Json::Object(Object::new(intent)),
        })
    }

    // The subtree the command's `write` names, the planted one where it is the proposed id, and the holder's seq after.
    fn opened(&self, answer: &Json) -> Option<SubtreePlanted> {
        let written = answer.get("write")?.as_array()?.first()?.get("id")?.as_str()?;
        let subtree = TreeId::new(written).ok()?;

        let holder = ScopeRef::Tree(ScopeTree::new(&self.holder().text()).ok()?).to_string();
        let effects = answer.get("detail")?.get("windmillKit")?.get("effects")?.as_array()?;
        let held = effects
            .iter()
            .find(|effect| effect.get("scope").and_then(Json::as_str) == Some(holder.as_str()))?;
        let holder_seq = held.get("seq")?.as_number()?.safe_count()?;

        Some(SubtreePlanted::new(
            subtree,
            subtree == self.proposed(),
            TreeSeq::new(holder_seq),
        ))
    }

    fn stages(&self, receipt: &SubtreePlanted, _finished: &[SubtreeStage]) -> Vec<SubtreeStage> {
        match (receipt.created(), &self.legend) {
            (true, Some(_)) => vec![SubtreeStage::Legend],
            (true, None) | (false, Some(_) | None) => Vec::new(),
        }
    }

    fn stage_scope(&self, codec: &RecordCodec, stage: &SubtreeStage) -> ScopeRef {
        match stage {
            SubtreeStage::Legend => ScopeRef::Tree(codec.scope_tree(self.proposed())),
        }
    }

    // The sent legend over the kinds the command planted, as the subtree's lock holds them.
    async fn missing<T, L: Locked<T>>(
        &self,
        codec: &RecordCodec,
        _receipt: &SubtreePlanted,
        stage: &SubtreeStage,
        locked: &mut L,
    ) -> Result<Vec<ServerDelta>, RuleError> {
        match stage {
            SubtreeStage::Legend => {}
        }
        let Some(legend) = &self.legend else {
            return Ok(Vec::new());
        };

        let own = locked.own_scope();
        let kind_type = codec.type_decl(RoadmapType::Kind);
        let rows = locked.find_rows(&own, kind_type).await?;

        let mut held = Vec::new();
        for row in &rows {
            let key = RecordKey::new(kind_type.id(), row.id().clone());
            let address = RowAddress::new(own.key().clone(), key);
            held.push(codec.kind(&address, row.record())?);
        }

        let replanted = legend.replanted(&held);
        Ok(codec.roadmap_write_deltas(&replanted))
    }

    fn refusal(&self, stored: &StoredRefusal) -> Option<SubtreeRefusal> {
        if stored.code() == SubtreeRefusal::STEP_OPENS_A_TREE {
            return Some(SubtreeRefusal::StepOpensATree);
        }
        if stored.code() == SubtreeRefusal::DEPTH_LIMIT {
            return Some(SubtreeRefusal::DepthLimit);
        }
        if stored.is(&RefusalCode::UnknownRecord) {
            return Some(SubtreeRefusal::StepGone);
        }
        None
    }
}

// What a planting answered: the subtree the step owns, whether this call planted it, and the holder's seq after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtreePlanted {
    subtree: TreeId,
    created: bool,
    holder_seq: TreeSeq,
}

impl SubtreePlanted {
    pub fn new(subtree: TreeId, created: bool, holder_seq: TreeSeq) -> Self {
        Self {
            subtree,
            created,
            holder_seq,
        }
    }

    pub fn subtree(&self) -> TreeId {
        self.subtree
    }

    pub fn created(&self) -> bool {
        self.created
    }

    pub fn holder_seq(&self) -> TreeSeq {
        self.holder_seq
    }
}

impl CallPart for SubtreePlanted {
    fn to_json(&self) -> Json {
        let receipt = BTreeMap::from([
            (
                Box::from("subtree"),
                Json::String(self.subtree.text().into()),
            ),
            (Box::from("created"), Json::Bool(self.created)),
            (
                Box::from("holderSeq"),
                Json::Number(Number::count(self.holder_seq.value())),
            ),
        ]);
        Json::Object(Object::new(receipt))
    }

    fn decode(part: &Json) -> Option<Self> {
        let subtree = TreeId::new(part.get("subtree")?.as_str()?).ok()?;
        let created = part.get("created")?.as_bool()?;
        let holder_seq = part.get("holderSeq")?.as_number()?.safe_count()?;

        Some(SubtreePlanted::new(
            subtree,
            created,
            TreeSeq::new(holder_seq),
        ))
    }
}

// The one stage after a planting: the sent legend, written over the default one the command planted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubtreeStage {
    Legend,
}

impl CallPart for SubtreeStage {
    fn to_json(&self) -> Json {
        match self {
            SubtreeStage::Legend => Json::String("legend".into()),
        }
    }

    fn decode(part: &Json) -> Option<Self> {
        match part.as_str()? {
            "legend" => Some(SubtreeStage::Legend),
            _ => None,
        }
    }
}
