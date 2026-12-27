use sync_core::declarations::registry::Registry;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::{FrameFault, Stopped};
use crate::model::cursor_rec::CursorRec;
use crate::model::replica_meta::Replicas;
use crate::queries::arguments::ScopeType;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::store::entity::Entity;
use crate::store::slice::{Found, SliceReader};
use crate::views::candidates::{Candidates, ConfirmedBy};
use crate::views::count::StoredCount;
use crate::views::view::ViewKind;

// How many records of a capped type a scope of the active replica shows in what is stored, beside the cap: what tells a product's function whether one more has room. The type's rows are not loaded for it, as a commit's are not.
#[derive(Debug)]
pub struct RoomQuery {
    of_type: ScopeType,
    cap: u64,
}

impl RoomQuery {
    pub const NAME: &'static str = "room";

    // The room of a type the registry caps: a type it does not cap has none to tell.
    pub fn new(of_type: ScopeType) -> Result<Self, FrameFault> {
        let cap = of_type.type_decl().cap();
        let cap = cap.ok_or(FrameFault::shape("args.type", "a type its registry caps"))?;

        Ok(Self { of_type, cap })
    }

    // Its arguments: the scope, and a type the registry caps there.
    pub fn decode(registry: &Registry, args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["scope", "type"]));
        let members = members.ok_or(FrameFault::shape("args", "a scope and a type"))?;
        let of_type = ScopeType::decode(registry, members)?;

        Self::new(of_type)
    }
}

impl TypedQuery for RoomQuery {
    type Answer = Room;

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
        let cap = self.cap;
        // A store of no active replica shows no record.
        let Some(active) = replicas.active() else {
            return Ok(Room::new(0, cap));
        };
        let handle = active.handle();
        let scope = self.of_type.scope();
        let type_name = self.of_type.type_decl().name();

        // The cursor counts the confirmed records the scope shows, and the records the queue touches set that count right: both are asked together.
        let cursor = reader.find(&CursorRec::key(handle, scope));
        let queued = ConfirmedBy::Nothing;
        let queued = Candidates::read(
            reader,
            registry,
            handle,
            scope,
            type_name,
            queued,
            &Ending::none(),
        )?;
        let confirmed = match cursor {
            Found::Body(cursor) => {
                CursorRec::read(cursor, &[], registry)?.current().count(type_name)
            }
            Found::Absent => 0,
            Found::Lacking => return Err(Stopped::Lacking),
        };
        let Some(queued) = queued else {
            return Err(Stopped::Lacking);
        };

        let stored = queued.view(registry, ViewKind::Stored);
        let used = StoredCount::new(confirmed, queued.source(), &stored);
        let room = Room::new(used.count(), cap);
        Ok(room)
    }
}

// What `room` answers: how many records of a capped type its scope shows in what is stored, and the cap. One more has room while the first is below the second.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    used: u64,
    cap: u64,
}

impl Room {
    pub fn new(used: u64, cap: u64) -> Self {
        Self { used, cap }
    }

    pub fn used(&self) -> u64 {
        self.used
    }

    pub fn cap(&self) -> u64 {
        self.cap
    }

    // Its form where it leaves the library, which no step of the corpus answers: a host in Rust reads the value itself.
    pub fn canonical(&self) -> Canonical {
        let room = ObjectBuilder::new().count("used", self.used).count("cap", self.cap);
        Canonical::new(&room.object())
    }
}
