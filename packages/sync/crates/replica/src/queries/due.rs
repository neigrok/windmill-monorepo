use sync_core::declarations::registry::Registry;
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::{FrameFault, Stopped};
use crate::model::device_meta::DeviceMeta;
use crate::model::outbox_entry::{EntryState, OutboxEntry};
use crate::model::replica_meta::{Binding, ReplicaMeta, Replicas};
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::SliceReader;

// Why the active replica asks its server for nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Silence {
    // Their credential fails, until they sign in again.
    CredentialFails,
    // The server refused this build, until the next one.
    BuildRefused,
    // The same where nobody is signed in, and nothing is owed to it: this build may not even ask what others show.
    ReaderRefused,
}

// What a store waits for and what it owes its server, as its host asks where no decision told it: when the app is left, when it comes back, and after a gesture that is held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    // When the first hold of any replica ends, by the device's wall clock.
    first_hold: Option<u64>,
    // The replica this build asks its server for, with whose account: none while nobody is signed in, while the account's credential fails, and once the server refused the build.
    asks_for: Option<Binding>,
    // The replica of a device nobody is signed in on, for which this build may ask what others show: none while somebody is, and once the server refused the build.
    reads_for: Option<Binding>,
    // None where it asks. Where nobody is signed in only a refused build has one.
    silence: Option<Silence>,
    // Whether that replica holds anything its server has not answered, held or ready or sent.
    owes: bool,
}

impl Due {
    pub fn first_hold(&self) -> Option<u64> {
        self.first_hold
    }

    pub fn asks_for(&self) -> Option<&Binding> {
        self.asks_for.as_ref()
    }

    pub fn reads_for(&self) -> Option<&Binding> {
        self.reads_for.as_ref()
    }

    pub fn silence(&self) -> Option<Silence> {
        self.silence
    }

    pub fn owes(&self) -> bool {
        self.owes
    }

    pub fn to_json(&self) -> Json {
        let due = ObjectBuilder::new().bool("owes", self.owes);
        let due = match &self.asks_for {
            Some(binding) => due.json("asksFor", binding.to_json()),
            None => due,
        };
        match self.first_hold {
            Some(first_hold) => due.count("firstHold", first_hold).object(),
            None => due.object(),
        }
    }
}

// It takes one entry of each range it asks, so it costs the same over any queue.
#[derive(Debug)]
pub struct DueQuery {
    // The version of the app that asks.
    app_version: Box<str>,
}

impl DueQuery {
    pub const NAME: &'static str = "due";

    pub fn new(app_version: &str) -> Self {
        Self {
            app_version: app_version.into(),
        }
    }

    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["appVersion"]));
        let members = members.ok_or(FrameFault::shape("args", "the version of an app"))?;

        let app_version = members.get("appVersion").and_then(Json::as_str);
        let app_version = app_version.ok_or(FrameFault::shape("args.appVersion", "a version"))?;
        Ok(Self::new(app_version))
    }
}

impl TypedQuery for DueQuery {
    type Answer = Due;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        // A hold of a replica that is not the active one counts too, and no change names that.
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
        let first = |key_set: KeySet| Selection::first(key_set, 1, Direction::Ascending);

        let holds = replicas.metas().iter().map(|meta| first(KeySet::deadlines(meta.handle())));
        let holds: Vec<Option<_>> = holds.map(|holds| reader.met_at(&holds)).collect();
        let is_served = !device.stops(&self.app_version, registry.version());
        let asking = replicas.active().filter(|meta| is_served && meta.may_send());
        let reading = replicas
            .active()
            .filter(|meta| is_served && !meta.is_paused() && meta.binding().account().is_none());
        let silent = replicas.active().filter(|_| asking.is_none() && reading.is_none());
        let silence = silent.and_then(|meta| match (meta.binding().account(), is_served) {
            (Some(_), true) => Some(Silence::CredentialFails),
            (Some(_), false) => Some(Silence::BuildRefused),
            (None, false) => Some(Silence::ReaderRefused),
            // A pause of nobody's. Its requests carry no credential that could fail, and a newer build would not end it.
            (None, true) => None,
        });
        let unanswered = [EntryState::Held, EntryState::Ready, EntryState::Sent];
        let unanswered = unanswered.into_iter().flat_map(|state| {
            asking.map(|meta| first(KeySet::standing(meta.handle(), state.name())))
        });
        let unanswered: Vec<Option<_>> =
            unanswered.map(|entries| reader.select(&entries)).collect();

        let holds: Option<Vec<_>> = holds.into_iter().collect();
        let unanswered: Option<Vec<_>> = unanswered.into_iter().collect();
        let (Some(holds), Some(unanswered)) = (holds, unanswered) else {
            return Err(Stopped::Lacking);
        };

        let mut first_hold: Option<u64> = None;
        for held in holds.into_iter().flatten() {
            let release_at = OutboxEntry::met_release_at(held)?;
            first_hold = Some(first_hold.map_or(release_at, |first| first.min(release_at)));
        }
        Ok(Due {
            first_hold,
            asks_for: asking.map(ReplicaMeta::binding),
            reads_for: reading.map(ReplicaMeta::binding),
            silence,
            owes: unanswered.iter().any(|entries| !entries.is_empty()),
        })
    }
}
