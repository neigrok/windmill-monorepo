use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::order_key::OrderKey;

use crate::errors::{FrameFault, Stopped};
use crate::model::references::RecordName;
use crate::model::replica_meta::Replicas;
use crate::queries::arguments::ScopeType;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::slice::SliceReader;
use crate::views::list::ListDrop;
use crate::views::view::{Records, ViewPart, ViewSource};

// The key a commit would write for a record dropped into a list, below a member of it or at the top (D-25): what a product's function reads of a place before it says its gesture. None where the anchor stands in no list, which a commit refuses.
#[derive(Debug)]
pub struct AnchorPlaceQuery {
    of_type: ScopeType,
    field: Box<str>,
    dropped: RecordName,
    below: Option<RecordId>,
}

impl AnchorPlaceQuery {
    pub const NAME: &'static str = "anchorPlace";

    const NO_FIELD: FrameFault = FrameFault::shape(
        "args.field",
        "a field its type's records are in the order of",
    );

    // The list of a type in the order of the field named, held to the type where the query is made, and the record dropped into it, which may be one that is yet to be created.
    pub fn new(
        of_type: ScopeType,
        field: &str,
        dropped: RecordId,
        below: Option<RecordId>,
    ) -> Result<Self, FrameFault> {
        let declared = of_type.type_decl().field(field);
        let ordering = declared.filter(|declared| declared.orders_records());
        let field = ordering.ok_or(Self::NO_FIELD)?.name().into();
        let dropped = RecordName::new(of_type.type_decl().name(), dropped);

        Ok(Self {
            of_type,
            field,
            dropped,
            below,
        })
    }

    // Its arguments: the scope, the type, the field its records are in the order of, the id of the record dropped, and the id of the one it is dropped below, none at the top.
    pub fn decode(registry: &Registry, args: &Json) -> Result<Self, FrameFault> {
        let shape = FrameFault::shape;
        let read = ["below", "field", "id", "scope", "type"];
        let members = args.as_object().filter(|members| members.holds_only(&read));
        let members = members.ok_or(shape("args", "a scope, a type, a field and two ids"))?;

        let of_type = ScopeType::decode(registry, members)?;
        let field = members.get("field").and_then(Json::as_str).ok_or(Self::NO_FIELD)?;
        let dropped = members.get("id").and_then(|id| RecordId::new(id).ok());
        let dropped = dropped.ok_or(shape("args.id", "a record's id"))?;
        let below = match members.get("below") {
            None | Some(Json::Null) => None,
            Some(below) => {
                let below = RecordId::new(below);
                Some(below.map_err(|_| shape("args.below", "a record's id, or null at the top"))?)
            }
        };

        Self::new(of_type, field, dropped, below)
    }
}

impl TypedQuery for AnchorPlaceQuery {
    type Answer = Option<OrderKey>;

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
        // A store of no active replica takes no gesture, and holds no list.
        let Some(active) = replicas.active() else {
            return Ok(None);
        };
        let handle = active.handle();
        let scope = self.of_type.scope();

        // The record dropped and the one it is dropped below, in each of their forms, as a commit reads those its gesture names.
        let anchor = self.below.iter();
        let anchor = anchor.map(|below| RecordName::new(self.dropped.type_name(), below.clone()));
        let named: BTreeSet<RecordName> = anchor.chain([self.dropped.clone()]).collect();
        let named = ViewPart::Named(named);
        let source = ViewSource::read(reader, registry, handle, scope, &named)?;
        let writings = named.writings(handle, scope);
        let queue = Queue::read(reader, registry, &writings, &Ending::none())?;
        let (Some(source), Some(queue)) = (source, queue) else {
            return Err(Stopped::Lacking);
        };

        let records = Records::new(registry, &source, &queue);
        let drop = ListDrop::new(&records, &self.dropped, &self.field, self.below.as_ref());
        let Ok(drop) = drop else {
            return Ok(None);
        };
        let key = drop.key(reader, registry, handle, scope, &Ending::none())?;
        key.map(Some).ok_or(Stopped::Lacking)
    }
}
