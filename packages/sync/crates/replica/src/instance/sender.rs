use std::collections::BTreeSet;

use sync_core::id::{ReplicaId, ScopeRef};
use sync_core::json::{Json, ObjectBuilder};

use crate::instance::request_wait::RequestWait;

// A push whose answer is still to come, or is being taken in: under which replica id it went, from which number and how many entries, and the scopes of those accepted so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushOut {
    replica: ReplicaId,
    first_n: u64,
    count: usize,
    // The last result taken in, once its answer was checked; none until then.
    through: Option<u64>,
    acked: BTreeSet<ScopeRef>,
}

impl PushOut {
    pub fn new(replica: ReplicaId, first_n: u64, count: usize) -> Self {
        Self {
            replica,
            first_n,
            count,
            through: None,
            acked: BTreeSet::new(),
        }
    }

    pub fn replica(&self) -> &ReplicaId {
        &self.replica
    }

    pub fn first_n(&self) -> u64 {
        self.first_n
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn acked(&self) -> &BTreeSet<ScopeRef> {
        &self.acked
    }

    pub fn through(&self) -> Option<u64> {
        self.through
    }

    // The push once its answer is taken in up to a number, with the scopes of what was accepted on the way.
    pub fn taken_through(mut self, through: u64, acked: BTreeSet<ScopeRef>) -> Self {
        self.through = Some(through);
        self.acked.extend(acked);
        self
    }

    fn to_json(&self) -> Json {
        let acked = self.acked.iter().map(|scope| Json::String(scope.to_string().into()));
        let out = ObjectBuilder::new()
            .json("acked", Json::Array(acked.collect()))
            .count("count", self.count as u64)
            .count("firstN", self.first_n)
            .str("replica", self.replica.as_str());
        match self.through {
            Some(through) => out.count("through", through).object(),
            None => out.object(),
        }
    }

    fn decode(out: &Json) -> Option<Self> {
        let acked = out.get("acked")?.as_array()?.iter();
        let acked = acked.map(|scope| ScopeRef::new(scope.as_str()?).ok());
        let count = out.get("count")?.as_number()?.safe_count()?;

        let through = match out.get("through") {
            Some(through) => Some(through.as_number()?.safe_count()?),
            None => None,
        };

        Some(Self {
            through,
            replica: ReplicaId::new(out.get("replica")?.as_str()?).ok()?,
            first_n: out.get("firstN")?.as_number()?.safe_count()?,
            count: usize::try_from(count).ok()?,
            acked: acked.collect::<Option<BTreeSet<ScopeRef>>>()?,
        })
    }
}

// The registry a server serves in place of the one this store's replica is of, by its name, or none where it names none: its hello stops the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryStop {
    expected: Box<str>,
    served: Option<Box<str>>,
}

impl RegistryStop {
    pub fn new(expected: &str, served: Option<&str>) -> Self {
        Self {
            expected: expected.into(),
            served: served.map(Box::from),
        }
    }

    // The corpus's form, which is what a hello that stops the store answers.
    pub fn to_json(&self) -> Json {
        let stop = ObjectBuilder::new().str("expected", &self.expected);
        match &self.served {
            Some(served) => stop.str("served", served).str("stopped", "registry-mismatch").object(),
            None => stop.str("stopped", "registry-missing").object(),
        }
    }

    fn decode(stop: &Json) -> Option<Self> {
        let served = match stop.get("served") {
            Some(served) => Some(served.as_str()?),
            None => None,
        };
        Some(Self::new(stop.get("expected")?.as_str()?, served))
    }
}

// What the engine asks its server next, and from which instant of the monotonic clock on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerAsk {
    Hello { at: u64 },
    Push { at: u64 },
}

// What the sender keeps in memory between two calls: whether its server has yet to say hello, and what stops the store where that hello named another registry; its wait; how many entries its next push may hold where the last was too much for the server; and the push that is out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sender {
    awaits_hello: bool,
    registry_stop: Option<RegistryStop>,
    wait: RequestWait,
    limit: Option<usize>,
    out: Option<PushOut>,
}

impl Sender {
    // The sender of an engine that has only started: it sends nothing before its server said hello.
    pub fn started() -> Self {
        Self {
            awaits_hello: true,
            ..Self::default()
        }
    }

    // Whether nothing is asked of the server but a hello.
    pub fn holds_requests(&self) -> bool {
        self.awaits_hello || self.registry_stop.is_some()
    }

