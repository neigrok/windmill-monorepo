use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ScopeRef};
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::references::RecordName;
use crate::model::replica_meta::Replicas;
use crate::outcome::Answer;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::slice::SliceReader;
use crate::views::view::{View, ViewKind, ViewPart, ViewSource};

// A scope's records in the active replica, as drawn or as stored: all of them, or those named alone.
#[derive(Debug)]
pub struct ViewQuery {
    scope: ScopeRef,
    kind: ViewKind,
    part: ViewPart,
}

impl ViewQuery {
    pub const NAME: &'static str = "view";

    pub fn new(scope: ScopeRef, kind: ViewKind, part: ViewPart) -> Self {
        Self { scope, kind, part }
    }

    // The arguments of the corpus's step, the scope and whether the held entries are drawn, which ask for every record. With `names`, each a type and an id, the records named are asked for and no other is loaded.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let read = ["names", "scope", "withHeld"];
        let members = args.as_object().filter(|members| members.holds_only(&read));
        let no_other = "a scope, whether the held are drawn, and the names of records";
        let members = members.ok_or(FrameFault::shape("args", no_other))?;

        let kind = match members.get("withHeld").and_then(Json::as_bool) {
            Some(true) => ViewKind::Drawn,
            Some(false) => ViewKind::Stored,
            None => return Err(FrameFault::shape("args.withHeld", "true or false")),
        };
        let scope = members.get("scope").and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
        let scope = scope.ok_or(FrameFault::shape("args.scope", "a scope"))?;

        let Some(names) = members.get("names") else {
            return Ok(Self::new(scope, kind, ViewPart::Whole));
        };
        // A name said twice is no list of names: nothing a call says is dropped.
        let no_names = FrameFault::shape("args.names", "each a type and an id, each once");
        let mut named = BTreeSet::new();
        for name in names.as_array().ok_or(no_names.clone())? {
            let Some([type_name, id]) = name.as_array() else {
                return Err(no_names);
            };
            let name = type_name.as_str().zip(RecordId::new(id).ok());
            let (type_name, id) = name.ok_or(no_names.clone())?;

            if !named.insert(RecordName::new(type_name, id)) {
                return Err(no_names);
            }
        }

        Ok(Self::new(scope, kind, ViewPart::Named(named)))
    }

    pub(crate) fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // A store of no active replica holds nothing a view draws.
        let Some(active) = replicas.active() else {
            let nothing = ViewSource::new(self.scope.clone(), self.part.clone(), Vec::new());
            let view = View::new(registry, self.kind, &nothing, &Queue::new(Vec::new()));
            return Ok(Answer::View(view));
        };
        let handle = active.handle();

        // The scope's rows and what is queued for them are asked together, so one load brings both.
        let source = ViewSource::read(reader, registry, handle, &self.scope, &self.part)?;
        let writings = self.part.writings(handle, &self.scope);
        let queue = Queue::read(reader, registry, &writings, &Ending::none())?;
        let (Some(source), Some(queue)) = (source, queue) else {
            return Err(Stopped::Lacking);
        };

        let view = View::new(registry, self.kind, &source, &queue);
        Ok(Answer::View(view))
    }
}
