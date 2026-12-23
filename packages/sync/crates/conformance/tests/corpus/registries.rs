use std::fs;
use std::path::Path;

use sync_conformance::probe::{CONTRACT, load_registry};
use sync_core::declarations::registry::Registry;
use sync_core::limits::{ByteCount, HELLO_RESPONSE_MAX_BYTES};
use sync_server::hello::HelloAnswer;

#[test]
fn every_registry_of_the_contract_loads_under_its_files_name_and_its_widest_hello_is_a_few_hundred_bytes()
 {
    let mut files = vec![];
    for product in fs::read_dir(CONTRACT).unwrap() {
        let Ok(directory) = fs::read_dir(product.unwrap().path().join("sync")) else {
            continue;
        };
        files.extend(directory.map(|file| file.unwrap().path()));
    }
    files.extend(
        fs::read_dir(Path::new(CONTRACT).join("sync")).unwrap().map(|file| file.unwrap().path()),
    );
    files.retain(|file| file.to_string_lossy().ends_with(".registry.json"));
    files.sort();

    let named: Vec<String> = files
        .iter()
        .map(|file| file.file_name().unwrap().to_string_lossy().replace(".registry.json", ""))
        .collect();
    let registries: Vec<Registry> = files.iter().map(|file| load_registry(file).unwrap()).collect();
    let widest: Vec<(&str, ByteCount)> = registries
        .iter()
        .map(|registry| (registry.name(), HelloAnswer::widest(registry).bytes()))
        .collect();

    assert_eq!(named, ["gym", "journal", "roadmap", "probe"]);
    let measured = [
        ("gym", 333),
        ("journal", 345),
        ("roadmap", 276),
        ("probe", 337),
    ]
    .map(|(name, bytes)| (name, ByteCount::new(bytes)));
    assert_eq!(widest, measured);
    assert!(widest.iter().all(|(_, bytes)| *bytes <= HELLO_RESPONSE_MAX_BYTES));
}
