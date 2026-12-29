use std::collections::BTreeSet;

use sync_core::cursor::Cursor;
use sync_core::id::{ReplicaId, ScopeRef};
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::limits::{JOINED_PULL_FAULT, JOINED_PULL_GAP, PULL_FALLBACK};
use sync_core::number::Number;

use crate::instance::request_wait::RequestWait;
use crate::model::replica_meta::{Binding, ReplicaMeta};

// What became of one page of an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageOutcome {
    Applied,
    // Some of its rows are in, and its cursor is not: the page is asked for again.
    Partial,
    // Its rows and its cursor are in, and not every entry they cover has left the queue.
    Unsettled,
    Reset,
    Gone,
    NotFound,
    // The end of a scope the replica knows better of.
    Ignored,
    // A page of a scope the replica follows no more.
    Outside,
    // The scope's cursor moved since the page was asked for.
    Stale,
    // A page that does not read: nothing of it is taken, and it stops no other.
    Unread,
}

impl PageOutcome {
    const ALL: [Self; 10] = [
        Self::Applied,
        Self::Partial,
        Self::Unsettled,
        Self::Reset,
        Self::Gone,
        Self::NotFound,
        Self::Ignored,
        Self::Outside,
        Self::Stale,
        Self::Unread,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Partial => "partial",
            Self::Unsettled => "unsettled",
            Self::Reset => "reset",
            Self::Gone => "gone",
            Self::NotFound => "not-found",
            Self::Ignored => "ignored",
            Self::Outside => "outside",
            Self::Stale => "stale",
            Self::Unread => "unread",
        }
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|outcome| outcome.name() == name)
    }
}

// How far an answer was taken in: the pages before this one are done, and of this one the rows before a place are in, or the entries its cursor covers up to one of them were let go of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullPlace {
    // No page yet, and the answer's head neither.
    Unread,
    // The rows of a page from one on, into the row set of a generation once the first of them are in.
    Rows {
        page: usize,
        from: usize,
        filling: Option<u64>,
    },
    // What a page's cursor covers, after an entry.
    Settling {
        page: usize,
        after: u64,
    },
}

impl PullPlace {
    pub fn page(page: usize) -> Self {
        Self::Rows {
            page,
            from: 0,
            filling: None,
        }
    }

    fn to_json(self) -> Json {
        let place = ObjectBuilder::new();
        match self {
            Self::Unread => place.object(),
            Self::Rows {
                page,
                from,
                filling,
            } => {
                let place = place.count("page", page as u64).count("from", from as u64);
                match filling {
                    Some(filling) => place.count("filling", filling).object(),
                    None => place.object(),
                }
            }
            Self::Settling { page, after } => {
                place.count("page", page as u64).count("after", after).object()
            }
        }
    }

    fn decode(place: &Json) -> Option<Self> {
        let count = |member: &str| place.get(member)?.as_number()?.safe_count();
        let Some(page) = count("page") else {
            return Some(Self::Unread);
        };
        let page = usize::try_from(page).ok()?;

        match count("after") {
            Some(after) => Some(Self::Settling { page, after }),
            None => Some(Self::Rows {
                page,
                from: usize::try_from(count("from")?).ok()?,
                filling: count("filling"),
            }),
        }
    }
}

// A pull whose answer is still to come, or is being taken in: the replica's id and the binding it was asked under, each scope with the cursor it was asked from, and what became of the pages so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullOut {
    replica: ReplicaId,
    binding: Binding,
    asked: Vec<(ScopeRef, Option<Cursor>)>,
    place: PullPlace,
    outcomes: Vec<(ScopeRef, PageOutcome)>,
}

impl PullOut {
    pub fn new(
        replica: ReplicaId,
        binding: Binding,
        asked: Vec<(ScopeRef, Option<Cursor>)>,
    ) -> Self {
        Self {
            replica,
            binding,
            asked,
            place: PullPlace::Unread,
            outcomes: Vec::new(),
        }
    }

    // Whether a replica is the one that asked: under the id it had then, and for the same person.
    pub fn is_of(&self, meta: &ReplicaMeta) -> bool {
        self.replica == *meta.replica() && self.binding == meta.binding()
    }

    // Its own answer gave the replica another id.
    pub fn renamed(self, replica: ReplicaId) -> Self {
        Self { replica, ..self }
    }

