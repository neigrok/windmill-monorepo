use sync_core::clock::EpochMs;
use sync_core::digest::PayloadDigest;

use crate::admission::result::{Admitted, IntentResult};
use crate::ports::store::{Batch, Request, RequestKey, RequestPart, RequestState};
use crate::refusal::{Refusal, RefusalCode};

// A server-origin call as its request names it: the key, the digest, and where the call stands with it.
#[derive(Clone, Debug, PartialEq)]
pub struct CallRequest {
    key: RequestKey,
    digest: PayloadDigest,
    standing: Standing,
}

// What a call has had of its request's row: nothing yet, parts it replayed, or a part it stored itself.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Standing {
    New,
    Resumed,
    Started,
}

impl CallRequest {
    pub fn new(key: RequestKey, digest: PayloadDigest) -> Self {
        Self {
            key,
            digest,
            standing: Standing::New,
        }
    }

    // After a part of the row was replayed.
    pub fn resumed(self) -> Self {
        let standing = match self.standing {
            Standing::New | Standing::Resumed => Standing::Resumed,
            Standing::Started => Standing::Started,
        };
        Self { standing, ..self }
    }

    // After an admit of this call committed its part.
    pub fn started(self) -> Self {
        Self {
            standing: Standing::Started,
            ..self
        }
    }

    pub fn key(&self) -> &RequestKey {
        &self.key
    }

