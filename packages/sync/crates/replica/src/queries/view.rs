use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::queries::arguments::ScopePart;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::slice::SliceReader;
use crate::views::view::{View, ViewKind};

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
        let of = ScopePart::decode(registry, members)?;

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
        let (source, queue) = self.of.read(registry, reader)?;

        let view = View::new(registry, self.kind, &source, &queue);
        Ok(view)
    }
}
