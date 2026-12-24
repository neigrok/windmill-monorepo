use std::collections::BTreeMap;

use sync_core::codes::RefusalCode;
use sync_core::digest::PayloadDigest;
use sync_core::json::{Json, Object};
use sync_core::limits::K_POISON;
use sync_core::number::Number;
use sync_core::seq::{IntentNumber, Seq};
use sync_core::stamp::ServerStamp;

use crate::admission::requests::PartReceipt;
use crate::ports::inverse::SkipCode;
use crate::ports::product::{WriteEntry, WriteStamp};
use crate::ports::store::{Batch, Replica, ResultKey, StoredResult};
use crate::refusal::Refusal;

// Step 16's answer: ok at the origin scope's seq, with a command's write map and detail, or a refusal.
#[derive(Clone, Debug, PartialEq)]
pub enum IntentResult {
    Ok {
        seq: Seq,
        write: Option<Json>,
        detail: Option<Json>,
    },
    Refused(Refusal),
}

impl IntentResult {
    // `{s: 'ok', seq, write?, detail?}` or `{s: 'refused', code, detail?}`.
    pub fn to_json(&self) -> Json {
        let mut members = BTreeMap::new();
        match self {
            Self::Ok { seq, write, detail } => {
                members.insert(Box::from("s"), Json::String("ok".into()));
                members.insert(Box::from("seq"), Json::Number(Number::count(seq.get())));
                if let Some(write) = write {
                    members.insert(Box::from("write"), write.clone());
                }
                if let Some(detail) = detail {
                    members.insert(Box::from("detail"), detail.clone());
                }
            }
            Self::Refused(refusal) => {
                members.insert(Box::from("s"), Json::String("refused".into()));
                members.insert(
                    Box::from("code"),
                    Json::String(refusal.code().name().into()),
                );
                if let Some(detail) = refusal.detail() {
                    members.insert(Box::from("detail"), detail.clone());
                }
            }
        }
        Json::Object(Object::new(members))
    }
}

// What an admission answers: its result, or the result an earlier attempt stored.
#[derive(Clone, Debug, PartialEq)]
pub enum Admitted {
    Answered(IntentResult),
    Stored(Json),
}

impl Admitted {
    pub fn to_json(&self) -> Json {
        match self {
            Self::Answered(result) => result.to_json(),
            Self::Stored(result) => result.clone(),
        }
    }

    pub fn into_json(self) -> Json {
        match self {
            Self::Answered(result) => result.to_json(),
            Self::Stored(result) => result,
        }
    }

    pub fn is_refused(&self) -> bool {
        match self {
            Self::Answered(IntentResult::Refused(_)) => true,
            Self::Answered(IntentResult::Ok { .. }) => false,
            Self::Stored(result) => result.get("s").and_then(Json::as_str) == Some("refused"),
        }
    }

    pub fn is_stored(&self) -> bool {
        match self {
            Self::Answered(_) => false,
            Self::Stored(_) => true,
        }
    }

    // Whether its replica sends the intent again.
    pub fn is_recovered(&self) -> bool {
        RefusalCode::RECOVERED.iter().any(|code| code.name() == self.code())
    }

    // The answer as a log names it, with none of its content: `ok`, or the refusal's code.
    pub fn code(&self) -> &str {
        match self {
            Self::Answered(IntentResult::Ok { .. }) => "ok",
            Self::Answered(IntentResult::Refused(refusal)) => refusal.code().name(),
            Self::Stored(result) => {
                let code = result.get("code").or(result.get("s"));
                code.and_then(Json::as_str).unwrap_or_default()
            }
        }
    }
}

// Its intent's answer, its call request's answer in its place, or the answer its fault ends its call with.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Intent(Admitted),
    Request(Admitted),
    Fault(IntentResult),
}

impl Outcome {
    pub fn into_numbered(self) -> Admitted {
        match self {
            Self::Intent(admitted) => admitted,
            Self::Request(_) | Self::Fault(_) => {
                unreachable!("a replica's intent is part of no call")
            }
        }
    }
}

// What became of one operation of a restore, or of an inverse's one effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationOutcome {
    Applied,
    Skipped(SkipCode),
}

// A restore's or inverse's detail, written by the engine alone: one outcome per operation, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InverseDetail {
    outcomes: Vec<OperationOutcome>,
}

impl InverseDetail {
    pub fn new(outcomes: Vec<OperationOutcome>) -> Self {
        Self { outcomes }
    }

    // `{inverse: {outcomes: [{index, s: 'applied'} | {index, s: 'skipped', code}]}}`.
    pub fn to_json(&self) -> Json {
        let outcomes = self.outcomes.iter().enumerate().map(|(index, outcome)| {
            let (state, code) = match outcome {
                OperationOutcome::Applied => ("applied", None),
                OperationOutcome::Skipped(code) => ("skipped", Some(code.name())),
            };
            let code = code.map(|code| (Box::from("code"), Json::String(code.into())));
            let members = BTreeMap::from([
                (
                    Box::from("index"),
                    Json::Number(Number::count(index as u64)),
                ),
                (Box::from("s"), Json::String(state.into())),
            ]);
            Json::Object(Object::new(members.into_iter().chain(code).collect()))
        });

        let outcomes = BTreeMap::from([(Box::from("outcomes"), Json::Array(outcomes.collect()))]);
        let detail = BTreeMap::from([(Box::from("inverse"), Json::Object(Object::new(outcomes)))]);
        Json::Object(Object::new(detail))
    }
}

