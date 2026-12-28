use std::collections::BTreeSet;
use std::time::Duration;

use sync_core::id::{ReplicaId, ScopeRef};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::limits::{BACKOFF_BASE, BACKOFF_CEILING, BACKOFF_LIVE_CEILING};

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

// The sender's wait between two pushes, on the monotonic clock: a backoff that grows with each failure, and the wait its server asked for, which no push and no kick passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SenderWait {
    failures: u32,
    until: u64,
    floor: u64,
    after_skew: bool,
    // How many lone entries the server would not take in a row, since it last took a push.
    lone_refusals: u32,
}

impl SenderWait {
    // How many random bytes one backoff takes.
    pub const DRAWS: usize = 8;

    // The instant the sender pushes at next.
    pub fn until(&self) -> u64 {
        self.until
    }

    // One more failure: a sleep drawn below a bound that doubles with each, up to a ceiling that is lower while a live channel may tell of the server.
    pub fn backoff(self, mono: u64, live: bool, drawn: [u8; Self::DRAWS]) -> Self {
        let ceiling = match live {
            true => BACKOFF_LIVE_CEILING,
            false => BACKOFF_CEILING,
        };
        let slept = Self::sleep(self.failures, ceiling, drawn);

        Self {
            failures: self.failures.saturating_add(1),
            until: self.floor.max(mono.saturating_add(slept)),
            after_skew: false,
            ..self
        }
    }

    // How long a sleep is after so many failures, drawn below a bound that doubles with each up to a ceiling.
    fn sleep(failures: u32, ceiling: Duration, drawn: [u8; Self::DRAWS]) -> u64 {
        let doubled = BACKOFF_BASE.saturating_mul(2_u32.saturating_pow(failures));
        let bound = doubled.min(ceiling).as_millis();
        let slept = (u128::from(u64::from_be_bytes(drawn)) * bound) >> u64::BITS;
        u64::try_from(slept).unwrap_or(u64::MAX)
    }

    // The server would not take one entry alone, and it may be the server that is at fault: the next push waits as if it had asked for that, longer with each in a row, so that it cannot empty a queue as fast as it answers. A live channel tells that it is there, not that it is mended, and shortens nothing.
    pub fn refused_alone(self, mono: u64, drawn: [u8; Self::DRAWS]) -> Self {
        let slept = Self::sleep(self.lone_refusals, BACKOFF_CEILING, drawn);
        Self {
            lone_refusals: self.lone_refusals.saturating_add(1),
            ..self.asked(mono, slept)
        }
    }

    // The server took a push, whatever it says of the entries in it.
    pub fn taken(self) -> Self {
        Self {
            lone_refusals: 0,
            ..self
        }
    }

    // How much of what the server asked for is left.
    pub fn asked_left(&self, mono: u64) -> u64 {
        self.floor.saturating_sub(mono)
    }

    // The backoff that follows a recovery from a skewed clock, which no kick cuts short.
    pub fn after_skew(self) -> Self {
        Self {
            after_skew: true,
            ..self
        }
    }

    // The server asked for no push for so long.
    pub fn asked(self, mono: u64, retry_after_ms: u64) -> Self {
        let floor = mono.saturating_add(retry_after_ms);
        Self {
            floor,
            until: self.until.max(floor),
            ..self
        }
    }

    // The server answered what it was asked: what failed before counts no longer, and it is asked again as soon as it allows.
    pub fn answered(self, mono: u64) -> Self {
        Self {
            failures: 0,
            until: mono.max(self.floor),
            after_skew: false,
            ..self
        }
    }

    // Something is there to send, or may be sent again: the sender wakes, no earlier than its server asked.
    pub fn kicked(self, mono: u64) -> Self {
        if self.after_skew && mono < self.until {
            return self;
        }

        Self {
            failures: 0,
            until: mono.max(self.floor),
            after_skew: false,
            ..self
        }
    }

    fn to_json(self) -> Json {
        let wait = ObjectBuilder::new()
            .bool("afterSkew", self.after_skew)
            .count("failures", u64::from(self.failures))
            .count("floor", self.floor)
            .count("until", self.until);
        match self.lone_refusals {
            0 => wait.object(),
            refusals => wait.count("loneRefusals", u64::from(refusals)).object(),
        }
    }

