use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::Json;

use crate::errors::{BodyError, FrameFault};
use crate::outcome::Answer;
use crate::store::slice::SliceReader;
use crate::views::view::{View, ViewKind, ViewSource, ViewTypes};

// A scope's records in the active replica, as drawn or as stored.
#[derive(Debug)]
pub struct ViewQuery {
    scope: ScopeRef,
    kind: ViewKind,
}

impl ViewQuery {
    pub const NAME: &'static str = "view";

    pub fn new(scope: ScopeRef, kind: ViewKind) -> Self {
        Self { scope, kind }
    }

    // The arguments of the corpus's step: the scope, and whether the held entries are drawn.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["scope", "withHeld"]));
        let no_other = FrameFault::shape("args", "a scope and whether the held are drawn");
        let members = members.ok_or(no_other)?;

        let kind = match members.get("withHeld").and_then(Json::as_bool) {
            Some(true) => ViewKind::Drawn,
            Some(false) => ViewKind::Stored,
            None => return Err(FrameFault::shape("args.withHeld", "true or false")),
        };
        let scope = members.get("scope").and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
        let scope = scope.ok_or(FrameFault::shape("args.scope", "a scope"))?;

        Ok(Self::new(scope, kind))
    }

    pub(crate) fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Option<Answer>, BodyError> {
        let Some(source) = ViewSource::read(reader, registry, &self.scope, ViewTypes::Every)?
        else {
            return Ok(None);
        };

        let view = View::new(registry, self.kind, &source);
        Ok(Some(Answer::View(view)))
    }
}
