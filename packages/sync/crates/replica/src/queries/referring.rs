use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::replica_meta::Replicas;
use crate::outcome::Answer;
use crate::queries::scope_type::ScopeType;
use crate::queue::value::Queue;
use crate::store::slice::SliceReader;
use crate::views::candidates::{Candidates, ConfirmedBy};
use crate::views::view::{View, ViewKind, ViewPart, ViewSource};

// The records of one type a scope of the active replica shows that name a record in one of their fields, as drawn or as stored: a parent's children, and the holders of any other reference. A parent's children are found by the key each row carries for its parent, with what is queued for the type. No key finds the holders of another reference, so the type's rows are read for it, as a view of the type reads them.
#[derive(Debug)]
pub struct ReferringQuery {
    of_type: ScopeType,
    via: FieldDecl,
    target: RecordId,
    kind: ViewKind,
}

impl ReferringQuery {
    pub const NAME: &'static str = "referring";

    pub fn new(of_type: ScopeType, via: FieldDecl, target: RecordId, kind: ViewKind) -> Self {
        Self {
            of_type,
            via,
            target,
            kind,
        }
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

        let via = members.get("via").and_then(Json::as_str);
        let via = via.and_then(|via| of_type.type_decl().field(via));
        let via = via.filter(|via| via.target().is_some()).cloned();
        let via = via.ok_or(shape("args.via", "a field of its type that names a record"))?;

        let target = members.get("id").and_then(|id| RecordId::new(id).ok());
        let target = target.ok_or(shape("args.id", "a record's id"))?;

        Ok(Self::new(of_type, via, target, kind))
    }

    pub(crate) fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Answer, Stopped> {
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
            return Ok(Answer::View(view));
        };
        let handle = active.handle();

        if self.via.parent() {
            let children = ConfirmedBy::Parent(&self.target);
            let children =
                Candidates::read(reader, registry, handle, scope, type_decl.name(), children)?;
            let Some(children) = children else {
                return Err(Stopped::Lacking);
            };

            let view = children.view(registry, self.kind);
            return Ok(Answer::View(view.referring(&self.via, &self.target)));
        }

        let source = ViewSource::read(reader, registry, handle, scope, &of_type)?;
        let writings = of_type.writings(handle, scope);
        let queue = Queue::read(reader, registry, &writings)?;
        let (Some(source), Some(queue)) = (source, queue) else {
            return Err(Stopped::Lacking);
        };

        let view = View::new(registry, self.kind, &source, &queue);
        Ok(Answer::View(view.referring(&self.via, &self.target)))
    }
}
