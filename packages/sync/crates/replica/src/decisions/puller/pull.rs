use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::clock::ClockReading;
use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::instance::puller::PullOut;
use crate::instance::value::Instance;
use crate::limits::Limits;
use crate::model::device_meta::DeviceMeta;
use crate::model::outbox_entry::EntryState;
use crate::model::references::RecordName;
use crate::model::replica_meta::Replicas;
use crate::outcome::{Decided, DecidedAnswer};
use crate::puller::reconciled::Reconciled;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::sender::work::Work;
use crate::store::batch::Batch;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// What the device has to read of its server, as the body of one pull: the next scopes the puller wants, each from the cursor the store holds. A run that wants every scope reconciles the subscription set first. It answers none where nothing may be pulled now.
#[derive(Clone, Debug)]
pub struct Pull {
    app_version: Box<str>,
    asked: Asked,
    instance: Instance,
    moment: ClockReading,
}

// Which scopes a pull is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    // Those the puller wants, as every host asks.
    Wanted,
    // The whole subscription set, and scopes named whatever the puller wants: the proof's steps ask so.
    Every,
    Named(Vec<ScopeRef>),
}

impl Pull {
    pub const NAME: &'static str = "pull";

    pub fn new(app_version: &str, instance: Instance, moment: ClockReading) -> Self {
        Self {
            app_version: app_version.into(),
            asked: Asked::Wanted,
            instance,
            moment,
        }
    }

    pub fn with_asked(self, asked: Asked) -> Self {
        Self { asked, ..self }
    }

    // The arguments of the corpus's step, and the version of the app that asks.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let moment = given.take_moment()?;
        let members =
            args.as_object().filter(|args| args.holds_only(&["appVersion", "every", "scopes"]));
        let members = members.ok_or(FrameFault::shape("args", "an app's version and scopes"))?;
        let app_version = members.get("appVersion").and_then(Json::as_str);
        let app_version = app_version.ok_or(FrameFault::shape("args.appVersion", "a version"))?;

        let pull = Self::new(app_version, instance, moment);
        if members.get("every") == Some(&Json::Bool(true)) {
            return Ok(pull.with_asked(Asked::Every));
        }
        let Some(named) = members.get("scopes") else {
            return Ok(pull);
        };
        let scope = |scope: &Json| ScopeRef::new(scope.as_str()?).ok();
        let named = named.as_array().and_then(|named| named.iter().map(scope).collect());
        let named = named.ok_or(FrameFault::shape("args.scopes", "scopes"))?;
        Ok(pull.with_asked(Asked::Named(named)))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let replicas = Replicas::read(reader, registry)?;
        let device = DeviceMeta::find(reader, registry)?;
        let (Some(replicas), Some(device)) = (replicas, device) else {
            return Err(Stopped::Lacking);
        };

        let puller = self.instance.puller().clone();
        let puller = match replicas.active() {
            Some(meta) => puller.bound(&meta.binding()),
            None => puller,
        };
        let nothing = |instance: Instance| {
            Decided::new().with_answer(DecidedAnswer::Pull(None)).with_instance(instance)
        };
        let Some(meta) = replicas.active() else {
            return Ok(nothing(self.instance.clone().with_puller(puller.slept())));
        };
        if self.instance.sender().holds_requests() {
            return Ok(nothing(self.instance.clone()));
        }
        if meta.is_paused() || device.stops(&self.app_version, registry.version()) {
            return Ok(nothing(self.instance.clone().with_puller(puller.slept())));
        }
        if self.asked == Asked::Wanted && puller.out().is_some() {
            return Ok(nothing(self.instance.clone()));
        }

        let actor = self.instance.actor().get();
        let queue = Queue::new(Vec::new());
        let mut work = Work::new(registry, meta.clone(), &queue, actor, self.moment.wall());
        let whole = self.asked == Asked::Every || puller.falls_back(self.moment.mono());
        let puller = if whole {
            puller.wanting_every()
        } else {
            puller
        };
        // The set is read where something called alone, so that a store at rest costs no read.
        let puller = match (&self.asked, puller.is_called()) {
            (Asked::Named(named), _) => puller.wanting(named),
            (Asked::Wanted | Asked::Every, true) => {
                let reconciled =
                    Reconciled::read(reader, registry, meta.handle(), self.instance.open())?;
                reconciled.apply(&mut work, reader)?;
                puller.reconciled(meta.binding(), reconciled.set())
            }
            (Asked::Wanted | Asked::Every, false) => puller,
        };

        let wanted = match &self.asked {
            Asked::Named(named) => named,
            Asked::Wanted | Asked::Every => puller.wanted(),
        };
        let (asked, awaiting) = self.chosen(&mut work, reader, wanted, limits)?;
        let mut from = Vec::new();
        for scope in asked {
            let cursor = work.followed().find_cursor(reader, &scope)?;
            from.push((scope, cursor.and_then(|cursor| cursor.cursor().cloned())));
        }

