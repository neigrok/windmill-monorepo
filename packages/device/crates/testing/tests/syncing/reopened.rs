use std::fs::File;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::{env, fs};

use device_kit::errors::StoreError;
use device_kit::store::DataPlace;
use device_kit::syncing::orders::{AskId, Heard, Question};
use device_testing::line::Fate;
use device_testing::service::{self, Service};
use sync_core::codes::ErrorCode;

use crate::pages::{Folder, Person};

// The disk fails the next sync of a store's log where a file of this name lies beside it, as the calls of `failing_calls.c` have it.
pub fn fail_next_sync(folder: &Folder, product: &str) {
    let place = DataPlace::new(folder.path(), folder.path());
    File::create(place.store(product).with_extension("db-wal.no-next-sync")).unwrap();
}

// The service asked for no push for a while, and only the store remembers that. Nobody writes another page meanwhile, which would ask again.
#[test]
fn a_page_that_the_service_would_not_take_yet_goes_on_from_a_phone_that_was_started_again() {
    let folder = Folder::new("started_again");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);

    let refused = Fate::Refused(ErrorCode::Unavailable);
    phone.line().lay_down(&[refused]);
    phone.writes_page("2026-01-01");
    phone.run(100);
    drop(phone);
    assert_eq!(service.records(), [""; 0]);

    let mut phone = folder.phone(&service);
    phone.step();
    phone.run(60_000);
    assert_eq!(
        service.records(),
        [r#"acct:John Doe/journal page "2026-01-01""#]
    );
}

// The turn that takes a page in fails as it commits, in the step that closed the socket. The store that is opened again knows of no socket, and none is left open.
#[test]
#[ignore = "its disk fails: the test below runs it, in a process of its own"]
fn a_phone_whose_disk_fails_as_its_socket_closes() {
    let folder = Folder::new("reopened_without_socket");
    let other_folder = Folder::new("reopened_without_socket_other");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);
    let [socket] = phone.line().open_sockets()[..] else {
        panic!("one is open");
    };
    let bytes = b"Dear diary".to_vec();
    phone.hear(Heard::LiveMessage { socket, bytes });
    assert_eq!(phone.take_failures(), [StoreError::LiveMessage]);
    phone.run(1_500);
    let mut other = other_folder.phone(&service);
    other.signs_in("John Doe");
    other.writes_page("2026-01-01");
    other.run(1_000);

    phone.line().mute_sockets();
    phone.hear(Heard::InFront);
    phone.receive_next();
    fail_next_sync(&folder, "journal");
    phone.store().hear(Heard::NetworkGone);
    phone.step();
    assert_eq!(phone.take_failures().len(), 1);

    phone.hear(Heard::NetworkBack);
    phone.run(1_000);
    assert_eq!(phone.days(), ["2026-01-01"]);
    assert_eq!(phone.line().open_sockets().len(), 1);

    // It still knows what was told of already.
    let [socket] = phone.line().open_sockets()[..] else {
        panic!("one is open");
    };
    let bytes = b"Dear diary".to_vec();
    phone.hear(Heard::LiveMessage { socket, bytes });
    assert!(!phone.line().open_sockets().contains(&socket));
    assert_eq!(phone.take_failures(), []);
}

// The hello is out as a commit fails. The store that is opened again knows nothing of it, and asks anew.
#[test]
#[ignore = "its disk fails: the test below runs it, in a process of its own"]
fn a_phone_whose_disk_fails_while_a_request_is_out() {
    let folder = Folder::new("reopened");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);

    phone.line().lay_down(&[Fate::Late(5_000), Fate::Late(10_000), Fate::Answered]);
    phone.writes_page("2026-01-01");
    phone.signs_in("John Doe");
    phone.writes_held_page("2026-01-02");
    fail_next_sync(&folder, "journal");
    phone.hear(Heard::Behind);
    assert_eq!(phone.take_failures().len(), 1);
    phone.hear(Heard::Woke);
    assert_eq!(phone.given_up(), [AskId::new(1)]);

    // The answer to the hello that was given up comes while the next request is out, and ends nothing.
    phone.run(9_999);
    assert_eq!(phone.line().sent().len(), 2);
    phone.run(10_000);
    assert_eq!(phone.take_failures(), []);
    assert_eq!(
        service.records(),
        [
            r#"acct:John Doe/journal page "2026-01-01""#,
            r#"acct:John Doe/journal page "2026-01-02""#,
        ]
    );

    // It is behind still: no timer runs for a request that is to be made.
    phone.line().lay_down(&[Fate::Lost]);
    phone.writes_page("2026-01-03");
    phone.run(1_000);
    assert_eq!(phone.waits(), None);

    // In front it pulls again, and the disk fails once more while that is out.
    phone.line().lay_down_for_pulls(&[Fate::Silent]);
    phone.hear(Heard::InFront);
    phone.run(1_000);
    let sent = phone.line().sent().iter();
    let mut pulls = sent.filter(|request| matches!(request.question(), Question::Pull(_)));
    let pull = pulls.next_back().unwrap().ask();
    phone.writes_held_page("2026-01-04");
    fail_next_sync(&folder, "journal");
    phone.hear(Heard::Behind);
    assert_eq!(phone.take_failures().len(), 1);
    phone.hear(Heard::Woke);
    assert!(phone.given_up().contains(&pull));
}

#[test]
fn a_store_that_was_opened_again_waits_for_nothing_of_the_one_before_and_follows_what_it_did() {
    let folder = Folder::new("failing_calls");
    fs::create_dir_all(folder.path()).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../sync/crates/replica_sqlite/src/failing_calls.c");
    let calls = folder.path().join("failing_calls");
    let mut build = Command::new("cc");
    build.args(["-shared", "-fPIC", "-o"]).arg(&calls).arg(source);
    assert!(build.status().unwrap().success());

    let stands_before = match cfg!(target_os = "macos") {
        true => "DYLD_INSERT_LIBRARIES",
        false => "LD_PRELOAD",
    };
    for failing in [
        "reopened::a_phone_whose_disk_fails_while_a_request_is_out",
        "reopened::a_phone_whose_disk_fails_as_its_socket_closes",
        "following::a_reader_whose_disk_fails_while_a_shared_roadmap_is_open",
    ] {
        let ended = Command::new(env::current_exe().unwrap())
            .args(["--exact", failing, "--ignored", "--nocapture"])
            .env(stands_before, &calls)
            .output()
            .unwrap();

        let said = [ended.stdout, ended.stderr].concat();
        let said = String::from_utf8_lossy(&said);
        assert!(said.contains("1 passed; 0 failed"), "{said}");
    }
}
