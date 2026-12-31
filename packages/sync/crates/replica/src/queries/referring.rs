use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::references::RecordName;
use crate::model::replica_meta::Replicas;
use crate::queries::arguments::ScopeType;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::slice::SliceReader;
use crate::views::candidates::Candidates;
use crate::views::view::{View, ViewKind, ViewPart, ViewSource};

// The records of one type a scope of the active replica shows that name a record in one of their fields, as drawn or as stored: a parent's children, and the holders of any other reference. A parent's children are found by the parent: by the key each row carries for it, and in the queue by the entries that touch it. No key finds the holders of another reference, so the type's rows are read for it, as a view of the type reads them.
#[derive(Debug)]
pub struct ReferringQuery {
    of_type: ScopeType,
    via: FieldDecl,
    target: RecordId,
    kind: ViewKind,
}

impl ReferringQuery {
    pub const NAME: &'static str = "referring";

    const NO_FIELD: FrameFault =
        FrameFault::shape("args.via", "a field of its type that names a record");

    // The records of a type that name `target` in the field named `via`, which is held to the type where the query is made: a field the type does not declare, or one that names no record, leads to none.
    pub fn new(
        of_type: ScopeType,
        via: &str,
        target: RecordId,
        kind: ViewKind,
    ) -> Result<Self, FrameFault> {
        let declared = of_type.type_decl().field(via);
        let naming = declared.filter(|declared| declared.names_records()).cloned();
        let via = naming.ok_or(Self::NO_FIELD)?;

        Ok(Self {
            of_type,
            via,
            target,
            kind,
        })
    }

    // Its arguments: the scope, the type, the field of that type that names a record, the id it names, and whether the held entries are drawn.
    pub fn decode(registry: &Registry, args: &Json) -> Result<Self, FrameFault> {
        let shape = FrameFault::shape;
        let read = ["id", "scope", "type", "via", "withHeld"];
        let members = args.as_object().filter(|members| members.holds_only(&read));
        let no_other =
            "a scope, a type, a field that names a record, an id and whether the held are drawn";
        let members = members.ok_or(shape("args", no_other))?;

        let kind = match members.get("withHeld").and_then(Json::as_bool) {
            Some(true) => ViewKind::Drawn,
            Some(false) => ViewKind::Stored,
            None => return Err(shape("args.withHeld", "true or false")),
        };
        let of_type = ScopeType::decode(registry, members)?;
        let via = members.get("via").and_then(Json::as_str).ok_or(Self::NO_FIELD)?;

        let target = members.get("id").and_then(|id| RecordId::new(id).ok());
        let target = target.ok_or(shape("args.id", "a record's id"))?;

        Self::new(of_type, via, target, kind)
    }
}

impl TypedQuery for ReferringQuery {
    type Answer = View;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        let drawn = self.of_type.basis();
        match self.kind {
            ViewKind::Drawn => drawn,
            ViewKind::Stored => drawn.with(BasisPart::Queue),
        }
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
        let type_decl = self.of_type.type_decl();
        let of_type = ViewPart::OneType(type_decl.id());
        // A store of no active replica holds no record that names another.
        let Some(active) = replicas.active() else {
            let nothing = ViewSource::new(scope.clone(), of_type, Vec::new());
            let view = View::new(registry, self.kind, &nothing, &Queue::new(Vec::new()));
            return Ok(view);
        };
        let handle = active.handle();

        if let Some(parent) = self.via.target().filter(|_| self.via.parent()) {
            let parent = registry.type_decl_by_id(parent).name();
            let parent = RecordName::new(parent, self.target.clone());
            let type_name = type_decl.name();
            let children =
                Candidates::read_children(reader, registry, handle, scope, type_name, &parent)?;
            let Some(children) = children else {
                return Err(Stopped::Lacking);
            };

            let view = children.view(registry, self.kind);
            return Ok(view.referring(&self.via, &self.target));
        }

        let source = ViewSource::read(reader, registry, handle, scope, &of_type)?;
        let writings = of_type.writings(registry, handle, scope);
        let queue = Queue::read(reader, registry, &writings, &Ending::none())?;
        let (Some(source), Some(queue)) = (source, queue) else {
            return Err(Stopped::Lacking);
        };

        let view = View::new(registry, self.kind, &source, &queue);
        Ok(view.referring(&self.via, &self.target))
    }
}