    pub fn asked(&self) -> &[(ScopeRef, Option<Cursor>)] {
        &self.asked
    }

    // The cursor a scope was asked from, which is none at its start; none where it was not asked for.
    pub fn cursor(&self, scope: &ScopeRef) -> Option<Option<&Cursor>> {
        let asked = self.asked.iter().find(|(asked, _)| asked == scope);
        asked.map(|(_, cursor)| cursor.as_ref())
    }

    pub fn place(&self) -> PullPlace {
        self.place
    }

    pub fn outcomes(&self) -> &[(ScopeRef, PageOutcome)] {
        &self.outcomes
    }

    pub fn at(self, place: PullPlace) -> Self {
        Self { place, ..self }
    }

    pub fn with_outcome(mut self, scope: &ScopeRef, outcome: PageOutcome) -> Self {
        self.outcomes.push((scope.clone(), outcome));
        self
    }

    fn to_json(&self) -> Json {
        let asked = self.asked.iter().map(|(scope, cursor)| {
            let cursor = cursor.as_ref().map(Cursor::encode);
            let asked = ObjectBuilder::new().str_or_null("cursor", cursor.as_deref());
            asked.str("scope", &scope.to_string()).object()
        });
        let outcomes = self.outcomes.iter().map(|(scope, outcome)| {
            let outcome = ObjectBuilder::new().str("outcome", outcome.name());
            outcome.str("scope", &scope.to_string()).object()
        });
        ObjectBuilder::new()
            .json("asked", Json::Array(asked.collect()))
            .json("binding", self.binding.to_json())
            .json("outcomes", Json::Array(outcomes.collect()))
            .json("place", self.place.to_json())
            .str("replica", self.replica.as_str())
            .object()
    }

    fn decode(out: &Json) -> Option<Self> {
        let scope = |listed: &Json| ScopeRef::new(listed.get("scope")?.as_str()?).ok();
        let asked = out.get("asked")?.as_array()?.iter().map(|asked| {
            let cursor = asked.get("cursor")?;
            if cursor == &Json::Null {
                return Some((scope(asked)?, None));
            }
            Some((scope(asked)?, Some(Cursor::decode(cursor.as_str()?).ok()?)))
        });
        let outcomes = out.get("outcomes")?.as_array()?.iter().map(|said| {
            let outcome = PageOutcome::named(said.get("outcome")?.as_str()?)?;
            Some((scope(said)?, outcome))
        });

        Some(Self {
            replica: ReplicaId::new(out.get("replica")?.as_str()?).ok()?,
            binding: Binding::decode(out.get("binding")?)?,
            asked: asked.collect::<Option<Vec<_>>>()?,
            place: PullPlace::decode(out.get("place")?)?,
            outcomes: outcomes.collect::<Option<Vec<_>>>()?,
        })
    }
}

// One unbroken run of failed pulls of a scope alone, by the instants of the first and the last.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FaultRun {
    scope: ScopeRef,
    first: u64,
    last: u64,
}

// The runs that bound how long a command waits for a scope its answer joined to another's, where that scope's pulls keep failing though the server answers others. A process begins without any.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PullFaults {
    runs: Vec<FaultRun>,
    served_at: Option<u64>,
}

impl PullFaults {
    // The server answered a request at an instant.
    pub fn served(self, now: u64) -> Self {
        Self {
            served_at: Some(now),
            ..self
        }
    }

    // A pull failed: only a server's own fault over one scope alone is that scope's. It answers the scope once its run is so long that what waits for it goes as it stands.
    pub fn failed(
        mut self,
        scopes: &[ScopeRef],
        status: u16,
        now: u64,
    ) -> (Self, Option<ScopeRef>) {
        let ([scope], 500..=599) = (scopes, status) else {
            return (self, None);
        };

        let gap = u64::try_from(JOINED_PULL_GAP.as_millis()).unwrap_or(u64::MAX);
        let fault = u64::try_from(JOINED_PULL_FAULT.as_millis()).unwrap_or(u64::MAX);
        let run = self.runs.iter_mut().find(|run| run.scope == *scope);
        let Some(run) = run.filter(|run| now.saturating_sub(run.last) <= gap) else {
            let scope = scope.clone();
            let mut faults = self.ended(&scope);
            faults.runs.push(FaultRun {
                scope,
                first: now,
                last: now,
            });
            return (faults, None);
        };

        run.last = now;
        let first = run.first;
        let answers = self.served_at.is_some_and(|served_at| served_at >= first);
        let due = answers && now.saturating_sub(first) >= fault;
        (self, due.then(|| scope.clone()))
    }

