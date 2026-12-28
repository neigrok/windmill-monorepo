use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_core::number::Number;

use crate::clock::ClockReading;
use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::instance::sender::{PushOut, ServerAsk};
use crate::instance::value::Instance;
use crate::limits::Limits;
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::{ReplicaMeta, ReplicaState, Replicas};
use crate::outcome::{Decided, DecidedAnswer, Next, PushRequest};
use crate::sender::numbering::{Numbered, Sendable};
use crate::sender::work::Work;
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// What the device has to send, as the body of one push: every entry already sent whose answer has not come, and the ready ones a push has room for, numbered. It answers none where there is nothing to send and where nothing may be sent now, and says when to ask again where only time is in the way. A push that was never answered is asked for again and says the same.
#[derive(Clone, Debug)]
pub struct Push {
    app_version: Box<str>,
    // The most entries it may hold, where its host says so. The instance knows what its server last took.
    limit: Option<usize>,
    instance: Instance,
    moment: ClockReading,
}

impl Push {
    pub const NAME: &'static str = "push";

    pub fn new(app_version: &str, instance: Instance, moment: ClockReading) -> Self {
        Self {
            app_version: app_version.into(),
            limit: None,
            instance,
            moment,
        }
    }

    pub fn with_limit(self, limit: usize) -> Self {
        Self {
            limit: Some(limit),
            ..self
        }
    }

    // The arguments of the corpus's step, and the version of the app that asks.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let moment = given.take_moment()?;
        let members = args.as_object().filter(|args| args.holds_only(&["appVersion", "limit"]));
        let members = members.ok_or(FrameFault::shape("args", "an app's version and a limit"))?;
        let app_version = members.get("appVersion").and_then(Json::as_str);
        let app_version = app_version.ok_or(FrameFault::shape("args.appVersion", "a version"))?;

        let push = Self::new(app_version, instance, moment);
        let Some(limit) = members.get("limit") else {
            return Ok(push);
        };
        let limit = limit.as_number().and_then(Number::safe_count);
        let limit = limit.and_then(|limit| usize::try_from(limit).ok()).filter(|limit| *limit > 0);
        let limit = limit.ok_or(FrameFault::shape("args.limit", "a count of entries"))?;
        Ok(push.with_limit(limit))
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

        let nothing = || {
            let decided = Decided::new().with_answer(DecidedAnswer::Push(None));
            decided.with_instance(self.instance.clone())
        };
        let Some(meta) = replicas.active().filter(|meta| Self::may_send(meta)) else {
            return Ok(nothing());
        };
        if self.instance.sender().holds_requests()
            || device.stops(&self.app_version, registry.version())
            || device.sign_out().is_some_and(|open| open.holds_sender(self.moment.wall()))
        {
            return Ok(nothing());
        }
        if let Some(retry_at) = meta.push_retry_at().filter(|at| *at > self.moment.wall()) {
            let left = retry_at - self.moment.wall();
            let at = self.moment.mono().saturating_add(left);
            let next = Next::new().with_ask(Some(ServerAsk::Push { at }));
            return Ok(nothing().with_next(next));
        }

        let taken = [self.limit, self.instance.sender().limit()].into_iter().flatten();
        let max_intents = taken.fold(limits.push_max_intents(), usize::min);
        let limits = limits.with_push_max_intents(max_intents);
        let (work, request) = self.numbered(registry, meta, &limits, reader)?;

        work.offload(batch);
        let out = request
            .as_ref()
            .map(|request| PushOut::new(*meta.replica(), request.first_n(), request.count()));
        let sender = self.instance.sender().clone().with_out(out);
        let decided = Decided::new().with_change(work.change());
        let decided = decided.with_telemetry(work.telemetry().to_vec());
        let decided = decided.with_answer(DecidedAnswer::Push(request));
        Ok(decided.with_instance(self.instance.clone().with_sender(sender)))
    }

    fn may_send(meta: &ReplicaMeta) -> bool {
        match meta.state() {
            ReplicaState::Bound(_) => !meta.is_paused(),
            ReplicaState::Anon | ReplicaState::Dormant(_) => false,
        }
    }

    // The queue numbered from as few of its entries as fill a push, each reading longer than the one before until they do.
    fn numbered<'r>(
        &self,
        registry: &'r Registry,
        meta: &ReplicaMeta,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
    ) -> Result<(Work<'r>, Option<PushRequest>), Stopped> {
        let mut read = Sendable::FIRST;
        loop {
            let sendable = Sendable::read(reader, registry, meta, read)?;
            let actor = self.instance.actor().get();
            let now = self.moment.wall();
            let mut work = Work::new(registry, meta.clone(), sendable.queue(), actor, now);
            match Numbered::new(&mut work, reader, sendable.horizon(), limits)? {
                Numbered::Whole(request) => return Ok((work, request)),
                Numbered::TooFewRead => read = read.saturating_mul(Sendable::GROWTH),
            }
        }
    }
}
