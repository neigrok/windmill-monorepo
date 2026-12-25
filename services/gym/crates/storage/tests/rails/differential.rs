use std::process::Command;
use std::sync::Arc;

use binding::audit::LogAudit;
use binding::binding::GymTables;
use binding::log_tables::{SetTable, WorkoutTable};
use binding::receipts::ReceiptTable;
use binding::share_tables::LogShareTable;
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
use crate::section::GymSection;
use crate::support::GymAdmission;

// How many writes a run sent, and where the engine parted from the reference or its log from its rows.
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
            first: asked("GYM_FUZZ_SEED").unwrap_or(self.first),
            count: asked("GYM_FUZZ_HISTORIES").map_or(self.count, |count: u64| count as usize),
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

    // Every history over a store of its own, its log audited at the end.
    async fn replay<C, W, S, R, G, F>(&self, stores: &C, tables: F, log: (W, S)) -> Differed
    where
        C: CorpusStore<GymSection>,
        F: Fn() -> GymTables<W, S, R, G>,
        W: WorkoutTable<<C::Store as Store>::ProductStorage>
            + WorkoutTable<<C::Store as Store>::Read>,
        S: SetTable<<C::Store as Store>::ProductStorage> + SetTable<<C::Store as Store>::Read>,
        R: ReceiptTable<<C::Store as Store>::ProductStorage>,
        G: LogShareTable<<C::Store as Store>::ProductStorage>,
    {
        println!(
            "seeds {}..{}, {} writes each",
            self.first,
            self.first + self.count as u64,
            self.steps
        );
        let declarations = Arc::clone(GymSection::binding().declarations());
        let audit = LogAudit::new(declarations, log.0, log.1);

        let mut differed = Differed {
            sent: 0,
            differing: Vec::new(),
        };
        for batch in (0..self.count).step_by(Self::BATCH) {
            let count = Self::BATCH.min(self.count - batch);
            let file = Self::drawn(self.first + batch as u64, count, self.steps);
            for history in file.vectors().unwrap() {
                let (sent, differing) = Self::replay_one(history, stores, &tables, &audit).await;
                differed.sent += sent;
                differed.differing.extend(differing);
            }
        }
        differed
    }

    // One history up to its first answer the reference did not give, then its state and its log.
    async fn replay_one<C, W, S, R, G, F>(
        history: &Vector,
        stores: &C,
        tables: &F,
        audit: &LogAudit<W, S>,
    ) -> (usize, Option<String>)
    where
        C: CorpusStore<GymSection>,
        F: Fn() -> GymTables<W, S, R, G>,
        W: WorkoutTable<<C::Store as Store>::ProductStorage>
            + WorkoutTable<<C::Store as Store>::Read>,
        S: SetTable<<C::Store as Store>::ProductStorage> + SetTable<<C::Store as Store>::Read>,
        R: ReceiptTable<<C::Store as Store>::ProductStorage>,
        G: LogShareTable<<C::Store as Store>::ProductStorage>,
    {
        let name = history.name().as_str();
        let state = history.input().get("state").unwrap();
        let sent = history.input().get("sent").and_then(Json::as_array).unwrap();
        let seeds = state.get("product").and_then(|product| product.get("seeds")).unwrap();

        let admission = GymAdmission::new(seeds, tables);
        let binding = admission.binding().unwrap();
        let began = EpochMs::new(1).unwrap();
        let engine = CorpusEngine::new(stores, state, binding, began).await.unwrap();

        for (at, step) in sent.iter().enumerate() {
            let origin = step.get("origin").unwrap();
            let account = origin.get("account").and_then(Json::as_str).unwrap();
            let account = AccountId::new(account).unwrap();
            let origin = match origin.get("replica").and_then(Json::as_str) {
                Some(replica) => Origin::Replica {
                    replica: ReplicaId::new(replica).unwrap(),
                    n: IntentNumber::parse(origin.get("n").unwrap()).unwrap(),
                },
                None => Origin::Server { request: None },
            };
            let intent = step.get("intent").unwrap();

            engine.wall().set(EpochMs::parse(step.get("serverNow").unwrap()).unwrap());
            let sent = SentIntent::new(&account, &origin, intent);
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
        let expected = history.expect().get("state").unwrap();
        let expected = Self::compared(&GymAdmission::<F>::digested(expected));
        if left.as_str() != expected.as_str() {
            let differing = format!(
                "{name} left\n  {}\n  expected {}",
                left.as_str(),
                expected.as_str()
            );
            return (sent.len(), Some(differing));
        }

        for account in ["A", "B"] {
            let account = AccountId::new(account).unwrap();
            let mut read = engine.engine().store().store().read().await.unwrap();
            let findings = audit.run(&account, &mut read).await.unwrap();
            if !findings.is_empty() {
                return (sent.len(), Some(format!("{name}: {findings:?}")));
            }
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
async fn histories_are_admitted_as_the_reference_admits_them() {
    let histories = Histories::new(1, 200, 100).asked();

    let tables = || GymTables::new(MemoryTables, MemoryTables, MemoryTables, MemoryTables);
    let differed = histories.replay(&InMemory, tables, (MemoryTables, MemoryTables)).await;

    let expected = Differed {
        sent: histories.count * histories.steps,
        differing: vec![],
    };
    assert_eq!(differed, expected);
}

#[cfg(postgres_tests)]
#[tokio::test]
async fn postgres_admits_histories_as_the_reference_does() {
    let histories = Histories::new(1_001, 20, 100);

    let differed = crate::postgres::with_postgres("histories", async |stores| {
        let log = (
            storage::workouts::PgWorkouts::new(),
            storage::sets::PgSets::new(),
        );
        histories.replay(stores, crate::postgres::tables, log).await
    })
    .await;

    let expected = Differed {
        sent: histories.count * histories.steps,
        differing: vec![],
    };
    assert_eq!(differed, expected);
}
