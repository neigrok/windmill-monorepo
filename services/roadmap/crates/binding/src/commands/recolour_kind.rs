use std::slice;
use std::sync::Arc;

use domain::commands::recolour_kind::Recolouring;
use domain::ids::KindId;
use domain::records::Hue;
use domain::roadmap::Roadmap;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_server::errors::RuleError;
use sync_server::ports::product::{CommandCall, CommandOutcome, Locked};
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::WireRefusals;
use crate::held::HeldRows;

// `roadmap.recolourKind`: the kind's hue, and the colour of every step wearing its former hue.
pub struct RecolourKind {
    codec: Arc<RecordCodec>,
    refusals: Arc<WireRefusals>,
}

impl RecolourKind {
    pub fn new(codec: Arc<RecordCodec>, refusals: Arc<WireRefusals>) -> Self {
        Self { codec, refusals }
    }

    pub fn recolouring(&self, call: &CommandCall<'_>) -> Result<Recolouring, Refusal> {
        let args = call.args();
        let kind = args.get("kind").and_then(Json::as_str).and_then(|id| KindId::new(id).ok());
        let hue = args.get("hue").and_then(Json::as_str);
        let hue = hue.and_then(|name| Hue::palette().into_iter().find(|hue| hue.name() == name));
        let (Some(kind), Some(hue)) = (kind, hue) else {
            return Err(Refusal::new(RefusalCode::Invalid));
        };

        let tree = self.codec.held_tree(call.intent().scope());
        Ok(Recolouring::new(tree, kind, hue))
    }

    // The steps read are the tree's alive ones: a dead wearer waits for a read of a type's rows, dead included.
    pub async fn run<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let recolouring = self.recolouring(call)?;

        let own = locked.own_scope();
        let kind = RecordId::named(recolouring.kind().as_str());
        let kind_type = self.codec.type_decl(RoadmapType::Kind).id();
        let kinds = locked.find_stored(&own, kind_type, slice::from_ref(&kind)).await?;
        let node_type = self.codec.type_decl(RoadmapType::Node).id();
        let alive = locked.find_alive_rows(&own).await?;
        let steps = alive.into_iter().filter(|row| row.record().type_decl().id() == node_type);
        let rows =
            HeldRows::new().with_found(own.key(), kinds).with_stored(own.key(), steps.collect());

        let held = rows.stored(&self.codec)?;
        let tree = self.codec.held_tree(own.key());
        let roadmap = held.roadmap(tree);
        let kind = roadmap.and_then(|roadmap| roadmap.kind(recolouring.kind()));
        let steps = roadmap.map_or(&[][..], Roadmap::steps);

        let changes = recolouring
            .recolour(kind, steps)
            .map_err(|refusal| self.refusals.command_refusal(&refusal))?;

        let account = self.codec.account_scope(call.intent().caller());
        let effects = self.codec.command_effects(&changes, &account, rows.stamps());
        Ok(CommandOutcome::new(effects, Vec::new(), None))
    }
}
