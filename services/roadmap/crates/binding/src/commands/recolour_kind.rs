use std::slice;
use std::sync::Arc;

use domain::ids::KindId;
use domain::records::Hue;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::record::LifeState;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandDelta, CommandOutcome, Effects, Locked, WriteStamp,
};
use sync_server::ports::store::Stored;
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::{RecordCodec, RoadmapType};

// `roadmap.recolourKind`: the kind's hue, and the colour of every step wearing its former hue.
pub struct RecolourKind {
    codec: Arc<RecordCodec>,
}

impl RecolourKind {
    pub fn new(codec: Arc<RecordCodec>) -> Self {
        Self { codec }
    }

    pub async fn run<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let args = call.args();
        let kind = args.get("kind").and_then(Json::as_str).and_then(|id| KindId::new(id).ok());
        let hue = args.get("hue").and_then(Json::as_str);
        let hue = hue.and_then(|name| Hue::palette().into_iter().find(|hue| hue.name() == name));
        let (Some(kind), Some(hue)) = (kind, hue) else {
            return Err(Refusal::new(RefusalCode::Invalid).into());
        };

        let own = locked.own_scope();
        let kind_id = RecordId::named(kind.as_str());
        let kind_type = self.codec.type_decl(RoadmapType::Kind).id();
        let stored = locked.find_stored(&own, kind_type, slice::from_ref(&kind_id)).await?;
        let Some(Stored::Row(kind_row)) = stored.into_iter().next() else {
            return Err(Refusal::new(RefusalCode::UnknownRecord).into());
        };
        let address = self.codec.address(own.key(), RoadmapType::Kind, &kind_id);
        let held = self.codec.kind(&address, kind_row.record().lattices())?;
        if held.hue() == hue {
            return Ok(CommandOutcome::new(Effects::new(), Vec::new(), None));
        }

        let mut effects = Effects::new();
        let recoloured = self.codec.existing(RoadmapType::Kind, &kind_row);
        let recoloured = match kind_row.record().is_alive() {
            true => recoloured,
            false => recoloured.with_life(LifeState::Alive, WriteStamp::Minted),
        };
        let hue_name = Json::String(hue.name().into());
        let recoloured =
            self.codec.register(recoloured, RoadmapType::Kind, "hue", hue_name.clone());
        effects.push(own.key().clone(), CommandDelta::new(recoloured));

        let node_type = self.codec.type_decl(RoadmapType::Node).id();
        for row in locked.find_alive_rows(&own).await? {
            if row.record().type_decl().id() != node_type {
                continue;
            }
            let address = self.codec.address(own.key(), RoadmapType::Node, row.id());
            let step = self.codec.step(&address, row.record().lattices())?;
            if step.color() != held.hue() {
                continue;
            }
            let delta = self.codec.existing(RoadmapType::Node, &row);
            let delta = self.codec.register(delta, RoadmapType::Node, "color", hue_name.clone());
            effects.push(own.key().clone(), CommandDelta::new(delta));
        }
        Ok(CommandOutcome::new(effects, Vec::new(), None))
    }
}
