use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use device_coach::product::{Abilities, RoundMark, TurnRecords};
use device_kit::store::DataPlace;
use device_roadmap::coach::roadmap_turn::TurnSubject;

use crate::phone::{Folder, Phone, WoundClock, call, call_id, told, words};

#[test]
#[ignore = "its disk fails: the test below runs it, in a process of its own"]
fn a_turn_whose_write_is_not_synced() {
    let root = PathBuf::from(env::var("ROADMAP_FAILING_STORE").unwrap());
    let phone = Phone::new(&root);
    phone.make();
    phone.ask("Big task?");

    let clock = WoundClock::new(10_000);
    let chat = Phone::chat();
    let mut turn = phone.turn(&clock, TurnSubject::Draft { chat, thread: None });
    turn.open().unwrap();
    turn.keep_round(&RoundMark::new(call_id("A"), 0), &words("")).unwrap();

    // The disk fails the next sync of the log where a file of this name lies beside it, as `failing_calls.c` has it.
    let store = DataPlace::new(&root, &root).store("roadmap");
    let failing = store.with_extension("db-wal.no-next-sync");
    clock.meddle(0, Box::new(move || drop(File::create(failing).unwrap())));
    let small = call(
        "create_node",
        r#"{"treeId":"TREE","label":"Small task","prerequisites":["first"]}"#,
    );
    let ran = told(turn.run(&small, &call_id("A")));

    assert!(ran.starts_with(r#"{"nodeId":"#), "{ran}");
    assert!(!store.with_extension("db-wal.no-next-sync").exists());
    assert_eq!(turn.take_faults(), []);
    assert_eq!(phone.held().labelled("Small task"), 1);
}

#[test]
fn a_write_whose_end_is_not_known_is_asked_again_and_stands_once() {
    let root = Folder::new("unsettled");
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../sync/crates/replica_sqlite/src/failing_calls.c");
    let calls = root.path().join("failing_calls");
    let mut build = Command::new("cc");
    build.args(["-shared", "-fPIC", "-o"]).arg(&calls).arg(source);
    assert!(build.status().unwrap().success());

    let stands_before = match cfg!(target_os = "macos") {
        true => "DYLD_INSERT_LIBRARIES",
        false => "LD_PRELOAD",
    };
    let store = root.path().join("store");
    fs::create_dir_all(&store).unwrap();
    let ran = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "unsettled::a_turn_whose_write_is_not_synced",
            "--ignored",
        ])
        .env("ROADMAP_FAILING_STORE", &store)
        .env(stands_before, &calls)
        .output()
        .unwrap();

    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(said.contains("1 passed"), "{said}");
}
