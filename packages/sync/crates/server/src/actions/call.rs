use sync_core::codes::RefusalCode;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, GestureId, RequestId};
use sync_core::jcs::ObjectWriter;
use sync_core::json::Json;

use crate::admission::requests::{CallPart, CallRequest, Lookup};
use crate::admission::result::{Admitted, IntentResult, Outcome};
use crate::admission::sender::{Admission, Sender};
use crate::engine::Engine;
use crate::errors::{AdmitError, CallError, OpenError, Panic};
use crate::ports::call::CallAdmits;
use crate::ports::inverse::Inverses;
use crate::ports::product::{Commands, Elsewhere, Projection, Rules};
use crate::ports::runtime::Runtime;
use crate::ports::store::{Batch, RequestKey, RequestRepository, Store, WriteTransaction};
use crate::refusal::Refusal;

impl<S, R, C, I, E, P, Rt> Engine<S, R, C, I, E, P, Rt>
where
    S: Store,
    R: Rules<S::ProductStorage>,
    C: Commands<S::ProductStorage>,
    I: Inverses<S::ProductStorage>,
    E: Elsewhere<S::ProductStorage>,
    P: Projection<S::ProductStorage>,
    Rt: Runtime,
{
    // A tool's admits run in order to the first refusal or the last; with a request, each part is stored and replayed.
    pub async fn call<A: CallAdmits<S::ProductStorage>>(
        &self,
        caller: &AccountId,
        request: Option<&str>,
        tool: &str,
        args: &Json,
        admits: &A,
    ) -> Result<Admitted, CallError> {
        let Ok(request_id) = request.map(RequestId::new).transpose() else {
            let invalid = IntentResult::Refused(Refusal::new(RefusalCode::Invalid));
            return Ok(Admitted::Answered(invalid));
        };

        let gesture = match &request_id {
            Some(id) => GestureId::new(id.as_str()),
            None => {
                let mut bytes = [0; 16];
                self.entropy().fill(&mut bytes);
                GestureId::minted(bytes)
            }
        };
        let mut request = request_id.map(|id| {
            let mut called = ObjectWriter::new();
            called.json("args", args);
            called.str("tool", tool);
            let digest = PayloadDigest::new(&called.finish());
            CallRequest::new(RequestKey::new(caller.clone(), id), digest)
        });

        let mut results: Vec<Json> = Vec::new();
        let mut builder = admits.first();
        let mut k = 1;
        let last = loop {
            let sender = Sender::Call {
                gesture: &gesture,
                part: request.as_ref().map(|request| CallPart::new(request, k)),
            };
            let admission = Admission::new(caller, sender, self.clock().server_now());

            let admitted = match self.admit_built(&admission, &builder).await {
                Ok(Outcome::Intent(admitted)) => admitted,
                Ok(Outcome::Request(answer)) => {
                    let code = answer.code();
                    let stored = answer.is_stored();
                    tracing::info!(tool, k, code, stored, "a call is answered by its request");
                    return Ok(answer);
                }
                Ok(Outcome::Fault(refused)) => return Ok(Admitted::Answered(refused)),
                Err(AdmitError::Erased) => {
                    tracing::info!(tool, k, "a call is refused: its account is erased");
                    let internal = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
                    return Ok(Admitted::Answered(internal));
                }
                Err(error @ AdmitError::Fenced) => {
                    tracing::info!(tool, k, "a call is refused for now: its account is fenced");
                    return Err(CallError::new(error));
                }
                Err(error) => return Err(CallError::new(error)),
            };
            request = match &admitted {
                Admitted::Answered(_) => request.map(CallRequest::started),
                Admitted::Stored(_) => request.map(CallRequest::resumed),
            };

            if admitted.is_refused() {
                break admitted;
            }
            results.push(admitted.to_json());
            let Some(next) = admits.next(&results) else {
                break admitted;
            };
            builder = next;
            k += 1;
        };

        if let Some(request) = &request {
            self.finish(request, tool, &last).await;
        }
        Ok(last)
    }

    // Writes the call's result `done` unless answered or lost; a failed write leaves it `running` for a replay.
    async fn finish(&self, request: &CallRequest, tool: &str, result: &Admitted) {
        let server_now = self.clock().server_now();
        let finished = async {
            let mut transaction = match self.write(request.key().account()).await {
                Ok(transaction) => transaction,
                Err(closed @ (OpenError::Fenced | OpenError::Erased)) => {
                    tracing::info!(tool, %closed, "a call's result is not written");
                    return Ok(());
                }
                Err(OpenError::Store(fault)) => return Err(fault),
            };
            let stored = transaction.requests().lock(request.key()).await;
            let open = match stored.map(|stored| request.look_up(stored, server_now)) {
                Ok(Lookup::Open(open)) => open,
                Ok(Lookup::Answered(answer)) => {
                    let code = answer.code();
                    let stored = answer.is_stored();
                    tracing::info!(
                        tool,
                        code,
                        stored,
                        "a call's result is not written: its request takes none any more"
                    );
                    return transaction.rollback().await;
                }
                Err(fault) => {
                    transaction.rollback().await?;
                    return Err(fault);
                }
            };

            let mut batch = Batch::new();
            batch.put_request(open.done(result.to_json()));
            transaction.commit(batch).await
        };

        if let Err(fault) = Panic::catch(finished).await {
            let code = result.code();
            tracing::error!(tool, code, %fault, "a call's last transaction failed; its result stands");
        }
    }
}
