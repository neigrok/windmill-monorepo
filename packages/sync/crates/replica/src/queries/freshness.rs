use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::number::Number;

use crate::clock::ClockReading;
use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::instance::value::Instance;
use crate::model::cursor_rec::CursorRec;
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::Replicas;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::entity::Entity;
use crate::store::slice::{Found, SliceReader};

// Whether the server tells of a scope as it changes, and if so what its clock reads: what a product holds a row's own times to, such as how long ago a turn of its Coach was heard of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freshness {
    Live { server_now: u64 },
    Unknown,
}

impl Freshness {
    pub fn to_json(self) -> Json {
        let (is_live, server_now) = match self {
            Self::Live { server_now } => (true, Json::Number(Number::count(server_now))),
            Self::Unknown => (false, Json::Null),
        };
        ObjectBuilder::new().json("serverNow", server_now).bool("syncLive", is_live).object()
    }
}

// It takes the instance, which holds the socket, and the clocks as they read now.
#[derive(Debug)]
pub struct FreshnessQuery {
    scope: ScopeRef,
    instance: Instance,
    moment: ClockReading,
}

impl FreshnessQuery {
    pub const NAME: &'static str = "freshness";

    pub fn new(scope: ScopeRef, instance: Instance, moment: ClockReading) -> Self {
        Self {
            scope,
            instance,
            moment,
        }
    }

    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let moment = given.take_moment()?;
        let members = args.as_object().filter(|args: &&Object| args.holds_only(&["scope"]));
        let scope = members.and_then(|members| members.get("scope")).and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());

        let scope = scope.ok_or(FrameFault::shape("args.scope", "a scope"))?;
        Ok(Self::new(scope, instance, moment))
    }
}

impl TypedQuery for FreshnessQuery {
    type Answer = Freshness;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    // A clock and a socket are nothing a change names.
    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Store)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let replicas = Replicas::read(reader, registry)?;
        let device = DeviceMeta::find(reader, registry)?;
        let (Some(replicas), Some(device)) = (replicas, device) else {
            return Err(Stopped::Lacking);
        };
        let Some(active) = replicas.active() else {
            return Ok(Freshness::Unknown);
        };

        let follows = self.instance.wants_live()
            && self.instance.live().tells_of(&self.scope, &active.binding());
        if !follows || active.is_paused() || device.sign_out().is_some() {
            return Ok(Freshness::Unknown);
        }
        let booted = match reader.find(&CursorRec::key(active.handle(), &self.scope)) {
            Found::Body(cursor) => CursorRec::read(cursor, &[], registry)?.booted(),
            Found::Absent => false,
            Found::Lacking => return Err(Stopped::Lacking),
        };

        // An offset sampled before the device's clock jumped says nothing of the server's.
        let tells_time = active.server_offset().holds_at(&self.moment);
        Ok(match booted && tells_time {
            true => Freshness::Live {
                server_now: active.phys_now(self.moment.wall()),
            },
            false => Freshness::Unknown,
        })
    }
}
