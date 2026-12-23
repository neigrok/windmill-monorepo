use std::process::Command;

use binding::echo_tables::{EchoPageTable, SpanTable};
use sync_conformance::corpus::{CorpusFile, Document, Vector};
use sync_conformance::families::admit::{AdmitProduct, AdmitVector};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::sent::SentIntent;
use sync_conformance::names::CorpusPath;
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::seq::IntentNumber;
use sync_server::ports::product::Origin;
use sync_server::ports::store::Store;

use crate::memory_tables::MemoryTables;
use crate::section::JournalSection;
use crate::support::JournalAdmission;

// How many writes a run sent, and where the engine parted from the reference or an echo page from its row.
#[derive(Debug, PartialEq)]
struct Differed {
    sent: usize,
    differing: Vec<String>,
}

// So many histories of so many writes, a seed each from the first, as the reference drew and admitted them.
struct Histories {
    first: u64,
    count: usize,
    steps: usize,
}

impl Histories {
    // Seeds drawn in one run of the script, whose answer is held whole.
    const BATCH: usize = 20;

    fn new(first: u64, count: usize, steps: usize) -> Self {
        Self {
            first,
            count,
            steps,
        }
    }

    // Another first seed or another count than the test's own, for a longer run by hand.
    fn asked(self) -> Self {
        let asked = |name: &str| std::env::var(name).ok().and_then(|value| value.parse().ok());
        Self {
            first: asked("JOURNAL_FUZZ_SEED").unwrap_or(self.first),
            count: asked("JOURNAL_FUZZ_HISTORIES").map_or(self.count, |count| count as usize),
            ..self
        }
    }

    fn drawn(first: u64, count: usize, steps: usize) -> CorpusFile {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/rails/fuzz.mjs");
        let drawn = Command::new("node")
            .args([
                script,
                &first.to_string(),
                &count.to_string(),
                &steps.to_string(),
            ])
            .output()
            .unwrap();
        assert!(
            drawn.status.success(),
            "{}",
            String::from_utf8_lossy(&drawn.stderr)
        );

        let path = CorpusPath::new("fuzz.json");
        CorpusFile::new(path.clone(), Document::new(&path, &drawn.stdout).unwrap())
    }

    // Every history over a store of its own.
    async fn replay<C, P, S, F>(&self, stores: &C, tables: F) -> Differed
    where
        C: CorpusStore<JournalSection>,
        F: Fn() -> (P, S),
        P: EchoPageTable<<C::Store as Store>::ProductStorage>,
        S: SpanTable<<C::Store as Store>::ProductStorage>,
    {
        println!(
            "seeds {}..{}, {} writes each",
            self.first,
            self.first + self.count as u64,
            self.steps
        );
        let admission = JournalAdmission::new(tables);

        let mut differed = Differed {
            sent: 0,
            differing: Vec::new(),
        };
        for batch in (0..self.count).step_by(Self::BATCH) {
            let count = Self::BATCH.min(self.count - batch);
            let file = Self::drawn(self.first + batch as u64, count, self.steps);
            for history in file.vectors().unwrap() {
                let (sent, differing) = Self::replay_one(history, stores, &admission).await;
                differed.sent += sent;
                differed.differing.extend(differing);
            }
        }
        differed
    }

    // One history up to its first answer the reference did not give, then its state.
    async fn replay_one<C, P, S, F>(
        history: &Vector,
        stores: &C,
        admission: &JournalAdmission<F>,
    ) -> (usize, Option<String>)
    where
        C: CorpusStore<JournalSection>,
        F: Fn() -> (P, S),
        P: EchoPageTable<<C::Store as Store>::ProductStorage>,
        S: SpanTable<<C::Store as Store>::ProductStorage>,
    {
        let name = history.name().as_str();
        let state = history.input().get("state").unwrap();
        let sent = history.input().get("sent").and_then(Json::as_array).unwrap();
        let john = AccountId::new("A").unwrap();

        let began = EpochMs::new(1).unwrap();
        let binding = admission.binding().unwrap();
        let engine = CorpusEngine::new(stores, state, binding, began).await.unwrap();

        for (at, step) in sent.iter().enumerate() {
            let origin = step.get("origin").unwrap();
            let replica = origin.get("replica").and_then(Json::as_str).unwrap();
            let origin = Origin::Replica {
                replica: ReplicaId::new(replica).unwrap(),
                n: IntentNumber::parse(origin.get("n").unwrap()).unwrap(),
            };

            engine.wall().set(EpochMs::parse(step.get("serverNow").unwrap()).unwrap());
            let sent = SentIntent::new(&john, &origin, step.get("intent").unwrap());
            let (_, answered) = AdmitVector::answer(&sent.admit(engine.engine()).await);

            let answered = Canonical::new(&answered);
            let expected = Canonical::new(step.get("result").unwrap());
            if answered.as_str() != expected.as_str() {
                let differing = format!(
                    "{name}, write {at}: {}\n  answered {}\n  expected {}",
                    Canonical::new(step).as_str(),
                    answered.as_str(),
                    expected.as_str()
                );
                return (at + 1, Some(differing));
            }
        }

        let after = engine.read_state(engine.engine().clock().current()).await.unwrap();
        let left = Self::compared(&admission.state_left(&after).unwrap());
        let expected = Self::compared(history.expect().get("state").unwrap());
        if left.as_str() != expected.as_str() {
            let differing = format!(
                "{name} left\n  {}\n  expected {}",
                left.as_str(),
                expected.as_str()
            );
            return (sent.len(), Some(differing));
        }
        (sent.len(), None)
    }

    // A state without the clock, which refused writes move here alone, or the pushes' own bookkeeping.
    fn compared(state: &Json) -> Canonical {
        let sections =
            state.as_object().unwrap().members().iter().filter(|(name, _)| {
                !matches!(&**name, "clock" | "replicas" | "results" | "requests")
            });
        Canonical::new(&Json::Object(Object::new(sections.cloned().collect())))
    }
}

#[tokio::test]
async fn a_page_typed_on_by_three_devices_is_admitted_as_the_reference_admits_it() {
    let histories = Histories::new(1, 200, 100).asked();

    let differed = histories.replay(&InMemory, || (MemoryTables, MemoryTables)).await;

    let expected = Differed {
        sent: histories.count * histories.steps,
        differing: vec![],
    };
    assert_eq!(differed, expected);
}

#[cfg(postgres_tests)]
#[tokio::test]
async fn postgres_admits_a_page_typed_on_by_three_devices_as_the_reference_does() {
    let histories = Histories::new(1_001, 20, 100);

    let differed = crate::postgres::with_postgres("histories", async |stores| {
        histories.replay(stores, crate::postgres::tables).await
    })
    .await;

    let expected = Differed {
        sent: histories.count * histories.steps,
        differing: vec![],
    };
    assert_eq!(differed, expected);
}
