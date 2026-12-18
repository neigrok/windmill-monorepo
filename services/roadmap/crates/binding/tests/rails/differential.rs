use std::process::Command;

use sync_conformance::corpus::{CorpusFile, Document};
use sync_conformance::names::CorpusPath;
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_memory::state::KeptSection;

use crate::support::claim;

// Of the cases the reference drew: how many it admitted, those it threw on, and those the engine answers otherwise.
#[derive(Debug, PartialEq)]
struct Differed {
    admitted: usize,
    thrown: Vec<String>,
    differing: Vec<String>,
}

// `count` cases `fuzz.mjs` draws from `seed`, each expecting the reference's own admission, claimed over the store.
async fn differ<C: CorpusStore<KeptSection>>(stores: &C, seed: u64, count: usize) -> Differed {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/rails/fuzz.mjs");
    let drawn = Command::new("node")
        .arg(script)
        .arg(seed.to_string())
        .arg(count.to_string())
        .output()
        .unwrap();
    assert!(
        drawn.status.success(),
        "{}",
        String::from_utf8_lossy(&drawn.stderr)
    );

    let path = CorpusPath::new(&format!("fuzz-{seed}.json"));
    let file = CorpusFile::new(path.clone(), Document::new(&path, &drawn.stdout).unwrap());
    let vectors = file.vectors().unwrap();

    let (thrown, admitted): (Vec<_>, Vec<_>) =
        vectors.iter().partition(|vector| vector.expect().get("thrown").is_some());
    let differing = claim(&file, &admitted, stores).await;

    Differed {
        admitted: admitted.len(),
        thrown: thrown.iter().map(|vector| vector.name().as_str().to_owned()).collect(),
        differing,
    }
}

// The cases of seeds 1, 2 and 3, 300 each, over the store.
async fn differ_seeds<C: CorpusStore<KeptSection>>(stores: &C) -> Vec<Differed> {
    let mut differed = Vec::new();
    for seed in [1, 2, 3] {
        differed.push(differ(stores, seed, 300).await);
    }
    differed
}

#[tokio::test]
async fn the_engine_admits_what_the_reference_admits_but_for_the_listed_cases() {
    let differed = differ_seeds(&InMemory).await;

    assert_eq!(
        differed,
        [
            Differed {
                admitted: 300,
                thrown: vec![],
                differing: vec![
                    // recolourKind's dead wearers wait for the library's read of a type's rows, dead included.
                    "1/27 «createSubtree under a subtree takes its root and the depth below it»: the intent of «recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none»".to_owned(),
                    // recolourKind's dead wearers, as 1/27.
                    "1/144 «recolourKind to the hue the kind wears writes nothing»: roadmap.recolourKind hue \"plum\"; at 1000000".to_owned(),
                ],
            },
            Differed {
                admitted: 300,
                thrown: vec![],
                differing: vec![
                    // recolourKind's dead wearers, as 1/27.
                    "2/286 «recolourKind to the hue the kind wears writes nothing»: roadmap.recolourKind without hue; roadmap.recolourKind hue \"brick\"".to_owned(),
                ],
            },
            Differed {
                admitted: 300,
                thrown: vec![],
                differing: vec![
                    // recolourKind's dead wearers, as 1/27.
                    "3/79 «recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none»: from the owner".to_owned(),
                ],
            },
        ]
    );
}

#[cfg(postgres_tests)]
#[tokio::test]
async fn postgres_answers_every_case_as_the_memory_store_does() {
    let on_postgres =
        crate::support::with_postgres("differential", async |stores| differ_seeds(stores).await)
            .await;

    let in_memory = differ_seeds(&InMemory).await;
    assert_eq!(on_postgres, in_memory);
}
