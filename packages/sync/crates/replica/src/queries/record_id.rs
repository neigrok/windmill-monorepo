use std::collections::BTreeSet;

use sync_core::declarations::identity::Identity;
use sync_core::declarations::registry::Registry;
use sync_core::id::{MintRecipe, RecordId};
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::model::references::RecordName;
use crate::model::replica_meta::Replicas;
use crate::model::scope_records::SpentId;
use crate::queries::arguments::ScopeType;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::slice::{Found, SliceReader};
use crate::views::view::{View, ViewKind, ViewPart, ViewSource};

// An id for a record a product's function is about to create, of a type whose ids its host mints: the first its type's recipe makes of the random bytes that the function was not given before, that its scope draws no record under and that it has not spent. It is asked by its name, as a commit asks a minted id, so no other record of the type is loaded.
#[derive(Debug)]
pub struct RecordIdQuery {
    of_type: ScopeType,
    recipe: MintRecipe,
    // The ids the function was given before, which its host keeps.
    taken: BTreeSet<Box<str>>,
    draws: Vec<u8>,
}

impl RecordIdQuery {
    pub const NAME: &'static str = "recordId";

    // An id of a type whose records are born, by the recipe the registry gives that type: a keyed record's id and a singleton's are its product's to say.
    pub fn new(
        of_type: ScopeType,
        taken: BTreeSet<Box<str>>,
        draws: Vec<u8>,
    ) -> Result<Self, FrameFault> {
        let recipe = match of_type.type_decl().identity() {
            Identity::Minted { mint, .. } | Identity::Derived { mint, .. } => mint.clone(),
            Identity::Keyed { .. } | Identity::Singleton { .. } => {
                return Err(FrameFault::shape(
                    "args.type",
                    "a type whose records are born",
                ));
            }
        };

        Ok(Self {
            of_type,
            recipe,
            taken,
            draws,
        })
    }

    // The same question with more random bytes, which follow those it was given: what those minted stays as it was.
    pub fn with_draws(mut self, drawn: &[u8]) -> Self {
        self.draws.extend_from_slice(drawn);
        self
    }

    // Its arguments: the scope, the type, and the ids already given. It takes the random bytes its host drew, which may be none: it lacks as many as an id takes.
    pub fn decode(registry: &Registry, args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let shape = FrameFault::shape;
        let read = ["scope", "taken", "type"];
        let members = args.as_object().filter(|members| members.holds_only(&read));
        let members = members.ok_or(shape("args", "a scope, a type and the ids already given"))?;

        let of_type = ScopeType::decode(registry, members)?;

        let no_ids = shape("args.taken", "the ids already given, each a text");
        let taken = members.get("taken").and_then(Json::as_array).ok_or(no_ids.clone())?;
        let taken = taken.iter().map(|id| id.as_str().map(Box::from));
        let taken = taken.collect::<Option<BTreeSet<Box<str>>>>().ok_or(no_ids)?;

        let draws = given.take_draws()?;

        Self::new(of_type, taken, draws)
    }
}

impl TypedQuery for RecordIdQuery {
    type Answer = RecordId;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    // It is asked for one write and shown nobody.
    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Store)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        let scope = self.of_type.scope();
        let type_name = self.of_type.type_decl().name();

        let mut bytes = self.draws.iter();
        loop {
            // Bytes that ran out are asked for again: those given, and what one more id asks of its recipe.
            let Some(minted) = self.recipe.mint(&mut bytes) else {
                let draws = self.draws.len().saturating_add(self.recipe.draws());
                return Err(Stopped::LackingDraws(draws));
            };
            if self.taken.contains(minted.as_str()) {
                continue;
            }
            let id = RecordId::named(&minted);

            // A store of no active replica draws no record and spent no id.
            let Some(active) = replicas.active() else {
                return Ok(id);
            };
            let handle = active.handle();

            // The id is taken where its scope draws a record under it, a dead one too, or spent it: its spent id, its row and what is queued for it are asked together.
            let spent = reader.find(&SpentId::key(handle, scope, type_name, &id));
            let named = ViewPart::Named(BTreeSet::from([RecordName::new(type_name, id.clone())]));
            let source = ViewSource::read(reader, registry, handle, scope, &named)?;
            let writings = named.writings(registry, handle, scope);
            let queue = Queue::read(reader, registry, &writings, &Ending::none())?;
            let (Some(source), Some(queue), false) = (source, queue, spent == Found::Lacking)
            else {
                return Err(Stopped::Lacking);
            };

            // One that is taken is minted again, of the bytes that follow.
            let drawn = View::new(registry, ViewKind::Drawn, &source, &queue);
            if drawn.records().is_empty() && spent == Found::Absent {
                return Ok(id);
            }
        }
    }
}
