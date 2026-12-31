use std::rc::Rc;

use device_app::report::{CallName, Cause, Report};
use device_app::turn::Lane;
use device_kit::errors::WriteEnd;
use device_kit::store::DataPlace;
use device_kit::syncing::orders::Heard;
use device_testing::line::Fate;
use device_testing::phone::Phone;
use device_testing::service::{self, Service};
use rusqlite::Connection;
use sync_core::id::AccountId;
use sync_replica::decisions::lifecycle::sign_out::SignOutChoice;
use sync_replica::outcome::Telemetry;
use sync_replica::store::key::Table;
use sync_replica_sqlite::asked::AskedRequest;

use crate::pages::{Folder, Person};
use crate::pulling::written_elsewhere;
use crate::whole_phone::{Services, WholePhone};

// Each body the store keeps of a table is torn, beside whoever has it open, and says no more what it was.
pub fn tear(folder: &Folder, product: &str, table: Table) {
    let place = DataPlace::new(folder.path(), folder.path());
    let store = Connection::open(place.store(product)).unwrap();
    let tears =
        "UPDATE body SET value = CAST('Dear diary' AS BLOB) WHERE place >= ?1 AND place < ?2";
    let number = table.number();

    let torn = store.execute(tears, ([number], [number + 1])).unwrap();
    assert!(torn > 0, "the store keeps no {}", table.name());
}

// What the store keeps of a table, each body under its place.
pub fn bodies(store: &Connection, table: Table) -> Vec<(Vec<u8>, Vec<u8>)> {
    let kept = "SELECT place, value FROM body WHERE place >= ?1 AND place < ?2 ORDER BY place";
    let number = table.number();

    let mut kept = store.prepare(kept).unwrap();
    let kept = kept.query_map(([number], [number + 1]), |row| {
        Ok((row.get(0)?, row.get(1)?))
    });
    kept.unwrap().collect::<Result<_, _>>().unwrap()
}

// It holds a year of pages that it pulled, and one that it could not send.
fn phone_with_unsent_page(folder: &Folder, service: &Rc<dyn Service>) -> Phone {
    let mut phone = folder.phone(service);
    phone.signs_in("John Doe");
    phone.run(10_000);

    phone.line().lay_down(&[Fate::Lost]);
    phone.writes_page("2026-01-01");
    // A wait is drawn at random and may be none at all, so another try may be out by now.
    while phone.is_asking() {
        phone.run(100);
    }
    phone.line().lay_down(&[Fate::Answered]);
    phone
}

#[test]
fn a_store_with_a_torn_table_opens_and_ends_with_every_page_the_unsent_one_too() {
    for table in [Table::ConfirmedRow, Table::CursorRec] {
        let folder = Folder::new(&format!("torn_{}", table.number()));
        let service: Rc<dyn Service> = Rc::from(service::journal());
        let mut days = written_elsewhere(&service);
        drop(phone_with_unsent_page(&folder, &service));
        assert_eq!(service.records().len(), days.len());

        // The room opens at once, with what the service does not hold.
        tear(&folder, "journal", table);
        let mut phone = folder.phone(&service);
        assert_eq!(phone.days(), ["2026-01-01"]);
        assert!(phone.store().has_forgotten());

        phone.step();
        phone.run(60_000);
        days.push(String::from("2026-01-01"));
        assert_eq!(phone.days(), days);
        assert_eq!(service.records().len(), days.len());
        assert!(!phone.store().has_forgotten());
        assert_eq!(phone.take_failures(), []);
        assert_eq!(
            phone.told(),
            [Telemetry::Undecodable {
                table: table.name()
            }]
        );
    }
}

// The turn that reads the answer meets the torn cursor, and is made again once the scope was let go of.
#[test]
fn a_cursor_that_is_torn_while_a_push_and_a_pull_are_out_costs_no_page() {
    let folder = Folder::new("torn_on_the_way");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut days = written_elsewhere(&service);
    let mut phone = phone_with_unsent_page(&folder, &service);

    phone.hear(Heard::InFront);
    assert!(phone.is_asking());
    tear(&folder, "journal", Table::CursorRec);
    phone.run(1_000);

    days.push(String::from("2026-01-01"));
    assert_eq!(phone.days(), days);
    assert_eq!(service.records().len(), days.len());
    assert_eq!(phone.take_failures(), []);
    let table = Table::CursorRec.name();
    assert_eq!(phone.told(), [Telemetry::Undecodable { table }]);
}

// Nothing is to be sent, so the answer to the pull is what meets it. It did not fail, and is not waited for.
#[test]
fn a_cursor_that_is_torn_while_a_pull_alone_is_out_is_no_failure() {
    let folder = Folder::new("torn_under_a_pull");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let days = written_elsewhere(&service);
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(10_000);

    phone.hear(Heard::InFront);
    assert!(phone.is_asking());
    tear(&folder, "journal", Table::CursorRec);
    phone.run(1_000);

    assert_eq!(phone.days(), days);
    assert_eq!(phone.take_failures(), []);
    let table = Table::CursorRec.name();
    assert_eq!(phone.told(), [Telemetry::Undecodable { table }]);
}

// The step that gave a request up goes on to meet the torn cursor, and still says that nobody waits for that request.
#[test]
fn a_step_that_forgets_leaves_out_nothing_of_what_it_ordered() {
    let folder = Folder::new("forgets_no_order");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(10_000);

    phone.line().lay_down_for_pulls(&[Fate::Silent, Fate::Answered]);
    phone.hear(Heard::InFront);
    let pull = phone.line().sent().last().unwrap().ask();
    tear(&folder, "journal", Table::CursorRec);
    let again = || AskedRequest::BeginSignIn(AccountId::new("John Doe").unwrap());
    phone.store().change_account(again).unwrap();
    phone.step();

    assert_eq!(phone.given_up(), [pull]);
    let table = Table::CursorRec.name();
    assert_eq!(phone.told(), [Telemetry::Undecodable { table }]);
}