    // A page of the scope came, or what waited for it went.
    pub fn ended(mut self, scope: &ScopeRef) -> Self {
        self.runs.retain(|run| run.scope != *scope);
        self
    }

    fn to_json(&self) -> Json {
        let runs = self.runs.iter().map(|run| {
            let run_json = ObjectBuilder::new().count("first", run.first).count("last", run.last);
            run_json.str("scope", &run.scope.to_string()).object()
        });
        let faults = ObjectBuilder::new().json("runs", Json::Array(runs.collect()));
        match self.served_at {
            Some(served_at) => faults.count("servedAt", served_at).object(),
            None => faults.object(),
        }
    }

    fn decode(faults: &Json) -> Option<Self> {
        let count = |of: &Json, member: &str| of.get(member)?.as_number()?.safe_count();
        let runs = faults.get("runs")?.as_array()?.iter().map(|run| {
            Some(FaultRun {
                scope: ScopeRef::new(run.get("scope")?.as_str()?).ok()?,
                first: count(run, "first")?,
                last: count(run, "last")?,
            })
        });
        Some(Self {
            runs: runs.collect::<Option<Vec<FaultRun>>>()?,
            served_at: count(faults, "servedAt"),
        })
    }
}

// The subscription set of a binding, as it was last reconciled.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FollowedSet {
    binding: Binding,
    scopes: BTreeSet<ScopeRef>,
}

// What the puller keeps in memory between two calls: which scopes are to be pulled, which of them wait for the server to hold them, the subscription set as it was last reconciled, the pull that is out, its wait, and when it looks again with nothing to call it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Puller {
    // Every scope of the set, which each pull reads anew; or these, in their order, with what joined the set since.
    every: bool,
    joined: bool,
    wanted: Vec<ScopeRef>,
    awaiting: Vec<ScopeRef>,
    reconciled: Option<FollowedSet>,
    out: Option<PullOut>,
    wait: RequestWait,
    fallback: Option<u64>,
    // The scopes a pull asked for since the engine started has brought to their head, for the binding they were reconciled under.
    whole: BTreeSet<ScopeRef>,
    // Nothing may be pulled as the store stands, until something wakes the puller.
    asleep: bool,
    faults: PullFaults,
}

impl Puller {
    // The puller of an engine that has only started.
    pub fn started() -> Self {
        Self::default().woken(0)
    }

    // The instant the next pull is due; none while one is out, whose answer says, and while nothing is wanted.
    pub fn due(&self) -> Option<u64> {
        if self.out.is_some() || self.asleep {
            return None;
        }
        match self.is_called() {
            true => Some(self.wait.until()),
            false => self.fallback,
        }
    }

    // Whether there is anything to pull, or may be: the pull itself tells which scopes of the set are to be asked for.
    pub fn is_called(&self) -> bool {
        self.every || self.joined || !self.wanted.is_empty()
    }

    pub fn wanted(&self) -> &[ScopeRef] {
        &self.wanted
    }

    pub fn out(&self) -> Option<&PullOut> {
        self.out.as_ref()
    }

    pub fn wait(&self) -> &RequestWait {
        &self.wait
    }

    pub fn faults(&self) -> &PullFaults {
        &self.faults
    }

    // The binding the subscription set was last reconciled under.
    pub fn binding(&self) -> Option<&Binding> {
        self.reconciled.as_ref().map(|set| &set.binding)
    }

    // The subscription set, as it was last reconciled.
    pub fn set(&self) -> Vec<ScopeRef> {
        let set = self.reconciled.iter().flat_map(|set| &set.scopes);
        set.cloned().collect()
    }

    pub fn is_asleep(&self) -> bool {
        self.asleep
    }

    // The scopes of the set the server holds, or may: all but those whose record is still to be sent.
    pub fn followable(&self) -> BTreeSet<ScopeRef> {
        let scopes = self.reconciled.iter().flat_map(|set| &set.scopes);
        scopes.filter(|scope| !self.awaiting.contains(scope)).cloned().collect()
    }

