use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use binding::binding::JournalBinding;
use binding::echo_tables::{EchoPageTable, SpanTable};
use sync_conformance::corpus::{Corpus, CorpusFile, Vector};
use sync_conformance::families::admit::{AdmitVector, admitted};
use sync_conformance::families::sent::SentRequest;
use sync_conformance::names::CorpusPath;
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ProductName, RecordId, RecordKey};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::seq::Seq;
use sync_memory::state::ServerState;
use sync_server::actions::hello::Hello;
use sync_server::envelope::Received;
use sync_server::ports::store::{
    Batch, Revision, RevisionKey, RowAddress, ScopeHead, Store, TextField, WriteTransaction,
};

use crate::memory_tables::MemoryTables;
use crate::section::JournalSection;
use crate::support::JournalAdmission;

fn corpus(name: &'static str) -> CorpusFile {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/api-contract/journal/sync/corpus"
    );
    Corpus::new(PathBuf::from(root)).read(&CorpusPath::new(name)).unwrap()
}

// How many vectors were asked, and those answered otherwise, each with both answers.
#[derive(Debug, Default, PartialEq)]
struct Asked {
    count: usize,
    differing: Vec<String>,
}

impl Asked {
    fn add(&mut self, vector: &Vector, answered: &Json) {
        let answered = Canonical::new(answered);
        let expected = Canonical::new(vector.expect());

        self.count += 1;
        if answered.as_str() != expected.as_str() {
            self.differing.push(format!(
                "{}\n  answered {}\n  expected {}",
                vector.name().as_str(),
                answered.as_str(),
                expected.as_str()
            ));
        }
    }
}

async fn admissions<C, P, S, F>(stores: &C, tables: F) -> Asked
where
    C: CorpusStore<JournalSection>,
    F: Fn() -> (P, S),
    P: EchoPageTable<<C::Store as Store>::ProductStorage>,
    S: SpanTable<<C::Store as Store>::ProductStorage>,
{
    let file = corpus("admit.json");
    let admission = JournalAdmission::new(tables);

    let mut asked = Asked::default();
    for vector in file.vectors().unwrap() {
        let admit = AdmitVector::new(&file, vector).unwrap();
        let answered = admitted(&admission, &admit, vector, stores).await;
        asked.add(vector, &answered);
    }
    asked
}

async fn hellos<C: CorpusStore<JournalSection>>(stores: &C) -> Asked {
    let registry = Arc::clone(JournalBinding::new().unwrap().registry());
    let version = registry.version().to_string();

    let mut asked = Asked::default();
    for vector in corpus("hello.json").vectors().unwrap() {
        let state = vector.input().get("state").unwrap();
        let state = ServerState::seeded(state, Arc::clone(&registry)).unwrap();
        let store = stores.seed(state).await.unwrap();

        let sent = SentRequest::new(vector.input()).unwrap();
        let credentials = sent.credentials().unwrap();
        let headers = sent.headers();
        let received = Received::new(Some(sent.schema(&version)), &headers, sent.body());

        let answer = Hello::new(&store, &credentials).run(&received, sent.server_now()).await;
        let response = SentRequest::response(answer).unwrap();
        asked.add(
            vector,
            &ObjectBuilder::new().json("response", response).object(),
        );
    }
    asked
}

// Each case's name, the revisions its save leaves, and those it should: all but the first stood, and the save adds that.
async fn budgets<C: CorpusStore<JournalSection>>(stores: &C) -> Vec<(String, [BTreeSet<u64>; 2])> {
    let registry = Arc::clone(JournalBinding::new().unwrap().registry());
    let john = ScopeHead::product(
        AccountId::new("John Doe").unwrap(),
        ProductName::new("journal").unwrap(),
    );
    let page = registry.type_decl("page").unwrap();
    let body_of = |day: &Json| {
        let key = RecordKey::new(page.id(), RecordId::new(day).unwrap());
        let row = RowAddress::new(john.key().clone(), key);
        TextField::new(row, page.field("body").unwrap().id())
    };
    let count = |held: &Json, name: &str| {
        held.get(name).and_then(Json::as_number).unwrap().safe_count().unwrap()
    };

    let mut kept = Vec::new();
    for vector in corpus("revisions.json").vectors().unwrap() {
        let input = vector.input();
        let held = input.get("revisions").and_then(Json::as_array).unwrap().iter();
        let mut revisions = held.map(|held| {
            let field = body_of(held.get("day").unwrap());
            let key = RevisionKey::new(field, Seq::new(count(held, "rev")).unwrap());
            let words = "x".repeat(count(held, "bytes") as usize);
            Revision::new(
                key,
                &words,
                EpochMs::new(count(held, "archivedAt")).unwrap(),
            )
        });

        let mut saved = Batch::new();
        saved.keep_revision(revisions.next().unwrap());
        let replaced = input.get("replaced").and_then(Json::as_array).unwrap();
        let replaced = replaced.iter().map(body_of).collect();
        let now = EpochMs::new(count(input, "serverNow")).unwrap();
        if let Some(prune) = JournalBinding::revisions_kept().prune(replaced, now) {
            saved.prune_revisions(prune);
        }

        let mut standing = Batch::new();
        standing.put_scope(john.clone());
        for revision in revisions {
            standing.keep_revision(revision);
        }

        let empty = br#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#;
        let empty = ServerState::seeded(&Json::parse(empty).unwrap(), Arc::clone(&registry));
        let empty = empty.unwrap();
        let clock = *empty.clock();
        let store = stores.seed(empty).await.unwrap();
        for batch in [standing, saved] {
            store.maintain().await.unwrap().commit(batch).await.unwrap();
        }

        let left = stores.read_state(&store, clock).await.unwrap().store().snapshot().unwrap();
        let left = left.revisions().all().map(|revision| revision.key().rev().get()).collect();
        let expected = vector.expect().get("kept").and_then(Json::as_array).unwrap().iter();
        let expected = expected.map(|rev| rev.as_number().unwrap().safe_count().unwrap());
        kept.push((
            vector.name().as_str().to_owned(),
            [left, expected.collect()],
        ));
    }
    kept
}

#[tokio::test]
async fn the_corpus_is_answered_whole_on_the_memory_store() {
    let admissions = admissions(&InMemory, || (MemoryTables, MemoryTables)).await;
    let hellos = hellos(&InMemory).await;
    let budgets = budgets(&InMemory).await;

    let all = |count| Asked {
        count,
        differing: vec![],
    };
    assert_eq!([admissions, hellos], [all(30), all(2)]);
    assert_eq!(budgets.len(), 6);
    for (name, [kept, expected]) in budgets {
        assert_eq!(kept, expected, "{name}");
    }
}

#[cfg(postgres_tests)]
#[tokio::test]
async fn the_corpus_is_answered_whole_on_postgres() {
    let answered = crate::postgres::with_postgres("corpus", async |stores| {
        let admissions = admissions(stores, crate::postgres::tables).await;
        (admissions, hellos(stores).await, budgets(stores).await)
    });
    let (admissions, hellos, budgets) = answered.await;

    let all = |count| Asked {
        count,
        differing: vec![],
    };
    assert_eq!([admissions, hellos], [all(30), all(2)]);
    assert_eq!(budgets.len(), 6);
    for (name, [kept, expected]) in budgets {
        assert_eq!(kept, expected, "{name}");
    }
}