// The write itself meets the torn row, before any reading does. It is made again, and its answer is that of the round that was written.
#[test]
fn a_page_that_is_written_over_a_torn_one_is_kept_and_sent() {
    let folder = Folder::new("written_over");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let days = written_elsewhere(&service);
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(10_000);

    tear(&folder, "journal", Table::ConfirmedRow);
    assert_eq!(phone.tries_page("2025-01-01").unwrap(), 2);
    assert!(phone.store().has_forgotten());
    assert_eq!(phone.days(), ["2025-01-01"]);

    phone.step();
    phone.run(60_000);
    assert_eq!(phone.days(), days);
    assert_eq!(phone.requests().last().unwrap(), "/v1/sync/push John Doe 1");
    assert_eq!(phone.take_failures(), []);
}

// Whoever leaves takes the page that was not sent along in the replica they left, and finds it there as they come back.
#[test]
fn a_person_whose_store_is_torn_can_sign_out_and_comes_back_to_every_page() {
    let folder = Folder::new("torn_and_left");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut days = written_elsewhere(&service);
    let mut phone = phone_with_unsent_page(&folder, &service);

    tear(&folder, "journal", Table::CursorRec);
    let sign_out = || AskedRequest::SignOut {
        choice: Some(SignOutChoice::Keep),
        cleanup: None,
    };
    phone.store().change_account(sign_out).unwrap();
    phone.step();
    assert!(!phone.is_signed_in());
    assert_eq!(phone.days(), [""; 0]);

    phone.signs_in("John Doe");
    phone.run(10_000);
    days.push(String::from("2026-01-01"));
    assert_eq!(phone.days(), days);
    assert_eq!(service.records().len(), days.len());
    assert_eq!(phone.take_failures(), []);
}

// The word a report names a table by is ours: nothing of the torn body, and nothing of whose it was, goes with it.
#[test]
fn a_person_who_only_looks_has_the_torn_room_filled_again_and_one_report_names_the_table() {
    // A room that keeps what it drew reads of its scope the cursor alone when it is looked at again.
    let torn = [
        (
            Lane::Journal,
            "journal.sync",
            Table::CursorRec,
            "sync.undecodable.cursor_rec",
        ),
        (
            Lane::Gym,
            "gym.sync",
            Table::CursorRec,
            "sync.undecodable.cursor_rec",
        ),
        (
            Lane::Roadmap,
            "roadmap.sync",
            Table::ConfirmedRow,
            "sync.undecodable.confirmed_row",
        ),
    ];
    for (lane, call, table, word) in torn {
        let services = Services::new();
        let folder = Folder::new(&format!("only_looks_{}", lane.product()));
        let mut phone = WholePhone::signed_in(&folder, &services);
        phone.comes_to_the_front();
        phone.writes_page("2026-01-01");
        phone.makes_routine("Big day");
        phone.plants_roadmap("# Big roadmap\n\n- Big task\n");
        let shown = phone.shown();
        phone.comes_to_the_front();

        tear(&folder, lane.product(), table);
        phone.looks_around();
        assert_eq!(phone.shown(), shown);
        assert_eq!(
            phone.take_reports(),
            [Report::new(CallName::new(call), Cause::word(word))]
        );
    }
}

// An act that wrote nothing has no step of its own to follow it, and what it forgot is to be asked for all the same.
#[test]
fn an_act_that_is_refused_over_a_torn_table_has_the_room_filled_again() {
    let services = Services::new();
    let folder = Folder::new("refused_over_torn");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");
    phone.comes_to_the_front();
    let shown = phone.shown();

    let gym = phone.gym();
    tear(&folder, "gym", Table::ConfirmedRow);
    phone.is_refused_a_routine(&gym);
    assert_eq!(phone.shown(), shown);
    let forgot = Cause::word("sync.undecodable.confirmed_row");
    assert_eq!(
        phone.take_reports(),
        [Report::new(CallName::new("gym.sync"), forgot)]
    );
}

// What was made is written whole or the person is told, whatever the disk does to the forgetting: it is tried once a call.
#[test]
fn a_write_over_a_torn_table_that_is_not_let_go_of_is_refused_and_saved_once_the_disk_is_well() {
    for (disk, met) in [
        ("ABORT, 'ill'", "store.failed"),
        ("IGNORE", "store.undecodable"),
    ] {
        let folder = Folder::new("not_let_go");
        let service: Rc<dyn Service> = Rc::from(service::journal());
        let mut days = written_elsewhere(&service);
        let mut phone = phone_with_unsent_page(&folder, &service);

        tear(&folder, "journal", Table::ConfirmedRow);
        let place = DataPlace::new(folder.path(), folder.path());
        let store = Connection::open(place.store("journal")).unwrap();
        let ill =
            format!("CREATE TRIGGER ill BEFORE DELETE ON body BEGIN SELECT RAISE({disk}); END");
        store.execute_batch(&ill).unwrap();
        let refused = phone.tries_page("2025-01-01").unwrap_err();
        assert_eq!(refused.told().0, met);
        assert_eq!(refused.write_end(), WriteEnd::NotWritten);

        store.execute_batch("DROP TRIGGER ill").unwrap();
        phone.saves_page("2025-01-01");
        assert_eq!(phone.days(), ["2025-01-01", "2026-01-01"]);

        phone.step();
        phone.run(60_000);
        days.push(String::from("2026-01-01"));
        assert_eq!(phone.days(), days);
        assert_eq!(service.records().len(), days.len());
    }
}