    // Whether a pull of a scope is out and another is to follow it.
    pub fn goes_again(&self, scope: &ScopeRef) -> bool {
        let out = self.out.as_ref().is_some_and(|out| out.cursor(scope).is_some());
        out && self.wanted.contains(scope)
    }

    // Whether a scope is of the subscription set, as it was last reconciled; before any was, nothing says it is not.
    pub fn follows(&self, scope: &ScopeRef) -> bool {
        self.reconciled.as_ref().is_none_or(|set| set.scopes.contains(scope))
    }

    // Every scope is to be pulled, as at a start, a return to the front, a network that is back and an account that changed.
    pub fn woken(self, mono: u64) -> Self {
        Self {
            every: true,
            asleep: false,
            wait: self.wait.kicked(mono),
            ..self
        }
    }

    // The same, as soon as the wait allows: the replica took another id, or its server another epoch.
    pub fn wanting_every(self) -> Self {
        Self {
            every: true,
            asleep: false,
            ..self
        }
    }

    pub fn slept(self) -> Self {
        Self {
            asleep: true,
            out: None,
            ..self
        }
    }

    // The server told of a scope what a pull alone brings.
    pub fn called(self, scope: &ScopeRef, mono: u64) -> Self {
        let wait = self.wait.kicked(mono);
        self.wanting(std::slice::from_ref(scope)).with_wait(wait)
    }

    // Some scopes are no more, which the next reconciling finds too.
    pub fn parted(mut self, scopes: &[ScopeRef]) -> Self {
        if let Some(reconciled) = &mut self.reconciled {
            reconciled.scopes.retain(|scope| !scopes.contains(scope));
        }
        self.wanted.retain(|scope| !scopes.contains(scope));
        self.awaiting.retain(|scope| !scopes.contains(scope));
        self.whole.retain(|scope| !scopes.contains(scope));
        self
    }

    // The set may have moved: a row came by which other scopes may be of it, or a product closed one.
    pub fn joining(self) -> Self {
        Self {
            joined: true,
            ..self
        }
    }

    // Some scopes are to be pulled, after those that are already.
    pub fn wanting(mut self, scopes: &[ScopeRef]) -> Self {
        for scope in scopes {
            if !self.wanted.contains(scope) {
                self.wanted.push(scope.clone());
            }
        }
        self
    }

    // What the server took in some scopes comes with their next pull, and it may hold the scopes that waited for it now.
    pub fn acked(mut self, scopes: &BTreeSet<ScopeRef>) -> Self {
        if scopes.is_empty() {
            return self;
        }

        let scopes: Vec<ScopeRef> = scopes.iter().cloned().chain(self.awaiting.drain(..)).collect();
        self.wanting(&scopes)
    }

    // A scope a product opened is of the set at once, and is pulled.
    pub fn subscribed(mut self, scopes: &[ScopeRef]) -> Self {
        if let Some(reconciled) = &mut self.reconciled {
            reconciled.scopes.extend(scopes.iter().cloned());
        }
        self.wanting(scopes)
    }

    // The puller of the binding that stands. What was wanted under another is no use to it, be it another replica's or the same one's before its person signed in, and the wait and the runs of faults were for that one's scopes. A pull that is out for that one is still to be answered.
    pub fn bound(self, binding: &Binding) -> Self {
        match &self.reconciled {
            Some(reconciled) if reconciled.binding != *binding => Self {
                out: self.out,
                every: true,
                ..Self::default()
            },
            Some(_) | None => self,
        }
    }

    // The set of a binding as it is now. A pull that wanted every scope takes all of it, and any other what it wanted of it and what joined it since the last.
    pub fn reconciled(self, binding: Binding, set: &[ScopeRef]) -> Self {
        let before = self.reconciled.as_ref().map(|before| &before.scopes);
        let joins = |scope: &ScopeRef| before.is_none_or(|before| !before.contains(scope));
        let wanted: Vec<ScopeRef> = match self.every {
            true => set.to_vec(),
            false => {
                let kept = self.wanted.iter().filter(|scope| set.contains(scope));
                let others = set.iter().filter(|scope| !self.wanted.contains(scope));
                kept.chain(others.filter(|scope| joins(scope))).cloned().collect()
            }
        };

        Self {
            every: false,
            joined: false,
            wanted,
            reconciled: Some(FollowedSet {
                binding,
                scopes: set.iter().cloned().collect(),
            }),
            // What left the set is no longer kept as new.
            whole: self.whole.into_iter().filter(|scope| set.contains(scope)).collect(),
            ..self
        }
    }