// D-20: one entry `{t, id, from?, born?, f?}` per record a command wrote, minted stamps filled in.
pub fn write_map(entries: &[WriteEntry], minted: Option<&ServerStamp>) -> Json {
    let stamp_json = |stamp: WriteStamp| match (stamp, minted) {
        (WriteStamp::Carried(stamp), Some(_) | None) => stamp.to_json(),
        (WriteStamp::Minted, Some(minted)) => minted.stamp().to_json(),
        (WriteStamp::Minted, None) => Json::Null,
    };

    let written = entries.iter().map(|entry| {
        let type_decl = entry.type_decl();
        let mut members = BTreeMap::from([
            (Box::from("t"), Json::String(type_decl.name().into())),
            (Box::from("id"), entry.id().to_json()),
        ]);
        if let Some(from) = entry.from() {
            members.insert(Box::from("from"), from.to_json());
        }
        if let Some(born) = entry.born() {
            members.insert(Box::from("born"), stamp_json(born));
        }

        let fields = entry.fields().iter().filter_map(|(field_id, stamp)| {
            let field = type_decl.field_by_id(*field_id)?;
            Some((Box::from(field.name()), stamp_json(*stamp)))
        });
        let fields: BTreeMap<Box<str>, Json> = fields.collect();
        if !fields.is_empty() {
            members.insert(Box::from("f"), Json::Object(Object::new(fields)));
        }
        Json::Object(Object::new(members))
    });
    Json::Array(written.collect())
}

// Where step 3.3 keeps the place of an intent's answer: a replica's result row, or a call's part.
#[derive(Clone, Debug, PartialEq)]
pub enum Receipt {
    Replica(ReplicaReceipt),
    Part(PartReceipt),
}

impl Receipt {
    pub fn store(&self, result: &IntentResult, batch: &mut Batch) {
        match self {
            Self::Replica(receipt) => receipt.store(result, 0, batch),
            Self::Part(receipt) => receipt.store(result, batch),
        }
    }

    // A replica's fault counted toward `K_POISON`; a call's ends the call at its first.
    pub fn count_fault(&self, prior_faults: u64, batch: &mut Batch) -> Counted {
        match self {
            Self::Replica(receipt) => receipt.count_fault(prior_faults, batch),
            Self::Part(receipt) => Counted::Ended(receipt.store_fault(batch)),
        }
    }
}

// Where a replica intent's answer is kept: its replica as locked, its n, and its digest.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplicaReceipt {
    replica: Replica,
    n: IntentNumber,
    digest: PayloadDigest,
}

impl ReplicaReceipt {
    pub fn new(replica: Replica, n: IntentNumber, digest: PayloadDigest) -> Self {
        Self { replica, n, digest }
    }

    pub fn key(&self) -> ResultKey {
        ResultKey::new(*self.replica.id(), self.n)
    }

    pub fn n(&self) -> IntentNumber {
        self.n
    }

    pub fn digest(&self) -> PayloadDigest {
        self.digest
    }

    // Step 16 and step R: the answer upserted under `(replica, n)`, and `last_n := n`.
    pub fn store(&self, result: &IntentResult, faults: u64, batch: &mut Batch) {
        let stored = StoredResult::new(self.key(), self.digest, Some(result.to_json()), faults);
        batch.put_result(stored);
        batch.put_replica(self.replica.clone().with_last_n(self.n));
    }

    // A fault counted on the result row; the K-th answers `refused internal` for good.
    pub fn count_fault(&self, prior_faults: u64, batch: &mut Batch) -> Counted {
        let faults = prior_faults + 1;
        let poisoned = usize::try_from(faults).is_ok_and(|faults| faults >= K_POISON);
        if poisoned {
            let result = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
            self.store(&result, faults, batch);
            return Counted::Poisoned(result);
        }

        let stored = StoredResult::new(self.key(), self.digest, None, faults);
        batch.put_result(stored);
        Counted::Faulted(faults)
    }
}

// What a kept fault left: a count below `K_POISON`, the poisoned intent's final answer, or its call's.
#[derive(Clone, Debug, PartialEq)]
pub enum Counted {
    Faulted(u64),
    Poisoned(IntentResult),
    Ended(IntentResult),
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::id::{AccountId, ReplicaId};
    use sync_core::jcs::Canonical;

    use super::*;

    #[test]
    fn a_counted_fault_keeps_the_replica_open_until_the_kth_stores_refused_internal_and_takes_its_n()
     {
        let replica = Replica::new(
            ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            AccountId::new("John Doe").unwrap(),
            EpochMs::ZERO,
        );
        let n = IntentNumber::new(5).unwrap();
        let digest = PayloadDigest::new(&Canonical::new(&Json::parse(br#"{"d": []}"#).unwrap()));
        let receipt = ReplicaReceipt::new(replica.clone(), n, digest);

        let mut second_batch = Batch::new();
        let second = receipt.count_fault(1, &mut second_batch);
        let mut third_batch = Batch::new();
        let third = receipt.count_fault(2, &mut third_batch);

        let refused = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
        let mut counted = Batch::new();
        counted.put_result(StoredResult::new(receipt.key(), digest, None, 2));
        let mut poisoned = Batch::new();
        poisoned.put_result(StoredResult::new(
            receipt.key(),
            digest,
            Some(refused.to_json()),
            3,
        ));
        poisoned.put_replica(replica.with_last_n(n));
        assert_eq!(second, Counted::Faulted(2));
        assert_eq!(second_batch, counted);
        assert_eq!(third, Counted::Poisoned(refused));
        assert_eq!(third_batch, poisoned);
    }
}
