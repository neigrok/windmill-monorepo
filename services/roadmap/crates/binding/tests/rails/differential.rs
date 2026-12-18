use std::collections::BTreeMap;
use std::process::Command;

use sync_conformance::corpus::{CorpusFile, Document};
use sync_conformance::names::CorpusPath;
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_core::json::Json;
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
async fn differ<C: CorpusStore<KeptSection>>(
    stores: &C,
    seed: u64,
    count: usize,
    listed: &BTreeMap<String, Vec<Json>>,
) -> Differed {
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
    let differing = claim(&file, &admitted, listed, stores).await;

    Differed {
        admitted: admitted.len(),
        thrown: thrown.iter().map(|vector| vector.name().as_str().to_owned()).collect(),
        differing,
    }
}

// The cases of seeds 1, 2 and 3, 300 each; each listed undoCreateSubtree declares an absent subtree by id.
async fn differ_seeds<C: CorpusStore<KeptSection>>(stores: &C) -> Vec<Differed> {
    let absent_subtree =
        r#"{"beforeSeq":null,"rows":[],"scope":"tree/t_00000000000000a1","seq":null}"#;
    let absent_subtree = vec![Json::parse(absent_subtree.as_bytes()).unwrap()];
    let listed = [
        (
            1,
            vec![
                "1/255 «a step deleted under a private root changes no reach»: in tree/t_0000000000000001; the intent of «undoCreateSubtree while the step that owns the subtree points at it too skips scope-changed: its pointer would be read once its branch clears»",
            ],
        ),
        (
            2,
            vec![
                "2/16 «undoCreateRoadmap while a step of another roadmap points at it skips scope-changed and deletes no step»: the intent of «undoCreateSubtree while the connection and the subtree are unchanged kills the subtree and clears the step's branch together»; at 1; at 2500",
                "2/114 «the server's door deleting a subtree kills the conversations about it and every subtree under it, and none about the root»: the intent of «undoCreateSubtree after a step was added in the subtree skips scope-changed»",
            ],
        ),
        (
            3,
            vec![
                "3/137 «an Undo restoring the earlier visibility writes the branch's reach back»: roadmap.restoreTree tree \"t_0000000000000001\"; the intent of «undoCreateSubtree while the connection and the subtree are unchanged kills the subtree and clears the step's branch together»; roadmap.undoCreateSubtree input.tree \"t_0000000000000001\"",
                "3/255 «the server's door deleting a subtree kills the conversations about it and every subtree under it, and none about the root»: the intent of «undoCreateSubtree after the owner marked the subtree skips scope-changed»",
            ],
        ),
    ];

    let mut differed = Vec::new();
    for (seed, names) in listed {
        let listed = names.into_iter().map(|name| (name.to_owned(), absent_subtree.clone()));
        differed.push(differ(stores, seed, 300, &listed.collect()).await);
    }
    differed
}

#[tokio::test]
async fn the_engine_admits_what_the_reference_admits_but_for_the_listed_receipts() {
    let differed = differ_seeds(&InMemory).await;

    assert_eq!(
        differed,
        [
            Differed {
                admitted: 300,
                thrown: vec![],
                differing: vec![],
            },
            Differed {
                admitted: 300,
                thrown: vec![],
                differing: vec![],
            },
            Differed {
                admitted: 300,
                thrown: vec![],
                differing: vec![],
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