    // A pull went out for some scopes, and others wait for the server to hold them. None went out where nothing of what was wanted may be asked for.
    pub fn sent(mut self, out: Option<PullOut>, awaiting: &[ScopeRef]) -> Self {
        let asked = out.iter().flat_map(|out| out.asked.iter().map(|(scope, _)| scope));
        let left: BTreeSet<ScopeRef> = asked.chain(awaiting).cloned().collect();
        self.wanted.retain(|scope| !left.contains(scope));
        for scope in awaiting {
            if !self.awaiting.contains(scope) {
                self.awaiting.push(scope.clone());
            }
        }
        Self { out, ..self }
    }

    pub fn with_out(self, out: Option<PullOut>) -> Self {
        Self { out, ..self }
    }

    pub fn with_wait(self, wait: RequestWait) -> Self {
        Self { wait, ..self }
    }

    // The server answered some request of the engine's, whichever it was.
    pub fn served(self, mono: u64) -> Self {
        Self {
            faults: self.faults.served(mono),
            ..self
        }
    }

    pub fn with_faults(self, faults: PullFaults) -> Self {
        Self { faults, ..self }
    }

    // The scopes a pull asked for that brought nothing go again.
    pub fn unanswered(self) -> Self {
        let asked = self.out.iter().flat_map(|out| out.asked.iter().map(|(scope, _)| scope));
        let asked: Vec<ScopeRef> = asked.cloned().collect();
        self.with_out(None).wanting(&asked)
    }

    // An answer was taken in whole. With nobody to call it the puller looks again after a while.
    pub fn taken(self, mono: u64) -> Self {
        let after = u64::try_from(PULL_FALLBACK.as_millis()).unwrap_or(u64::MAX);
        Self {
            out: None,
            fallback: Some(mono.saturating_add(after)),
            ..self
        }
    }

    // Pulls brought these to their head.
    pub fn reached(mut self, scopes: &[ScopeRef]) -> Self {
        self.whole.extend(scopes.iter().cloned());
        self
    }

    // What was read of a scope is let go of, and it is pulled from its start.
    pub fn emptied(mut self, scope: &ScopeRef, mono: u64) -> Self {
        self.whole.remove(scope);
        self.called(scope, mono)
    }

    // Whether a pull asked for since the engine started has brought a scope to its head, for the replica that is active.
    pub fn is_whole(&self, scope: &ScopeRef, binding: &Binding) -> bool {
        self.binding() == Some(binding) && self.whole.contains(scope)
    }

    // Whether it is time to look again though nothing called for it.
    pub fn falls_back(&self, mono: u64) -> bool {
        !self.is_called() && self.fallback.is_some_and(|fallback| fallback <= mono)
    }

    pub fn to_json(&self) -> Json {
        let named = |scopes: Vec<&ScopeRef>| {
            let scopes = scopes.into_iter().map(|scope| Json::String(scope.to_string().into()));
            Json::Array(scopes.collect())
        };
        let mut puller = ObjectBuilder::new()
            .bool("asleep", self.asleep)
            .json("awaiting", named(self.awaiting.iter().collect()))
            .bool("every", self.every)
            .json("faults", self.faults.to_json())
            .bool("joined", self.joined)
            .json("wait", self.wait.to_json())
            .json("wanted", named(self.wanted.iter().collect()));
        if let Some(fallback) = self.fallback {
            puller = puller.count("fallback", fallback);
        }
        if let Some(reconciled) = &self.reconciled {
            let followed = ObjectBuilder::new().json("binding", reconciled.binding.to_json());
            let followed = followed.json("scopes", named(reconciled.scopes.iter().collect()));
            puller = puller.json("reconciled", followed.object());
        }
        if let Some(out) = &self.out {
            puller = puller.json("out", out.to_json());
        }
        if !self.whole.is_empty() {
            puller = puller.json("whole", named(self.whole.iter().collect()));
        }
        puller.object()
    }