        work.offload(batch);
        let body = (!from.is_empty()).then(|| {
            let scopes = from.iter().map(|(scope, cursor)| {
                let cursor = cursor.as_ref().map(|cursor| cursor.encode());
                let scope = ObjectBuilder::new().str("scope", &scope.to_string());
                scope.str_or_null("cursor", cursor.as_deref()).object()
            });
            let scopes = Json::Array(scopes.collect());
            Canonical::new(&ObjectBuilder::new().json("scopes", scopes).object())
        });
        let out = body.is_some().then(|| PullOut::new(meta.binding(), from));
        let waits = out.is_none();
        let puller = puller.sent(out, &awaiting);
        let puller = if waits {
            puller.taken(self.moment.mono())
        } else {
            puller
        };
        let decided = Decided::new().with_change(work.change());
        let decided = decided.with_answer(DecidedAnswer::Pull(body));
        Ok(decided.with_instance(self.instance.clone().with_puller(puller)))
    }

    // The scopes one request names of those wanted, and those the server holds no such scope of yet: what governs them is still to be sent. A scope whose rows a command's answer waits for is asked for alone, so that a fault of it is told from another's.
    fn chosen(
        &self,
        work: &mut Work<'_>,
        reader: &mut SliceReader<'_>,
        wanted: &[ScopeRef],
        limits: &Limits,
    ) -> Result<(Vec<ScopeRef>, Vec<ScopeRef>), Stopped> {
        // What is queued for the records that govern the first of them is asked of the store together, and not in a round for each.
        let governed = wanted.iter().take(limits.pull_max_scopes());
        let governed = governed.filter_map(|scope| Self::governor(work.registry(), scope));
        let handle = work.meta().handle();
        let writing = governed.map(|name| KeySet::touching(handle, name.type_name(), name.id()));
        let writing: Vec<KeySet> = writing.collect();
        Queue::read(reader, work.registry(), &writing, &Ending::none())?.ok_or(Stopped::Lacking)?;

        let mut pulled = Vec::new();
        let mut awaiting = Vec::new();
        for scope in wanted {
            if pulled.len() == limits.pull_max_scopes() {
                break;
            }
            match Self::awaits_create(work, reader, scope)? {
                true => awaiting.push(scope.clone()),
                false => pulled.push(scope.clone()),
            }
        }

        let in_trees = pulled.iter().any(|scope| match scope {
            ScopeRef::Tree(_) | ScopeRef::Overlay(_) => true,
            ScopeRef::Product(_) | ScopeRef::Device(_) => false,
        });
        if self.asked != Asked::Wanted || !in_trees {
            return Ok((pulled, awaiting));
        }

        let acked = KeySet::standing(work.meta().handle(), EntryState::Acked.name());
        let acked = Queue::read(reader, work.registry(), &[acked], &Ending::none())?;
        let acked = acked.ok_or(Stopped::Lacking)?;
        let joined = acked.entries().iter().flat_map(|entry| entry.joined_births(work.registry()));
        let joined: Vec<ScopeRef> = joined.map(|(scope, _, _)| scope).collect();
        if pulled.first().is_some_and(|first| joined.contains(first)) {
            pulled.truncate(1);
        } else {
            pulled.retain(|scope| !joined.contains(scope));
        }
        Ok((pulled, awaiting))
    }

    // Whether the record that governs a tree or an overlay is created by an entry no answer came for yet.
    pub(crate) fn awaits_create(
        work: &Work<'_>,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
    ) -> Result<bool, Stopped> {
        let registry = work.registry();
        let Some(governor) = Self::governor(registry, scope) else {
            return Ok(false);
        };

        let writing = KeySet::touching(work.meta().handle(), governor.type_name(), governor.id());
        let writing = Queue::read(reader, registry, &[writing], &Ending::none())?;
        let writing = writing.ok_or(Stopped::Lacking)?;
        let mut unanswered = writing.entries().iter().filter(|entry| match entry.state() {
            EntryState::Held | EntryState::Ready | EntryState::Sent => true,
            EntryState::Acked => false,
        });
        Ok(unanswered.any(|entry| {
            let mut effects = entry.effects().into_iter();
            effects.any(|(_, delta)| *delta.name() == governor && delta.creates())
        }))
    }

    // The record that governs a tree or an overlay; none of another scope.
    fn governor(registry: &Registry, scope: &ScopeRef) -> Option<RecordName> {
        let (ScopeRef::Tree(tree) | ScopeRef::Overlay(tree)) = scope else {
            return None;
        };

        let governor = registry.type_decl_by_id(registry.governor()?);
        Some(RecordName::new(
            governor.name(),
            RecordId::named(tree.as_str()),
        ))
    }
}
