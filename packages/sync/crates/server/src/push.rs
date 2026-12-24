use std::collections::BTreeSet;
use std::iter;
use std::ops::ControlFlow;
use std::slice;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::codes::ErrorCode;
use sync_core::declarations::registry::Registry;
use sync_core::id::ReplicaId;
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::{Json, Object};
use sync_core::limits::{ByteCount, TRANSIENT_RETRY};
use sync_core::seq::IntentNumber;

use crate::admission::widest_answer::{NumberedResult, WidestAnswer};
use crate::errors::{AdmitError, FaultCount, PushRequestError};
use crate::ports::store::{Epoch, Replica};

// Exactly `{account, ackThrough, intents, replica}`; intents in ascending `n`, ties in request order.
#[derive(Clone, Debug, PartialEq)]
pub struct PushRequest {
    replica: ReplicaId,
    account: Box<str>,
    ack_through: IntentNumber,
    intents: Vec<PushIntent>,
}

// An intent whole, as its digest reads it, and the `n` its replica gave it.
#[derive(Clone, Debug, PartialEq)]
pub struct PushIntent {
    n: IntentNumber,
    intent: Json,
}

impl PushRequest {
    // The body's shape, then its count of intents.
    pub fn new(body: &[u8], max_intents: usize) -> Result<Self, PushRequestError> {
        let Json::Object(members) = Json::parse(body).map_err(PushRequestError::NotJson)? else {
            return Err(PushRequestError::NotAPush);
        };
        let Ok(members) = <Box<[(Box<str>, Json); 4]>>::try_from(members.into_members()) else {
            return Err(PushRequestError::NotAPush);
        };
        let names = members.each_ref().map(|(name, _)| &**name);
        if names != ["account", "ackThrough", "intents", "replica"] {
            return Err(PushRequestError::NotAPush);
        }
        let [(_, account), (_, ack_through), (_, intents), (_, replica)] = *members;

        let Some(replica) = replica.as_str().and_then(|replica| ReplicaId::new(replica).ok())
        else {
            return Err(PushRequestError::NotAReplica);
        };
        let Json::String(account) = account else {
            return Err(PushRequestError::NotAnAccount);
        };
        let Some(ack_through) = IntentNumber::parse(&ack_through) else {
            return Err(PushRequestError::NotAnAck);
        };
        let Json::Array(intents) = intents else {
            return Err(PushRequestError::NotIntents);
        };

        let intents = intents.into_iter().enumerate().map(|(at, intent)| {
            PushIntent::new(intent).ok_or(PushRequestError::NotAnIntent { at })
        });
        let mut intents: Vec<PushIntent> = intents.collect::<Result<_, _>>()?;
        if intents.len() > max_intents {
            return Err(PushRequestError::TooManyIntents {
                count: intents.len(),
                max: max_intents,
            });
        }
        intents.sort_by_key(PushIntent::n);

        Ok(Self {
            replica,
            account,
            ack_through,
            intents,
        })
    }

    pub fn replica(&self) -> &ReplicaId {
        &self.replica
    }

    // The account its replica is bound to, or is binding to, as the push names it.
    pub fn account(&self) -> &str {
        &self.account
    }

    pub fn ack_through(&self) -> IntentNumber {
        self.ack_through
    }

    // The batch one push takes, and the first intent it leaves to the next.
    pub fn split_batch(&self, registry: &Registry) -> (PushBatch<'_>, Option<&PushIntent>) {
        if let Some((first, rest)) = self.intents.split_first()
            && first.is_scoped(registry)
        {
            let copies = rest.iter().take_while(|intent| intent.n == first.n).count();
            let (copies, left) = rest.split_at(copies);
            let turn = PushTurn::new(first, copies).answered_once();
            return (PushBatch::Scoped(turn), left.first());
        }

        let ordinary = self.intents.iter().take_while(|intent| !intent.is_scoped(registry)).count();
        let (ordinary, left) = self.intents.split_at(ordinary);
        let numbered = ordinary.chunk_by(|intent, next| intent.n == next.n);
        let turns = numbered.filter_map(<[PushIntent]>::split_first);
        let turns = turns.map(|(first, copies)| PushTurn::new(first, copies)).collect();
        (PushBatch::Ordinary(turns), left.first())
    }
}