    pub(crate) fn decode(puller: &Json) -> Option<Self> {
        let known = [
            "asleep",
            "awaiting",
            "every",
            "fallback",
            "faults",
            "joined",
            "out",
            "reconciled",
            "wait",
            "wanted",
            "whole",
        ];
        let members = puller.as_object().filter(|puller: &&Object| puller.holds_only(&known))?;
        let named = |scopes: &Json| {
            let scopes = scopes.as_array()?.iter().map(|scope| ScopeRef::new(scope.as_str()?).ok());
            scopes.collect::<Option<Vec<ScopeRef>>>()
        };
        let reconciled = match members.get("reconciled") {
            Some(reconciled) => Some(FollowedSet {
                binding: Binding::decode(reconciled.get("binding")?)?,
                scopes: named(reconciled.get("scopes")?)?.into_iter().collect(),
            }),
            None => None,
        };
        let out = match members.get("out") {
            Some(out) => Some(PullOut::decode(out)?),
            None => None,
        };
        let whole = match members.get("whole") {
            Some(whole) => named(whole)?.into_iter().collect(),
            None => BTreeSet::new(),
        };

        Some(Self {
            every: *members.get("every")? == Json::Bool(true),
            joined: *members.get("joined")? == Json::Bool(true),
            wanted: named(members.get("wanted")?)?,
            awaiting: named(members.get("awaiting")?)?,
            reconciled,
            out,
            wait: RequestWait::decode(members.get("wait")?)?,
            fallback: members
                .get("fallback")
                .and_then(Json::as_number)
                .and_then(Number::safe_count),
            whole,
            asleep: *members.get("asleep")? == Json::Bool(true),
            faults: PullFaults::decode(members.get("faults")?)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::{AccountId, ReplicaId};

    use super::*;
    use crate::store::key::Handle;

    fn scope(text: &str) -> ScopeRef {
        ScopeRef::new(text).unwrap()
    }

    fn johns() -> Binding {
        let replica = ReplicaId::new("rp_000000000000000000000000000000b1").unwrap();
        Binding::new(
            Handle::new(&replica),
            Some(AccountId::new("John Doe").unwrap()),
        )
    }

    #[test]
    fn a_puller_is_read_back_from_its_form_as_it_was_and_from_no_other() {
        let cursor = Cursor::decode("eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6NH0").unwrap();
        let asked = vec![
            (scope("self/probe"), Some(cursor)),
            (scope("tree/b_00000001"), None),
        ];
        let replica = ReplicaId::new("rp_000000000000000000000000000000b1").unwrap();
        let out = PullOut::new(replica, johns(), asked);
        let halfway = PullPlace::Rows {
            page: 1,
            from: 64,
            filling: Some(3),
        };
        let settling = PullPlace::Settling { page: 1, after: 9 };

        let started = Puller::started();
        let followed = started
            .clone()
            .reconciled(johns(), &[scope("self/probe"), scope("tree/b_00000001")])
            .sent(Some(out.clone()), &[scope("tree/b_00000002")]);
        let filling = followed.clone().with_out(Some(
            out.clone().with_outcome(&scope("self/probe"), PageOutcome::Applied).at(halfway),
        ));
        let settled = filling.clone().with_out(Some(out.at(settling)));
        let (faults, _) = PullFaults::default().served(5).failed(&[scope("self/probe")], 500, 7);
        let failed = settled.clone().taken(9).with_faults(faults).slept();

        for puller in [
            Puller::default(),
            started,
            followed,
            filling,
            settled,
            failed,
        ] {
            assert_eq!(Puller::decode(&puller.to_json()), Some(puller));
        }

        let Json::Object(members) = Puller::started().to_json() else {
            panic!("a puller's form is an object");
        };
        for (missing, _) in members.members() {
            let kept = members.members().iter().filter(|(name, _)| name != missing).cloned();
            let kept = Json::Object(Object::new(kept.collect()));
            assert_eq!(Puller::decode(&kept), None, "without {missing}");
        }
    }

    #[test]
    fn a_scope_that_awaits_its_board_is_wanted_again_once_the_server_took_something() {
        let puller = Puller::started()
            .reconciled(johns(), &[scope("self/probe"), scope("tree/b_00000001")])
            .sent(None, &[scope("tree/b_00000001")]);
        assert_eq!(puller.wanted(), [scope("self/probe")]);

        let puller = puller.acked(&BTreeSet::from([scope("self/probe")]));
        assert_eq!(
            puller.wanted(),
            [scope("self/probe"), scope("tree/b_00000001")]
        );
    }
}
