use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_core::order_key::ListMember;

use crate::errors::{FrameFault, Stopped};
use crate::model::replica_meta::Replicas;
use crate::queries::arguments::ScopeType;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::store::slice::SliceReader;
use crate::views::candidates::{Candidates, ConfirmedBy};
use crate::views::list::ListDrop;
use crate::views::view::ViewKind;

// The last member of a list in what is stored, held entries left out: the record a drop at the bottom is dropped below (D-25). A list is the records of a type in the order of a field, and one of thousands is not loaded for its end.
#[derive(Debug)]
pub struct LastPlaceQuery {
    of_type: ScopeType,
    field: Box<str>,
}

impl LastPlaceQuery {
    pub const NAME: &'static str = "lastPlace";

    const NO_FIELD: FrameFault = FrameFault::shape(
        "args.field",
        "a field its type's records are in the order of",
    );

    // The list of a type in the order of the field named, which is held to the type where the query is made: a field the type does not declare, or one whose values are no places, orders none.
    pub fn new(of_type: ScopeType, field: &str) -> Result<Self, FrameFault> {
        let declared = of_type.type_decl().field(field);
        let ordering = declared.filter(|declared| declared.orders_records());
        let field = ordering.ok_or(Self::NO_FIELD)?.name().into();

        Ok(Self { of_type, field })
    }

    // Its arguments: the scope, the type, and the field its records are in the order of.
    pub fn decode(registry: &Registry, args: &Json) -> Result<Self, FrameFault> {
        let read = ["field", "scope", "type"];
        let members = args.as_object().filter(|members| members.holds_only(&read));
        let members = members.ok_or(FrameFault::shape("args", "a scope, a type and a field"))?;

        let of_type = ScopeType::decode(registry, members)?;
        let field = members.get("field").and_then(Json::as_str).ok_or(Self::NO_FIELD)?;

        Self::new(of_type, field)
    }
}

impl TypedQuery for LastPlaceQuery {
    type Answer = Option<ListMember>;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        self.of_type.basis().with(BasisPart::Queue)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // A store of no active replica holds no list.
        let Some(active) = replicas.active() else {
            return Ok(None);
        };
        let handle = active.handle();
        let scope = self.of_type.scope();
        let type_name = self.of_type.type_decl().name();

        // The last confirmed places are asked a few at a time, as a drop asks the first past its anchor: a queued move or delete may have taken a record from the place its row has, so each is folded in what is stored.
        let mut limit = ListDrop::FIRST_ROUND;
        loop {
            let last_places = ConfirmedBy::LastPlaces {
                field: &self.field,
                limit,
            };
            let ending = Candidates::read(
                reader,
                registry,
                handle,
                scope,
                type_name,
                last_places,
                &Ending::none(),
            )?;
            let Some(ending) = ending else {
                return Err(Stopped::Lacking);
            };

            let stored = ending.view(registry, ViewKind::Stored);
            let last: Option<ListMember> = stored.members(type_name, &self.field).into_iter().max();

            // The member the last row of a cut range is by its row: every row the range left out stands before it, those at its own place by their ids. A range that was cut tells nothing before that member, so one found before it, or none, is asked again of a longer range.
            let is_cut = ending.met().len() >= limit;
            let cut_at = ending.met().last().and_then(|row| {
                let mut places = row.row()?.record().lattices().places();
                let (_, key) = places.find(|(placed, _)| placed.name() == &*self.field)?;
                Some(ListMember::new(row.id().clone(), key.clone()))
            });
            let is_within_reach = match (&last, &cut_at) {
                (Some(last), Some(cut_at)) => last >= cut_at,
                (Some(_) | None, Some(_) | None) => false,
            };
            if !is_cut || is_within_reach {
                return Ok(last);
            }
            limit = limit.saturating_mul(ListDrop::ROUND_GROWTH);
        }
    }
}