    fn decode(wait: &Json) -> Option<Self> {
        let count = |member: &str| wait.get(member)?.as_number()?.safe_count();
        let lone_refusals = match wait.get("loneRefusals") {
            Some(refusals) => u32::try_from(refusals.as_number()?.safe_count()?).ok()?,
            None => 0,
        };
        Some(Self {
            failures: u32::try_from(count("failures")?).ok()?,
            until: count("until")?,
            floor: count("floor")?,
            lone_refusals,
            after_skew: *wait.get("afterSkew")? == Json::Bool(true),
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
    wait: SenderWait,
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
        let at = self.wait.until;
        match (self.out.is_some(), self.holds_requests()) {
            (true, _) => None,
            (false, true) => Some(ServerAsk::Hello { at }),
            (false, false) => Some(ServerAsk::Push { at }),
        }
    }

    pub fn wait(&self) -> &SenderWait {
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

    pub fn with_wait(self, wait: SenderWait) -> Self {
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
            wait: SenderWait::decode(members.get("wait")?)?,
            limit,
            out,
        })
    }
}

#[cfg(test)]
mod tests {
    use sync_core::json::Object;

    use super::*;

    // The first byte drawn is how far into its bound a sleep goes, in parts of 256.
    fn drawn(part: u8) -> [u8; SenderWait::DRAWS] {
        [part, 0, 0, 0, 0, 0, 0, 0]
    }

    #[test]
    fn a_sleep_is_drawn_below_a_bound_that_doubles_up_to_a_ceiling_a_live_channel_lowers() {
        let slept = |live: bool| {
            let mut wait = SenderWait::default();
            let slept = (0..10).map(|_| {
                wait = wait.backoff(0, live, drawn(128));
                wait.until()
            });
            slept.collect::<Vec<u64>>()
        };

        assert_eq!(
            slept(false),
            [
                500, 1000, 2000, 4000, 8000, 16_000, 32_000, 64_000, 128_000, 150_000
            ]
        );
        assert_eq!(
            slept(true),
            [
                500, 1000, 2000, 4000, 8000, 15_000, 15_000, 15_000, 15_000, 15_000
            ]
        );
        assert_eq!(
            SenderWait::default().backoff(70, false, drawn(0)).until(),
            70
        );
    }

    #[test]
    fn a_kick_cuts_a_sleep_short_but_neither_what_a_server_asked_nor_the_sleep_after_a_skewed_clock()
     {
        let asleep = SenderWait::default().backoff(0, false, drawn(255));
        assert_eq!(asleep.kicked(10).until(), 10);
        assert_eq!(
            asleep.kicked(10).backoff(10, false, drawn(128)).until(),
            510
        );

        let asked = asleep.asked(0, 5000);
        assert_eq!(asked.kicked(10).until(), 5000);
        assert_eq!(asked.answered(20).until(), 5000);
        assert_eq!(asked.asked(100, 1000).until(), 5000);
        assert_eq!(asked.kicked(6000).until(), 6000);

        let skewed = asleep.after_skew();
        assert_eq!(skewed.kicked(10), skewed);
        assert_eq!(skewed.kicked(2000).until(), 2000);
    }

    #[test]
    fn each_lone_entry_refused_in_a_row_waits_longer_past_every_kick_until_a_push_is_taken() {
        let refused = |wait: SenderWait| {
            let after = wait.refused_alone(wait.until(), drawn(128));
            assert_eq!(after.kicked(wait.until()).until(), after.until());
            assert_eq!(after.asked_left(wait.until()), after.until() - wait.until());
            (after.kicked(after.until()), after.until() - wait.until())
        };

        let mut wait = SenderWait::default();
        let mut waited = Vec::new();
        for _ in 0..11 {
            let (after, slept) = refused(wait);
            wait = after;
            waited.push(slept);
        }
        assert_eq!(
            waited,
            [
                500, 1000, 2000, 4000, 8000, 16_000, 32_000, 64_000, 128_000, 150_000, 150_000
            ]
        );
        assert_eq!(refused(wait.answered(wait.until())).1, 150_000);
        assert_eq!(refused(wait.taken()).1, 500);
    }

    #[test]
    fn a_sender_is_read_back_from_its_form_as_it_was_and_from_no_other() {
        let replica = ReplicaId::new("rp_000000000000000000000000000000b1").unwrap();
        let scopes = ["self/probe", "tree/b_00000001"].map(|scope| ScopeRef::new(scope).unwrap());
        let wait = SenderWait::default().refused_alone(90, drawn(200)).asked(100, 50);
        let wait = wait.backoff(100, false, drawn(1)).after_skew();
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
