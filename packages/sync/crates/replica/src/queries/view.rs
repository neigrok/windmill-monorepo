use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::replica_meta::Replicas;
use crate::queries::arguments::{ScopeNames, ScopePart, ScopeType};
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::slice::SliceReader;
use crate::views::view::{View, ViewKind, ViewSource};

// A scope's records in the active replica, as drawn or as stored: all of them, those of one type, or those named alone.
#[derive(Debug)]
pub struct ViewQuery {
    of: ScopePart,
    kind: ViewKind,
}

impl ViewQuery {
    pub const NAME: &'static str = "view";

    pub fn new(of: ScopePart, kind: ViewKind) -> Self {
        Self { of, kind }
    }

    pub fn of(&self) -> &ScopePart {
        &self.of
    }

    // The arguments of the corpus's step, the scope and whether the held entries are drawn, which ask for every record. With `names`, each a type and an id, the records named are asked for and no other is loaded; with `type`, the records of that type, by the one range their rows are.
    pub fn decode(registry: &Registry, args: &Json) -> Result<Self, FrameFault> {
        let read = ["names", "scope", "type", "withHeld"];
        let members = args.as_object().filter(|members| members.holds_only(&read));
        let no_other = "a scope, whether the held are drawn, and the names of records or one type";
        let members = members.ok_or(FrameFault::shape("args", no_other))?;

        let kind = match members.get("withHeld").and_then(Json::as_bool) {
            Some(true) => ViewKind::Drawn,
            Some(false) => ViewKind::Stored,
            None => return Err(FrameFault::shape("args.withHeld", "true or false")),
        };
        let of = match (members.get("names"), members.get("type")) {
            (None, None) => {
                let scope = members.get("scope").and_then(Json::as_str);
                let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
                ScopePart::Whole(scope.ok_or(FrameFault::shape("args.scope", "a scope"))?)
            }
            (None, Some(_)) => ScopePart::OneType(ScopeType::decode(registry, members)?),
            (Some(_), None) => ScopePart::Named(ScopeNames::decode(members)?),
            (Some(_), Some(_)) => {
                return Err(FrameFault::shape(
                    "args",
                    "the names of records or one type, and not both",
                ));
            }
        };

        Ok(Self::new(of, kind))
    }
}

impl TypedQuery for ViewQuery {
    type Answer = View;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        let drawn = self.of.basis();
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
        let scope = self.of.scope();
        let part = self.of.view_part();
        // A store of no active replica holds nothing a view draws.
        let Some(active) = replicas.active() else {
            let nothing = ViewSource::new(scope.clone(), part, Vec::new());
            let view = View::new(registry, self.kind, &nothing, &Queue::new(Vec::new()));
            return Ok(view);
        };
        let handle = active.handle();

        // The scope's rows and what is queued for them are asked together, so one load brings both.
        let source = ViewSource::read(reader, registry, handle, scope, &part)?;
        let writings = part.writings(handle, scope);
        let queue = Queue::read(reader, registry, &writings, &Ending::none())?;
        let (Some(source), Some(queue)) = (source, queue) else {
            return Err(Stopped::Lacking);
        };

        let view = View::new(registry, self.kind, &source, &queue);
        Ok(view)
    }
}