impl PushIntent {
    // None for what is no object, or numbered below one.
    pub fn new(intent: Json) -> Option<Self> {
        let n = intent.get("n").and_then(IntentNumber::parse)?;
        if n < IntentNumber::FIRST {
            return None;
        }

        Some(Self { n, intent })
    }

    pub fn n(&self) -> IntentNumber {
        self.n
    }

    pub fn intent(&self) -> &Json {
        &self.intent
    }

    // Each text it writes, by its scope, record and field.
    pub fn texts(&self) -> BTreeSet<Canonical> {
        let mut texts = BTreeSet::new();
        for delta in self.intent.get("d").and_then(Json::as_array).unwrap_or_default() {
            let fields = delta.get("x").and_then(Json::as_object).map_or(&[][..], Object::members);
            for (field, _) in fields {
                let named = [self.intent.get("scope"), delta.get("t"), delta.get("id")];
                let named = named.map(|part| part.cloned().unwrap_or(Json::Null));
                let named = named.into_iter().chain([Json::String(field.clone())]);
                texts.insert(Canonical::new(&Json::Array(named.collect())));
            }
        }
        texts
    }

    // Whether it calls a command whose receipt names every scope it wrote, which may fill a response.
    pub fn is_scoped(&self, registry: &Registry) -> bool {
        let name = self.intent.get("cmd").and_then(|called| called.get("name"));
        let command = name.and_then(Json::as_str).and_then(|name| registry.command_id(name));
        command.is_some_and(|command| registry.command(command).scoped_effects())
    }
}

// Ordinary intents up to the first scoped one, or one scoped alone; the rest is the next push's.
#[derive(Clone, Debug, PartialEq)]
pub enum PushBatch<'r> {
    Ordinary(Vec<PushTurn<'r>>),
    Scoped(PushTurn<'r>),
}

impl<'r> PushBatch<'r> {
    pub fn turns(&self) -> &[PushTurn<'r>] {
        match self {
            Self::Ordinary(turns) => turns,
            Self::Scoped(turn) => slice::from_ref(turn),
        }
    }
}

// One `n`: the intent, how often its result is answered, and whether the request gave its `n` to another too.
#[derive(Clone, Debug, PartialEq)]
pub struct PushTurn<'r> {
    intent: &'r PushIntent,
    answers: usize,
    forked: bool,
}

impl<'r> PushTurn<'r> {
    // Answered once for itself and once for each copy.
    pub fn new(intent: &'r PushIntent, copies: &[PushIntent]) -> Self {
        Self {
            intent,
            answers: 1 + copies.len(),
            forked: copies.iter().any(|copy| copy != intent),
        }
    }

    pub fn answered_once(self) -> Self {
        Self { answers: 1, ..self }
    }

    pub fn n(&self) -> IntentNumber {
        self.intent.n()
    }

    pub fn intent(&self) -> &'r Json {
        self.intent.intent()
    }

    pub fn texts(&self) -> BTreeSet<Canonical> {
        self.intent.texts()
    }

    pub fn answers(&self) -> usize {
        self.answers
    }

    pub fn is_forked(&self) -> bool {
        self.forked
    }
}

// A push's `200`: the replica at its durable `last_n`, the results its bound holds, and the retry.
#[derive(Clone, Debug, PartialEq)]
pub struct PushAnswer {
    replica: Replica,
    epoch: Epoch,
    results: Vec<NumberedResult>,
    widest: WidestAnswer,
    bound: ByteCount,
    retry: Option<Retry>,
}

impl PushAnswer {
    // Nothing answered yet, by the replica as the push bound it, within `bound`.
    pub fn new(replica: Replica, epoch: Epoch, bound: ByteCount) -> Self {
        let widest = WidestAnswer::new(&epoch, replica.account());
        Self {
            replica,
            epoch,
            results: Vec::new(),
            widest,
            bound,
            retry: None,
        }
    }