    // What its host asks the server for it next; none while a push is out, whose answer says.
    pub fn ask(&self) -> Option<ServerAsk> {
        let at = self.wait.until();
        match (self.out.is_some(), self.holds_requests()) {
            (true, _) => None,
            (false, true) => Some(ServerAsk::Hello { at }),
            (false, false) => Some(ServerAsk::Push { at }),
        }
    }

    pub fn wait(&self) -> &RequestWait {
        &self.wait
    }

    pub fn limit(&self) -> Option<usize> {
        self.limit
    }

    pub fn out(&self) -> Option<&PushOut> {
        self.out.as_ref()
    }

    // The sender once its server said hello, by the registry this store is of.
    pub fn greeted(self) -> Self {
        Self {
            awaits_hello: false,
            registry_stop: None,
            ..self
        }
    }

    pub fn stopped(self, stop: RegistryStop) -> Self {
        Self {
            registry_stop: Some(stop),
            ..self
        }
    }

    pub fn with_wait(self, wait: RequestWait) -> Self {
        Self { wait, ..self }
    }

    pub fn with_limit(self, limit: Option<usize>) -> Self {
        Self { limit, ..self }
    }

    pub fn with_out(self, out: Option<PushOut>) -> Self {
        Self { out, ..self }
    }

    pub fn to_json(&self) -> Json {
        let sender = ObjectBuilder::new()
            .bool("awaitsHello", self.awaits_hello)
            .json("wait", self.wait.to_json());
        let sender = match self.limit {
            Some(limit) => sender.count("limit", limit as u64),
            None => sender,
        };
        let sender = match &self.out {
            Some(out) => sender.json("out", out.to_json()),
            None => sender,
        };
        match &self.registry_stop {
            Some(stop) => sender.json("registryStop", stop.to_json()).object(),
            None => sender.object(),
        }
    }

    // The part its form holds, where this build wrote it.
    pub(crate) fn decode(sender: &Json) -> Option<Self> {
        let members = sender.as_object()?;
        if !members.holds_only(&["awaitsHello", "limit", "out", "registryStop", "wait"]) {
            return None;
        }

        let limit = match members.get("limit") {
            Some(limit) => Some(usize::try_from(limit.as_number()?.safe_count()?).ok()?),
            None => None,
        };
        let registry_stop = match members.get("registryStop") {
            Some(stop) => Some(RegistryStop::decode(stop)?),
            None => None,
        };
        let out = match members.get("out") {
            Some(out) => Some(PushOut::decode(out)?),
            None => None,
        };
        Some(Self {
            awaits_hello: *members.get("awaitsHello")? == Json::Bool(true),
            registry_stop,
            wait: RequestWait::decode(members.get("wait")?)?,
            limit,
            out,
        })
    }
}

#[cfg(test)]
mod tests {
    use sync_core::json::Object;

    use super::*;

    #[test]
    fn a_sender_is_read_back_from_its_form_as_it_was_and_from_no_other() {
        let replica = ReplicaId::new("rp_000000000000000000000000000000b1").unwrap();
        let scopes = ["self/probe", "tree/b_00000001"].map(|scope| ScopeRef::new(scope).unwrap());
        let wait =
            RequestWait::default().refused_alone(90, [200, 0, 0, 0, 0, 0, 0, 0]).asked(100, 50);
        let wait = wait.backoff(100, false, [1, 0, 0, 0, 0, 0, 0, 0]).after_skew();
        let out = PushOut::new(replica, 7, 12);
        let busy = Sender::started()
            .stopped(RegistryStop::new("first registry", Some("next registry")))
            .with_wait(wait)
            .with_limit(Some(8))
            .with_out(Some(out.clone().taken_through(9, scopes.into())));
        let nameless = Sender::default()
            .stopped(RegistryStop::new("first registry", None))
            .with_out(Some(out));

        for sender in [Sender::default(), Sender::started(), busy, nameless] {
            assert_eq!(Sender::decode(&sender.to_json()), Some(sender));
        }

        let Json::Object(members) = Sender::started().to_json() else {
            panic!("a sender's form is an object");
        };
        for (missing, _) in members.members() {
            let kept = members.members().iter().filter(|(name, _)| name != missing).cloned();
            let kept = Json::Object(Object::new(kept.collect()));
            assert_eq!(Sender::decode(&kept), None, "without {missing}");
        }
    }
}