    // §6.3 over the row as its lock read it: the request to go on with, or the call's answer. Only a new
    // call opens a row, and only a started one minds no lease.
    pub fn look_up(&self, stored: Option<Request>, server_now: EpochMs) -> Lookup {
        let refused = |code| {
            let refusal = IntentResult::Refused(Refusal::new(code));
            Lookup::Answered(Admitted::Answered(refusal))
        };

        let Some(request) = stored else {
            return match self.standing {
                Standing::New => {
                    Lookup::Open(Request::new(self.key.clone(), self.digest, server_now))
                }
                Standing::Resumed | Standing::Started => refused(RefusalCode::Internal),
            };
        };
        if request.digest() != self.digest {
            return match self.standing {
                Standing::New => refused(RefusalCode::RequestConflict),
                Standing::Resumed | Standing::Started => refused(RefusalCode::Internal),
            };
        }

        match (request.state(), self.standing) {
            (RequestState::Done(result), Standing::New | Standing::Resumed | Standing::Started) => {
                Lookup::Answered(Admitted::Stored(result.clone()))
            }
            (RequestState::Running, Standing::Started) => Lookup::Open(request),
            (RequestState::Running, Standing::New | Standing::Resumed) => {
                if request.is_leased(server_now) {
                    return refused(RefusalCode::RequestRunning);
                }
                Lookup::Open(request.renewed(server_now))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lookup {
    Open(Request),
    Answered(Admitted),
}

// The k-th admit of a call with a request.
#[derive(Clone, Copy, Debug)]
pub struct CallPart<'c> {
    call: &'c CallRequest,
    k: u64,
}

impl<'c> CallPart<'c> {
    pub fn new(call: &'c CallRequest, k: u64) -> Self {
        Self { call, k }
    }

    pub fn key(&self) -> &'c RequestKey {
        self.call.key()
    }

    // §6.3 step 2 over the row as its lock read it: part k to run, the result it stored, or the call's
    // answer.
    pub fn claim(&self, stored: Option<Request>, server_now: EpochMs) -> Claim {
        let request = match self.call.look_up(stored, server_now) {
            Lookup::Open(request) => request,
            Lookup::Answered(answer) => return Claim::Answered(answer),
        };

        match request.part(self.k) {
            Some(part) => Claim::Replayed(Admitted::Stored(part.result().clone())),
            None => Claim::Run(PartReceipt::new(request.renewed(server_now), self.k)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Claim {
    Run(PartReceipt),
    Replayed(Admitted),
    Answered(Admitted),
}

// Where a call's admit keeps its answer: the request as locked, its lease renewed, and the part's k.
#[derive(Clone, Debug, PartialEq)]
pub struct PartReceipt {
    request: Request,
    k: u64,
}

impl PartReceipt {
    pub fn new(request: Request, k: u64) -> Self {
        Self { request, k }
    }

    // Step 16 and step R: the admit's answer as part k of the running request.
    pub fn store(&self, result: &IntentResult, batch: &mut Batch) {
        let part = RequestPart::new(self.k, result.to_json());
        batch.put_request(self.request.clone().with_part(part));
    }

    // §6.6: a fault is final at once, so part k and the whole request answer `refused internal`.
    pub fn store_fault(&self, batch: &mut Batch) -> IntentResult {
        let result = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
        let part = RequestPart::new(self.k, result.to_json());
        let ended = self.request.clone().with_part(part).done(result.to_json());
        batch.put_request(ended);
        result
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::{AccountId, RequestId};
    use sync_core::jcs::Canonical;
    use sync_core::json::Json;
    use sync_core::seq::Seq;

    use super::*;
    use crate::ports::store::TableWrite;

    fn john_calls(payload: &str) -> CallRequest {
        let john = AccountId::new("John Doe").unwrap();
        let key = RequestKey::new(john, RequestId::new("Original request").unwrap());
        let payload = Json::String(payload.into());
        CallRequest::new(key, PayloadDigest::new(&Canonical::new(&payload)))
    }

    fn at(ms: u64) -> EpochMs {
        EpochMs::new(ms).unwrap()
    }

    fn answered(code: RefusalCode) -> Lookup {
        Lookup::Answered(Admitted::Answered(IntentResult::Refused(Refusal::new(
            code,
        ))))
    }

    #[test]
    fn a_first_look_up_opens_a_fresh_or_lapsed_request_and_is_answered_by_any_other() {
        let call = john_calls("Big task");
        let other = john_calls("Small task");
        let running = Request::new(call.key().clone(), call.digest, at(1_000));
        let result = Json::String("the result".into());
        let done = running.clone().done(result.clone());

        let fresh = call.look_up(None, at(1_000));
        let other_digest = other.look_up(Some(done.clone()), at(500_000));
        let finished = call.look_up(Some(done), at(1_001));
        let last_leased = call.look_up(Some(running.clone()), at(60_999));
        let first_lapsed = call.look_up(Some(running.clone()), at(61_000));

        assert_eq!(fresh, Lookup::Open(running.clone()));
        assert_eq!(other_digest, answered(RefusalCode::RequestConflict));
        assert_eq!(finished, Lookup::Answered(Admitted::Stored(result)));
        assert_eq!(last_leased, answered(RefusalCode::RequestRunning));
        assert_eq!(first_lapsed, Lookup::Open(running.renewed(at(61_000))));
    }

    #[test]
    fn a_resumed_call_minds_the_lease_and_a_started_one_goes_on_under_any() {
        let call = john_calls("Big task");
        let resumed = call.clone().resumed();
        let started = call.clone().started();
        let started_then_resumed = call.clone().started().resumed();
        let running = Request::new(call.key().clone(), call.digest, at(61_000));
        let result = Json::String("the next holder's".into());
        let done = running.clone().done(result.clone());

        let calls = [&resumed, &started, &started_then_resumed];
        let within_anothers_lease =
            calls.map(|call| call.look_up(Some(running.clone()), at(61_001)));
        let lapsed = resumed.look_up(Some(running.clone()), at(121_000));
        let finished = calls.map(|call| call.look_up(Some(done.clone()), at(61_001)));

        let open = Lookup::Open(running.clone());
        let answer = Lookup::Answered(Admitted::Stored(result));
        assert_eq!(
            within_anothers_lease,
            [answered(RefusalCode::RequestRunning), open.clone(), open]
        );
        assert_eq!(lapsed, Lookup::Open(running.renewed(at(121_000))));
        assert_eq!(finished, [answer.clone(), answer.clone(), answer]);
    }

    #[test]
    fn a_call_that_replayed_or_stored_a_part_is_refused_internal_by_a_row_gone_or_reused() {
        let call = john_calls("Big task");
        let reused = Request::new(
            call.key().clone(),
            john_calls("Small task").digest,
            at(1_000),
        );

        let resumed = call.clone().resumed();
        let started = call.started();
        let answers = [
            resumed.look_up(None, at(500_000)),
            started.look_up(None, at(500_000)),
            resumed.look_up(Some(reused.clone()), at(500_000)),
            started.look_up(Some(reused), at(500_000)),
        ];

        let internal = answered(RefusalCode::Internal);
        assert_eq!(
            answers,
            [
                internal.clone(),
                internal.clone(),
                internal.clone(),
                internal
            ]
        );
    }

    #[test]
    fn a_part_is_replayed_once_stored_and_otherwise_run_under_a_lease_that_never_rewinds() {
        let call = john_calls("Big task").started();
        let kept = Json::String("part 1".into());
        let running = Request::new(call.key().clone(), call.digest, at(61_000))
            .with_part(RequestPart::new(1, kept.clone()));

        let stored = CallPart::new(&call, 1).claim(Some(running.clone()), at(62_000));
        let behind = CallPart::new(&call, 2).claim(Some(running.clone()), at(2_000));
        let ahead = CallPart::new(&call, 2).claim(Some(running.clone()), at(62_000));

        let renewed = running.clone().renewed(at(62_000));
        assert_eq!(stored, Claim::Replayed(Admitted::Stored(kept)));
        assert_eq!(behind, Claim::Run(PartReceipt::new(running, 2)));
        assert_eq!(ahead, Claim::Run(PartReceipt::new(renewed.clone(), 2)));
        assert_eq!(renewed.started_at(), at(62_000));
    }

    #[test]
    fn a_part_keeps_its_answer_in_a_running_request_and_a_fault_ends_the_request_with_it() {
        let call = john_calls("Big task");
        let running = Request::new(call.key().clone(), call.digest, at(1_000));
        let receipt = PartReceipt::new(running.clone(), 2);
        let ok = IntentResult::Ok {
            seq: Seq::new(3).unwrap(),
            write: None,
            detail: None,
        };

        let mut admitted = Batch::new();
        receipt.store(&ok, &mut admitted);
        let mut faulted = Batch::new();
        let fault = receipt.store_fault(&mut faulted);

        let internal = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
        let with_ok = running.clone().with_part(RequestPart::new(2, ok.to_json()));
        let with_fault = running.with_part(RequestPart::new(2, internal.to_json()));
        assert_eq!(
            admitted.requests().values().collect::<Vec<_>>(),
            [&TableWrite::Put(with_ok)]
        );
        assert_eq!(
            faulted.requests().values().collect::<Vec<_>>(),
            [&TableWrite::Put(with_fault.done(internal.to_json()))]
        );
        assert_eq!(fault, internal);
    }
}
