use std::collections::BTreeSet;
use std::slice;
use std::sync::Arc;

use product_roadmap::commands::create_roadmap::Founding;
use product_roadmap::ids::{FolderId, FracKey, KindId, ProposedId, TreeId};
use product_roadmap::records::{Hue, Kind};
use product_roadmap::time::RecordStamp;
use sync_core::codes::RefusalCode;
use sync_core::id::RecordId;
use sync_core::json::{Json, ObjectBuilder};
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, Declared, Discovery, IdState, Locked,
};
use sync_server::refusal::Refusal;

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::WireRefusals;
use crate::held::HeldRows;

// `roadmap.createRoadmap`: founds a top-level roadmap whole, its record, its title and its kinds in one intent.
pub struct CreateRoadmap {
    codec: Arc<RecordCodec>,
    refusals: Arc<WireRefusals>,
}

impl CreateRoadmap {
    pub fn new(codec: Arc<RecordCodec>, refusals: Arc<WireRefusals>) -> Self {
        Self { codec, refusals }
    }

    // `{tree, title, folder?, kinds}`: the founding as the call sends it, each kind `{id, hue, label, description, ord}`.
    pub fn args(founding: &Founding) -> Json {
        let kinds = founding.kinds().iter().map(|kind| {
            let ord = kind.ord().map_or("", FracKey::as_str);
            let kind = ObjectBuilder::new()
                .str("id", kind.id().as_str())
                .str("hue", kind.hue().name())
                .str("label", kind.label())
                .str("description", kind.description())
                .str("ord", ord);
            kind.object()
        });

        let args = ObjectBuilder::new()
            .str("tree", &founding.tree().text())
            .str("title", founding.title())
            .json("kinds", Json::Array(kinds.collect()));
        let args = match founding.folder() {
            Some(folder) => args.str("folder", &folder.text()),
            None => args,
        };
        args.object()
    }

    // The founding the arguments name; any that is not one is refused `invalid`.
    pub fn founding(&self, args: &Json) -> Result<Founding, Refusal> {
        let invalid = || Refusal::new(RefusalCode::Invalid);

        let tree = args.get("tree").and_then(Json::as_str).and_then(|id| TreeId::new(id).ok());
        let title = args.get("title").and_then(Json::as_str);
        let (Some(tree), Some(title)) = (tree, title) else {
            return Err(invalid());
        };

        let folder = match args.get("folder") {
            Some(folder) => {
                let folder = folder.as_str().and_then(|id| FolderId::new(id).ok());
                Some(folder.ok_or_else(invalid)?)
            }
            None => None,
        };

        let Some(sent) = args.get("kinds").and_then(Json::as_array) else {
            return Err(invalid());
        };
        let mut kinds = Vec::new();
        for kind in sent {
            let text = |name: &str| kind.get(name).and_then(Json::as_str);
            let id = text("id").and_then(|id| KindId::new(id).ok());
            let hue = text("hue")
                .and_then(|name| Hue::palette().into_iter().find(|hue| hue.name() == name));
            let (Some(id), Some(hue), Some(label), Some(description), Some(ord)) =
                (id, hue, text("label"), text("description"), text("ord"))
            else {
                return Err(invalid());
            };

            let born = Kind::new(id, RecordStamp::Unstamped)
                .with_ord(FracKey::new(ord))
                .with_hue(hue)
                .with_label(label.to_owned())
                .with_description(description.to_owned());
            kinds.push(born);
        }

        Ok(Founding::new(tree, title.to_owned(), folder, kinds))
    }

    // The roadmap's own scope, which its record creates.
    pub async fn declare<T, D: Discovery<T>>(
        &self,
        call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let founding = self.founding(call.args())?;

        let scopes = BTreeSet::from([self.codec.tree_scope(founding.tree())]);
        Ok(Declared::new(scopes))
    }

    // Under the locks: a free id is founded, its record in the caller's account and its title and kinds in its scope.
    pub async fn run<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let founding = self.founding(call.args())?;

        let own = locked.own_scope();
        let tree = RecordId::named(&founding.tree().text());
        let tree_decl = self.codec.type_decl(RoadmapType::Tree);
        let states = locked.find_id_states(&own, tree_decl, slice::from_ref(&tree)).await?;
        let proposed = match states.values().all(|state| matches!(state, IdState::None)) {
            true => ProposedId::Free,
            false => ProposedId::Taken,
        };

        let changes =
            founding.create(proposed).map_err(|refusal| self.refusals.command_refusal(&refusal))?;

        let rows = HeldRows::new();
        let effects = self.codec.command_effects(&changes, own.key(), rows.stamps());
        let write = self.codec.planted_writes(&changes);
        Ok(CommandOutcome::new(effects, write, None))
    }
}

#[cfg(test)]
mod tests {
    use sync_core::jcs::Canonical;

    use crate::binding::RoadmapBinding;

    use super::*;

    #[test]
    fn a_founding_reads_back_from_the_arguments_its_call_sends_and_malformed_ones_are_invalid() {
        let binding = RoadmapBinding::new().unwrap();
        let refusals = WireRefusals::new(binding.registry()).unwrap();
        let command = CreateRoadmap::new(Arc::clone(binding.codec()), Arc::new(refusals));
        let sailing = Kind::new(KindId::new("sailing").unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_hue(Hue::Sky)
            .with_label("Sailing".to_owned())
            .with_description("Time on the water".to_owned());
        let founding = Founding::new(
            TreeId::new("t_00000000000000a1").unwrap(),
            "Learn to sail".to_owned(),
            Some(FolderId::new("f_0000000000000001").unwrap()),
            vec![sailing],
        );

        let args = CreateRoadmap::args(&founding);
        let unhued = Json::parse(
            br#"{"tree":"t_00000000000000a1","title":"Learn to sail","kinds":[{"id":"sailing","hue":"teal","label":"Sailing","description":"","ord":"a0"}]}"#,
        )
        .unwrap();
        let misfiled = Json::parse(
            br#"{"tree":"t_00000000000000a1","title":"Learn to sail","folder":"Big folder","kinds":[{"id":"sailing","hue":"sky","label":"Sailing","description":"Time on the water","ord":"a0"}]}"#,
        )
        .unwrap();

        assert_eq!(
            Canonical::new(&args).as_str(),
            r#"{"folder":"f_0000000000000001","kinds":[{"description":"Time on the water","hue":"sky","id":"sailing","label":"Sailing","ord":"a0"}],"title":"Learn to sail","tree":"t_00000000000000a1"}"#
        );
        assert_eq!(command.founding(&args), Ok(founding));
        assert_eq!(
            [command.founding(&unhued), command.founding(&misfiled)],
            [
                Err(Refusal::new(RefusalCode::Invalid)),
                Err(Refusal::new(RefusalCode::Invalid))
            ]
        );
    }
}
