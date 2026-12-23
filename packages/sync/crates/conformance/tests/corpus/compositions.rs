use std::fs;
use std::path::PathBuf;

use sync_core::composition::Composition;
use sync_core::declarations::registry::Registry;
use sync_core::errors::CompositionError;
use sync_core::json::Json;
use sync_core::limits::{ByteCount, HELLO_RESPONSE_MAX_BYTES};
use sync_probe::binding::ProbeBinding;
use sync_server::hello::HelloAnswer;

#[test]
fn every_composition_in_the_repository_loads_the_registries_its_manifest_lists() {
    let root = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../api-contract"
    ));
    let mut directories = vec![root.join("sync")];
    for entry in fs::read_dir(&root).unwrap() {
        directories.push(entry.unwrap().path().join("sync"));
    }
    let directories: Vec<PathBuf> = directories
        .into_iter()
        .filter(|directory| directory.join("composition.json").is_file())
        .collect();

    let outcomes: Vec<(String, Result<Vec<String>, CompositionError>)> = directories
        .iter()
        .map(|directory| {
            let loaded = Composition::load(directory);
            let members = loaded.map(|composition| {
                composition.members().iter().map(|member| member.to_string()).collect()
            });
            (directory.display().to_string(), members)
        })
        .collect();
    let listed: Vec<(String, Result<Vec<String>, CompositionError>)> = directories
        .iter()
        .map(|directory| {
            let manifest =
                Json::parse(&fs::read(directory.join("composition.json")).unwrap()).unwrap();
            let files = manifest.get("registries").and_then(Json::as_array).unwrap();
            let files = files.iter().map(|file| file.as_str().unwrap().to_string()).collect();
            (directory.display().to_string(), Ok(files))
        })
        .collect();

    assert_eq!(directories.first(), Some(&root.join("sync")));
    assert_eq!(outcomes, listed);
}

#[test]
fn the_widest_hello_of_every_registry_the_repository_serves_is_a_few_hundred_bytes() {
    let root = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../api-contract"
    ));
    let windmill = Composition::load(&root.join("sync")).unwrap();
    let roadmap = Composition::load(&root.join("roadmap/sync")).unwrap();
    let gym = Composition::load(&root.join("gym/sync")).unwrap();
    let journal = Composition::load(&root.join("journal/sync")).unwrap();
    let probe = Registry::load(&Json::parse(ProbeBinding::REGISTRY).unwrap()).unwrap();

    let registries = [
        windmill.registry(),
        roadmap.registry(),
        gym.registry(),
        journal.registry(),
        &probe,
    ];
    let widest: Vec<(&str, ByteCount)> =
        registries.map(|registry| (registry.name(), HelloAnswer::widest(registry).bytes())).into();

    let measured = [
        ("windmill", 415),
        ("roadmap", 276),
        ("gym", 333),
        ("journal", 345),
        ("probe", 315),
    ]
    .map(|(name, bytes)| (name, ByteCount::new(bytes)));
    assert_eq!(widest, measured);
    assert!(widest.iter().all(|(_, bytes)| *bytes <= HELLO_RESPONSE_MAX_BYTES));
}
