use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::instance::request_wait::RequestWait;
use crate::instance::value::Instance;
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::{Binding, ReplicaMeta, Replicas};
use crate::outcome::{Decided, DecidedAnswer, Greeting, Next};
use crate::sender::server_answer::ServerAnswer;
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// What the server answered a hello, before which an engine that has just started asks it nothing else: of which registry it is, and which version of it a build must have.
#[derive(Clone, Debug)]
pub struct Hello {
    app_version: Box<str>,
    answer: ServerAnswer,
    // The binding that stood as it was asked, where its host says one.
    asked_under: Option<Binding>,
    live: bool,
    instance: Instance,
    draws: Vec<u8>,
}

impl Hello {
    pub const NAME: &'static str = "hello";

    pub fn new(
        app_version: &str,
        answer: ServerAnswer,
        asked_under: Option<Binding>,
        live: bool,
        instance: Instance,
    ) -> Self {
        Self {
            app_version: app_version.into(),
            answer,
            asked_under,
            live,
            instance,
            draws: Vec::new(),
        }
    }

    pub(crate) fn with_draws(mut self, drawn: &[u8]) -> Self {
        self.draws.extend_from_slice(drawn);
        self
    }

    // What an answer to a push is read from, and the binding.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let (app_version, answer, live) =
            ServerAnswer::decode(args, &["binding"], &given.take_body()?)?;
        let asked_under = match args.get("binding") {
            Some(binding) => Binding::planned(Some(binding))?,
            None => None,
        };
        let instance = given.take_instance()?;
        let draws = given.take_draws()?;

        Ok(Self {
            draws,
            ..Self::new(&app_version, answer, asked_under, live, instance)
        })
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let replicas = Replicas::read(reader, registry)?;
        let device = DeviceMeta::find(reader, registry)?;
        let (Some(replicas), Some(device)) = (replicas, device) else {
            return Err(Stopped::Lacking);
        };

        self.answer.check_body()?;
        let sender = self.instance.sender().clone();
        let answered =
            |greeting: Greeting| Decided::new().with_answer(DecidedAnswer::Greeted(greeting));
        let stop = self.answer.registry_stop(registry);
        if self.answer.refuses_build() || (stop.is_none() && self.answer.outgrows(registry)) {
            batch.put(&device.with_upgrade_stop(&self.app_version, registry.version()));
            return Ok(answered(Greeting::Upgrade).with_instance(self.instance.clone()));
        }
        if let Some(stop) = stop {
            let instance = self.instance.clone().with_sender(sender.stopped(stop.clone()));
            return Ok(answered(Greeting::Registry(stop)).with_instance(instance));
        }

        // What it says of the server holds for whoever asked. That it knows an account, or does not, is of the one it was asked for, and a person may have signed in since.
        let asked_for = |meta: &&ReplicaMeta| {
            self.asked_under.as_ref().is_none_or(|asked_under| *asked_under == meta.binding())
        };
        let active = replicas.active().filter(asked_for);
        let account = active.map(|meta| meta.binding());
        let account = account.as_ref().and_then(|binding| binding.account());
        let unauthenticated = active.is_some() && self.answer.is_unauthenticated(account);
        if let Some(meta) = active {
            let mut heard = meta.clone();
            if let Some(server_time) = self.answer.server_time() {
                heard = heard.sampled(server_time, self.answer.send(), self.answer.recv());
            }
            if unauthenticated {
                heard = heard.paused();
            }
            if heard != *meta {
                batch.put(&heard);
            }
        }

        let mono = self.answer.recv().mono();
        let sender = match (self.answer.status(), unauthenticated) {
            (200, _) => {
                let wait = sender.wait().answered(mono);
                sender.greeted().with_wait(wait)
            }
            (_, true) => sender,
            (_, false) => {
                let drawn = self.draws.first_chunk::<{ RequestWait::DRAWS }>();
                let drawn = drawn.ok_or(Stopped::LackingDraws(RequestWait::DRAWS))?;
                let wait = sender.wait().backoff(mono, self.live, *drawn);
                sender.with_wait(wait)
            }
        };
        let next = match unauthenticated {
            true => Next::new(),
            false => Next::new().with_ask(sender.ask()),
        };
        let puller = self.instance.puller().clone();
        let puller = if self.answer.status() == 200 {
            puller.served(mono)
        } else {
            puller
        };
        let instance = self.instance.clone().with_sender(sender).with_puller(puller);
        Ok(answered(Greeting::Heard).with_next(next).with_instance(instance))
    }
}