    // A turn's stored result, once per answer: carried while it fits or comes first, else a stop.
    pub fn answered(
        mut self,
        turn: &PushTurn<'_>,
        result: NumberedResult,
    ) -> Result<ControlFlow<Self, Self>, ErrorCode> {
        let n = turn.n();
        let answers = iter::repeat_n(&result, turn.answers());
        let widest = answers.fold(self.widest, WidestAnswer::with_result);
        if !self.results.is_empty() && widest.bytes() > self.bound {
            let full = self.with_last_n(n).with_retry(Retry::at_once(n));
            return Ok(ControlFlow::Break(full));
        }

        if turn.is_forked() {
            let forked = AdmitError::Forked {
                replica: *self.replica.id(),
                n,
            };
            tracing::warn!(n = n.get(), error = %forked, "a push stopped at an intent");
            return Err(ErrorCode::ReplicaForked);
        }

        self.widest = widest;
        self.results.extend(iter::repeat_n(result, turn.answers()));
        Ok(ControlFlow::Continue(self.with_last_n(n)))
    }

    // Stopped at an intent without an answer: a `409`, or the results so far and when to send it again.
    pub fn stopped(self, n: IntentNumber, error: &AdmitError) -> Result<Self, ErrorCode> {
        tracing::warn!(n = n.get(), %error, "a push stopped at an intent");

        match error {
            AdmitError::ReplicaForeign { .. } => Err(ErrorCode::ReplicaForeign),
            AdmitError::Forked { .. } => Err(ErrorCode::ReplicaForked),
            AdmitError::Gap { .. } => Err(ErrorCode::Gap),
            AdmitError::Fenced | AdmitError::Erased => Err(ErrorCode::Unauthenticated),
            AdmitError::Faulted {
                count: FaultCount::Counted(_),
                ..
            } => Ok(self.with_retry(Retry::at_once(n))),
            AdmitError::Transient(_)
            | AdmitError::Faulted {
                count: FaultCount::Uncounted(_),
                ..
            } => Ok(self.with_retry(Retry::later(n))),
        }
    }

    // Short of an intent that follows on from `last_n`, left to the replica's next push.
    pub fn left(self, n: IntentNumber, last_n: IntentNumber) -> Self {
        self.with_last_n(last_n).with_retry(Retry::at_once(n))
    }

    // `last_n` only grows, so the greatest one read is the durable one.
    pub fn with_last_n(self, last_n: IntentNumber) -> Self {
        let last_n = self.replica.last_n().max(last_n);
        Self {
            replica: self.replica.with_last_n(last_n),
            ..self
        }
    }

    pub fn with_retry(self, retry: Retry) -> Self {
        Self {
            retry: Some(retry),
            ..self
        }
    }

    pub fn replica(&self) -> &Replica {
        &self.replica
    }

    // `{as, epoch, lastN, results: [{n, s, …}], retry?, serverTime}`.
    pub fn body(&self, server_time: EpochMs) -> Canonical {
        let mut body = ObjectWriter::new();
        body.str("as", self.replica.account().as_str());
        body.str("epoch", self.epoch.as_str());
        body.count("lastN", self.replica.last_n().get());

        let mut results = body.array("results");
        for result in &self.results {
            results.canonical(result.canonical());
        }

        if let Some(retry) = &self.retry {
            let mut retried = body.object("retry");
            retried.count("n", retry.n.get());
            retried.millis("retryAfterMs", retry.after);
        }
        body.count("serverTime", server_time.get());
        body.finish()
    }
}

// The first intent a push did not process, and how long its replica waits before it sends it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retry {
    n: IntentNumber,
    after: Duration,
}

impl Retry {
    pub fn at_once(n: IntentNumber) -> Self {
        Self {
            n,
            after: Duration::ZERO,
        }
    }

    // After a failure that recorded nothing and may pass.
    pub fn later(n: IntentNumber) -> Self {
        Self {
            n,
            after: TRANSIENT_RETRY,
        }
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::AccountId;
    use sync_core::json::Object;
    use sync_core::seq::Seq;

    use super::*;
    use crate::admission::result::{Admitted, IntentResult};
    use crate::errors::{AdapterReport, FaultCause, StoreFault, TransientCause};

    fn request(intents: &str) -> PushRequest {
        let body = format!(
            r#"{{"replica": "rp_0000000000000000000000000000000a", "account": "John Doe", "ackThrough": 0, "intents": [{intents}]}}"#
        );
        PushRequest::new(body.as_bytes(), 10).unwrap()
    }

    // John's replica answering in epoch one within `bound`, which each test sets as its case needs.
    fn johns_answer(bound: usize) -> PushAnswer {
        let replica = Replica::new(
            ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            AccountId::new("John Doe").unwrap(),
            EpochMs::ZERO,
        );
        PushAnswer::new(
            replica,
            Epoch::new("Epoch one").unwrap(),
            ByteCount::new(bound),
        )
    }

    #[test]
    fn a_push_is_exactly_its_four_members_or_says_which_one_it_is_not() {
        let replica = r#""replica": "rp_0000000000000000000000000000000a""#;
        let account = r#""account": "John Doe""#;
        let bodies = [
            format!(
                r#"{{{replica}, {account}, "ackThrough": 0, "intents": [{{"n": 1}}, {{"n": 2}}]}}"#
            ),
            "[]".to_string(),
            format!(r#"{{{replica}, {account}, "intents": []}}"#),
            format!(r#"{{{replica}, {account}, "ackThrough": 0, "intents": [], "more": 1}}"#),
            format!(r#"{{{replica}, {account}, "acked": 0, "intents": []}}"#),
            format!(r#"{{"replica": "rp_a", {account}, "ackThrough": 0, "intents": []}}"#),
            format!(r#"{{{replica}, "account": null, "ackThrough": 0, "intents": []}}"#),
            format!(r#"{{{replica}, {account}, "ackThrough": -1, "intents": []}}"#),
            format!(r#"{{{replica}, {account}, "ackThrough": 0, "intents": {{}}}}"#),
            format!(r#"{{{replica}, {account}, "ackThrough": 0, "intents": [{{"n": 1}}, []]}}"#),
            format!(r#"{{{replica}, {account}, "ackThrough": 0, "intents": [{{"n": 0}}]}}"#),
            format!(
                r#"{{{replica}, {account}, "ackThrough": 0, "intents": [{{"n": 1}}, {{"n": 2}}, {{"n": 1.5}}]}}"#
            ),
            format!(
                r#"{{{replica}, {account}, "ackThrough": 0, "intents": [{{"n": 1}}, {{"n": 2}}, {{"n": 3}}]}}"#
            ),
        ];

        let errors = bodies.map(|body| PushRequest::new(body.as_bytes(), 2).err());

        assert_eq!(
            errors,
            [
                None,
                Some(PushRequestError::NotAPush),
                Some(PushRequestError::NotAPush),
                Some(PushRequestError::NotAPush),
                Some(PushRequestError::NotAPush),
                Some(PushRequestError::NotAReplica),
                Some(PushRequestError::NotAnAccount),
                Some(PushRequestError::NotAnAck),
                Some(PushRequestError::NotIntents),
                Some(PushRequestError::NotAnIntent { at: 1 }),
                Some(PushRequestError::NotAnIntent { at: 0 }),
                Some(PushRequestError::NotAnIntent { at: 2 }),
                Some(PushRequestError::TooManyIntents { count: 3, max: 2 }),
            ]
        );
    }

    #[test]
    fn a_batch_is_ordinary_intents_up_to_a_scoped_one_or_one_scoped_alone_each_n_a_turn() {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let ordinary = |n: u64| format!(r#"{{"n": {n}, "cmd": {{"name": "probe.start"}}}}"#);
        let other = |n: u64| format!(r#"{{"n": {n}, "cmd": {{"name": "probe.end"}}}}"#);
        let scoped = |n: u64| format!(r#"{{"n": {n}, "cmd": {{"name": "probe.capture"}}}}"#);
        let sent = [
            String::new(),
            [ordinary(2), ordinary(1), ordinary(2)].join(","),
            [ordinary(1), other(1), ordinary(2)].join(","),
            [ordinary(1), scoped(2), ordinary(3)].join(","),
            [ordinary(1), scoped(1)].join(","),
            [scoped(1), scoped(1), ordinary(2)].join(","),
            [scoped(1), ordinary(1), scoped(2)].join(","),
        ];

        let batches = sent.map(|intents| {
            let request = request(&intents);
            let (batch, left) = request.split_batch(&registry);
            let kind = match &batch {
                PushBatch::Ordinary(_) => "ordinary",
                PushBatch::Scoped(_) => "scoped",
            };
            let turns = batch.turns().iter().map(|turn| {
                let forked = if turn.is_forked() { " forked" } else { "" };
                format!("{} x{}{forked}", turn.n().get(), turn.answers())
            });
            let turns = turns.collect::<Vec<String>>().join(", ");
            format!(
                "{kind} [{turns}] left {:?}",
                left.map(|intent| intent.n().get())
            )
        });

        assert_eq!(
            batches,
            [
                "ordinary [] left None",
                "ordinary [1 x1, 2 x2] left None",
                "ordinary [1 x2 forked, 2 x1] left None",
                "ordinary [1 x1] left Some(2)",
                "ordinary [1 x1] left Some(1)",
                "scoped [1 x1] left Some(2)",
                "scoped [1 x1 forked] left Some(2)",
            ]
        );
    }

    #[test]
    fn an_answer_writes_each_result_under_its_n_and_the_greatest_last_n_it_learned() {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();

        let request = request(r#"{"n": 1}, {"n": 2}, {"n": 2}"#);
        let (batch, _) = request.split_batch(&registry);
        let [first, second] = batch.turns() else {
            panic!("two numbers are two turns");
        };

        let stored = br#"{"code": "invalid", "detail": {"n": 7}, "s": "refused"}"#;
        let stored = Admitted::Stored(Json::parse(stored).unwrap());
        let created = IntentResult::Ok {
            seq: Seq::FIRST,
            write: None,
            detail: None,
        };
        let numbered = |turn: &PushTurn<'_>, admitted: Admitted| {
            NumberedResult::new(turn.n(), &admitted.into_json())
        };

        let answer = johns_answer(4_000).answered(first, numbered(first, stored));
        let answer = answer.unwrap().continue_value().unwrap();
        let created = numbered(second, Admitted::Answered(created));
        let answer = answer.answered(second, created).unwrap().continue_value().unwrap();
        let left =
            answer.clone().left(IntentNumber::new(3).unwrap(), IntentNumber::new(4).unwrap());

        let resent = johns_answer(4_000).with_last_n(IntentNumber::new(9).unwrap());
        let empty = numbered(first, Admitted::Stored(Json::Object(Object::default())));
        let resent = resent.answered(first, empty).unwrap().continue_value().unwrap();

        let server_time = EpochMs::new(1_000_000).unwrap();
        assert_eq!(
            [answer, left, resent].map(|answer| answer.body(server_time).as_str().to_string()),
            [
                r#"{"as":"John Doe","epoch":"Epoch one","lastN":2,"results":[{"code":"invalid","detail":{"n":7},"n":1,"s":"refused"},{"n":2,"s":"ok","seq":1},{"n":2,"s":"ok","seq":1}],"serverTime":1000000}"#,
                r#"{"as":"John Doe","epoch":"Epoch one","lastN":4,"results":[{"code":"invalid","detail":{"n":7},"n":1,"s":"refused"},{"n":2,"s":"ok","seq":1},{"n":2,"s":"ok","seq":1}],"retry":{"n":3,"retryAfterMs":0},"serverTime":1000000}"#,
                r#"{"as":"John Doe","epoch":"Epoch one","lastN":9,"results":[{"n":1}],"serverTime":1000000}"#,
            ]
        );
    }

    #[test]
    fn an_intent_without_an_answer_is_a_conflict_or_is_sent_again_at_once_when_its_fault_counted() {
        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let n = IntentNumber::new(2).unwrap();
        let report = || AdapterReport::new("postgres", "the connection is gone");
        let transient = || StoreFault::Transient(TransientCause::Connection(report()));
        let fault = || StoreFault::Fault(FaultCause::Adapter(report()));
        let errors = [
            AdmitError::ReplicaForeign {
                replica,
                bound_to: AccountId::new("Jane Doe").unwrap(),
            },
            AdmitError::Forked { replica, n },
            AdmitError::Gap {
                replica,
                n,
                last_n: IntentNumber::ZERO,
            },
            AdmitError::Transient(transient()),
            AdmitError::Faulted {
                fault: fault(),
                count: FaultCount::Counted(1),
            },
            AdmitError::Faulted {
                fault: fault(),
                count: FaultCount::Uncounted(Box::new(transient())),
            },
        ];

        let stopped = errors.map(|error| johns_answer(4_000).stopped(n, &error));

        assert_eq!(
            stopped,
            [
                Err(ErrorCode::ReplicaForeign),
                Err(ErrorCode::ReplicaForked),
                Err(ErrorCode::Gap),
                Ok(johns_answer(4_000).with_retry(Retry::later(n))),
                Ok(johns_answer(4_000).with_retry(Retry::at_once(n))),
                Ok(johns_answer(4_000).with_retry(Retry::later(n))),
            ]
        );
    }

    #[test]
    fn an_answer_takes_each_n_with_its_copies_while_they_fit_and_its_first_whatever_its_size() {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();

        let request = request(r#"{"n": 1}, {"n": 2}, {"n": 3}, {"n": 3}"#);
        let (batch, _) = request.split_batch(&registry);
        let [first, second, third] = batch.turns() else {
            panic!("three numbers are three turns");
        };

        let created = Json::parse(br#"{"s": "ok", "seq": 10}"#).unwrap();
        let numbered = |turn: &PushTurn<'_>| NumberedResult::new(turn.n(), &created);

        let epoch = Epoch::new("Epoch one").unwrap();
        let account = AccountId::new("John Doe").unwrap();

        let one = WidestAnswer::new(&epoch, &account).with_result(&numbered(first));
        let two = one.with_result(&numbered(second));
        let four = two.with_result(&numbered(third)).with_result(&numbered(third));
        let [one, two, four] = [one, two, four].map(|widest| widest.bytes().get());

        let answer_all = |bound: usize| {
            let mut answer = johns_answer(bound);
            for turn in [first, second, third] {
                answer = match answer.answered(turn, numbered(turn)).unwrap() {
                    ControlFlow::Continue(answer) => answer,
                    ControlFlow::Break(full) => return full,
                };
            }
            answer
        };

        let carried = [one - 1, two, four - 1, four].map(|bound| {
            let answer = answer_all(bound);
            (
                answer.results.len(),
                answer.replica.last_n().get(),
                answer.retry,
            )
        });

        let at_once = |n: u64| Some(Retry::at_once(IntentNumber::new(n).unwrap()));
        assert_eq!(
            carried,
            [
                (1, 2, at_once(2)),
                (2, 3, at_once(3)),
                (2, 3, at_once(3)),
                (4, 3, None)
            ]
        );
    }

    #[test]
    fn a_forked_turn_waits_for_a_retry_behind_a_full_answer_and_is_a_conflict_where_it_has_room() {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();

        let request = request(r#"{"n": 1}, {"n": 2}, {"n": 2, "x": 1}"#);
        let (batch, _) = request.split_batch(&registry);
        let [first, second] = batch.turns() else {
            panic!("two numbers are two turns");
        };

        let created = Json::parse(br#"{"s": "ok", "seq": 10}"#).unwrap();
        let numbered = |turn: &PushTurn<'_>| NumberedResult::new(turn.n(), &created);

        let epoch = Epoch::new("Epoch one").unwrap();
        let account = AccountId::new("John Doe").unwrap();
        let one = WidestAnswer::new(&epoch, &account).with_result(&numbered(first));

        let server_time = EpochMs::new(1_000_000).unwrap();
        let answer_both = |bound: usize| {
            let answer = johns_answer(bound).answered(first, numbered(first));
            let answer = answer.unwrap().continue_value().unwrap();
            let answered = answer.answered(second, numbered(second));
            answered.map(|flow| flow.map_break(|full| full.body(server_time).as_str().to_string()))
        };

        assert_eq!(
            [answer_both(one.bytes().get()), answer_both(4_000)],
            [
                Ok(ControlFlow::Break(
                    r#"{"as":"John Doe","epoch":"Epoch one","lastN":2,"results":[{"n":1,"s":"ok","seq":10}],"retry":{"n":2,"retryAfterMs":0},"serverTime":1000000}"#.to_string()
                )),
                Err(ErrorCode::ReplicaForked),
            ]
        );
    }
}
