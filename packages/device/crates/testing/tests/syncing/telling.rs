use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use device_kit::errors::StoreError;
use device_kit::syncing::orders::{Heard, Question, Request, Socket};
use device_testing::line::{Fate, SocketFate};
use device_testing::phone::Phone;
use device_testing::service::{self, LiveService, Service};
use sync_core::codes::ErrorCode;
use sync_core::id::AccountId;
use sync_replica::decisions::lifecycle::sign_out::SignOutChoice;
use sync_replica_sqlite::asked::AskedRequest;

use crate::pages::{Folder, Person};

// The journal's service of another day, which answers whatever a phone says over a socket with what this build cannot read.
struct NewerService {
    service: Box<dyn Service>,
    unreadable: RefCell<BTreeSet<u64>>,
}

impl NewerService {
    fn new() -> NewerService {
        NewerService {
            service: service::journal(),
            unreadable: RefCell::default(),
        }
    }
}

impl Service for NewerService {
    fn answer(&self, request: &Request, server_now: u64) -> (u16, Vec<u8>) {
        self.service.answer(request, server_now)
    }

    fn live(&self) -> Option<&dyn LiveService> {
        Some(self)
    }

    fn records(&self) -> Vec<String> {
        self.service.records()
    }
}

impl LiveService for NewerService {
    fn open(&self, socket: &Socket, server_now: u64) -> Option<u64> {
        self.service.live().unwrap().open(socket, server_now)
    }

    fn hear(&self, socket: u64, text: &str) {
        self.unreadable.borrow_mut().insert(socket);
        self.service.live().unwrap().hear(socket, text);
    }

    fn says(&self, socket: u64) -> Option<Vec<String>> {
        let mut said = self.service.live().unwrap().says(socket)?;
        if self.unreadable.borrow_mut().remove(&socket) {
            said.push(String::from("Dear diary"));
        }
        Some(said)
    }

    fn hang_up(&self, socket: u64) {
        self.service.live().unwrap().hang_up(socket);
    }

    fn sockets(&self) -> Vec<u64> {
        self.service.live().unwrap().sockets()
    }
}

// Signed in, with what it pulled at first and its socket open.
fn listening(folder: &Folder, service: &Rc<dyn Service>, account: &str) -> Phone {
    let mut phone = folder.phone(service);
    phone.signs_in(account);
    phone.run(1_000);
    assert_eq!(phone.line().open_sockets().len(), 1);
    phone
}

fn opened(said: &[String]) -> usize {
    said.iter().filter(|said| said.starts_with("opens as ")).count()
}

#[test]
fn a_page_of_one_phone_stands_on_the_other_as_it_is_written_and_nothing_is_pulled_for_it() {
    let first_folder = Folder::new("told_first");
    let second_folder = Folder::new("told_second");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut first = listening(&first_folder, &service, "John Doe");
    let mut second = listening(&second_folder, &service, "John Doe");
    let follows = r#"{"op":"sub","scopes":["self/journal"]}"#;
    assert_eq!(first.line().take_said(), ["opens as John Doe", follows]);
    let pulls = first.pulls().len();
    let changes = first.changes();

    second.writes_page("2026-01-01");
    first.run(0);
    assert_eq!(first.days(), ["2026-01-01"]);
    assert_eq!(first.changes(), changes + 1);
    assert_eq!(first.pulls().len(), pulls);
}

// Phones do that all day, so nobody hears of it. What was written meanwhile comes with a pull.
#[test]
fn a_socket_that_breaks_is_opened_again_and_what_it_missed_is_pulled() {
    let first_folder = Folder::new("broken_first");
    let second_folder = Folder::new("broken_second");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut first = listening(&first_folder, &service, "John Doe");
    let mut second = listening(&second_folder, &service, "John Doe");

    first.line().break_sockets();
    second.writes_page("2026-01-01");
    second.run(1_000);
    first.run(1_500);
    second.writes_page("2026-01-02");
    first.run(0);
    assert_eq!(first.days(), ["2026-01-01", "2026-01-02"]);
    assert_eq!(opened(&first.line().take_said()), 2);
    assert_eq!(first.take_failures(), []);
}

// A service tells of what changes from then on, and nobody of what they missed.
#[test]
fn what_was_written_between_the_last_pull_and_the_opening_is_pulled_as_the_socket_opens() {
    let first_folder = Folder::new("missed_first");
    let second_folder = Folder::new("missed_second");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut first = listening(&first_folder, &service, "John Doe");
    let mut second = listening(&second_folder, &service, "John Doe");

    first.line().lay_down_for_sockets(SocketFate::Refused);
    first.line().break_sockets();
    first.run(60_000);
    first.line().take_said();
    while opened(&first.line().take_said()) == 0 {
        first.run(1);
    }

    // The attempt under way is still refused, and pulls as it is. Any after it opens, however soon it comes.
    first.line().lay_down_for_sockets(SocketFate::Opens);
    let pulls = first.pulls().len();
    while first.pulls().len() == pulls {
        first.run(1);
    }
    second.writes_page("2026-01-01");
    second.run(1_000);

    while first.line().open_sockets().is_empty() {
        assert_eq!(first.days(), [""; 0]);
        first.run(100);
    }
    first.run(500);
    assert_eq!(first.days(), ["2026-01-01"]);
    assert_eq!(first.pulls().len(), pulls + 2);
}

#[test]
fn a_socket_that_nobody_answers_is_let_go_of_after_a_minute() {
    let folder = Folder::new("nobody_answers");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.line().lay_down_for_sockets(SocketFate::Silent);
    phone.signs_in("John Doe");

    phone.run(59_000);
    assert_eq!(phone.line().take_said(), ["opens as John Doe"]);
    phone.run(3_000);
    assert_eq!(phone.line().take_said(), ["closes", "opens as John Doe"]);
}

#[test]
fn a_socket_that_says_nothing_is_asked_after_25_seconds_and_let_go_of_10_later() {
    let folder = Folder::new("gone_quiet");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = listening(&folder, &service, "John Doe");
    phone.line().take_said();

    phone.run(30_000);
    assert_eq!(phone.line().take_said(), [r#"{"op":"ping"}"#]);
    phone.line().mute_sockets();
    phone.run(24_000);
    assert_eq!(phone.line().take_said(), [r#"{"op":"ping"}"#]);
    phone.run(8_000);
    assert_eq!(
        phone.line().take_said()[..2],
        ["closes", "opens as John Doe"]
    );
    assert_eq!(phone.take_failures(), []);
}

// What a phone in front pays for being told: a ping every 25 seconds, and a look around every five minutes.
#[test]
fn an_hour_beside_a_quiet_socket_wakes_a_phone_some_five_times_in_two_minutes() {
    let folder = Folder::new("quiet_hour");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = listening(&folder, &service, "John Doe");
    let wakes = phone.wakes();
    let pulls = phone.pulls().len();

    phone.run(3_600_000);
    let in_an_hour = phone.wakes() - wakes;
    assert!((140..=170).contains(&in_an_hour), "{in_an_hour}");
    let looked = phone.pulls().len() - pulls;
    assert!((11..=12).contains(&looked), "{looked}");
    let said = phone.line().take_said();
    assert_eq!(opened(&said), 1);
}

// A wait is drawn below half a minute at most, so a quarter of one on average.
#[test]
fn a_service_that_opens_no_socket_is_tried_some_four_times_a_minute() {
    let folder = Folder::new("no_sockets");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);

    phone.line().lay_down_for_sockets(SocketFate::Refused);
    phone.signs_in("John Doe");
    phone.run(3_600_000);
    let tries = opened(&phone.line().take_said());
    assert!((180..330).contains(&tries), "{tries}");
}

// A session that ended and an app that is too old say so to the pull that follows the first try, and nothing is asked again.
#[test]
fn a_service_that_will_not_speak_to_a_phone_is_tried_once() {
    for code in [ErrorCode::Unauthenticated, ErrorCode::UpgradeRequired] {
        let folder = Folder::new("not_spoken_to");
        let service: Rc<dyn Service> = Rc::from(service::journal());
        let mut phone = listening(&folder, &service, "John Doe");
        phone.line().take_said();

        // The pull is answered before the first try is, which a second may follow at once.
        phone.line().lay_down(&[Fate::Refused(code)]);
        phone.line().lay_down_for_pulls(&[Fate::RefusedLate(code, 50)]);
        phone.line().lay_down_for_sockets(SocketFate::Refused);
        phone.line().break_sockets();
        phone.run(3_600_000);
        assert!(opened(&phone.line().take_said()) <= 1, "{code:?}");
        assert_eq!(phone.waits(), None);
    }
}

// Only one that stayed open for half a minute puts an end to the waits that grew.
#[test]
fn a_socket_that_breaks_soon_waits_longer_each_time_and_one_that_stayed_waits_a_second_at_most() {
    let folder = Folder::new("breaks_soon");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = listening(&folder, &service, "John Doe");

    let mut waited = 0;
    for _ in 0..20 {
        phone.line().break_sockets();
        phone.run(0);
        while phone.line().open_sockets().is_empty() {
            phone.run(500);
            waited += 500;
        }
        phone.run(5_000);
    }
    assert!(waited > 60_000, "{waited}");

    phone.run(30_000);
    phone.line().break_sockets();
    phone.run(1_500);
    assert_eq!(phone.line().open_sockets().len(), 1);
}

// Whoever leaves a tunnel or comes back to the app does not wait for the end of a pause.
#[test]
fn a_network_or_a_person_that_comes_back_has_the_socket_opened_at_once() {
    let folder = Folder::new("comes_back");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.line().lay_down_for_sockets(SocketFate::Refused);
    phone.signs_in("John Doe");
    phone.run(600_000);

    phone.line().lay_down_for_sockets(SocketFate::Opens);
    for (goes, comes) in [
        (Heard::NetworkGone, Heard::NetworkBack),
        (Heard::Behind, Heard::InFront),
    ] {
        phone.hear(goes);
        phone.line().take_said();
        phone.run(60_000);
        assert_eq!(phone.line().take_said(), [""; 0]);
        assert_eq!(phone.line().open_sockets(), []);

        phone.hear(comes);
        phone.run(200);
        assert_eq!(phone.line().open_sockets().len(), 1);
    }
}

// The page is on its way before the socket closes, and what comes for John after he left is nobody's.
#[test]
fn a_socket_goes_with_the_account_it_was_opened_as() {
    let folder = Folder::new("socket_of_john");
    let other_folder = Folder::new("socket_of_john_other");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = listening(&folder, &service, "John Doe");
    let mut other = listening(&other_folder, &service, "John Doe");
    other.writes_page("2026-01-01");
    let late = phone.line().brought();
    assert_eq!(late.len(), 1);

    let sign_out = || AskedRequest::SignOut {
        choice: Some(SignOutChoice::Keep),
        cleanup: None,
    };
    phone.store().change_account(sign_out).unwrap();
    phone.step();
    assert_eq!(phone.line().open_sockets(), []);
    phone.signs_in("Jane Doe");
    phone.run(1_000);
    let before = phone.whole();
    for (socket, text) in late {
        let bytes = text.unwrap().into_bytes();
        phone.hear(Heard::LiveMessage { socket, bytes });
        phone.hear(Heard::LiveEnded(socket));
    }
    assert_eq!(phone.whole(), before);
    assert_eq!(phone.days(), [""; 0]);
    phone.run(35_000);

    let said = phone.line().take_said();
    let sockets = said.iter().filter(|said| !said.starts_with('{'));
    let sockets: Vec<&String> = sockets.collect();
    assert_eq!(
        sockets,
        ["opens as John Doe", "closes", "opens as Jane Doe"]
    );
    assert_eq!(phone.line().open_sockets().len(), 1);
}

// From the count until the end nobody is asked and nobody tells. Whoever stays after all is told of everything again.
#[test]
fn a_message_that_comes_while_an_account_is_leaving_changes_nothing() {
    let folder = Folder::new("leaving_with_socket");
    let other_folder = Folder::new("leaving_with_socket_other");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = listening(&folder, &service, "John Doe");
    let mut other = listening(&other_folder, &service, "John Doe");
    other.writes_page("2026-01-01");
    other.run(1_000);
    let late = phone.line().brought();
    assert_eq!(late.len(), 1);
    phone.line().take_said();
    let before = phone.whole();
    let pulls = phone.pulls().len();

    let (socket, text) = late.into_iter().next().unwrap();
    let message = || Heard::LiveMessage {
        socket,
        bytes: text.clone().unwrap().into_bytes(),
    };
    phone.store().hear(message());
    phone.store().let_ask(false);
    phone.step();
    phone.hear(message());
    phone.run(600_000);
    assert_eq!(phone.whole(), before);
    assert_eq!(phone.line().take_said(), ["closes"]);
    assert_eq!(phone.line().open_sockets(), []);
    assert_eq!(phone.pulls().len(), pulls);

    phone.store().let_ask(true);
    phone.step();
    phone.run(1_000);
    assert_eq!(phone.days(), ["2026-01-01"]);
    assert_eq!(phone.line().open_sockets().len(), 1);
}

#[test]
fn a_credential_that_was_renewed_ends_the_pause_and_the_socket_that_was_open() {
    let folder = Folder::new("socket_renewed");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.line().lay_down_for_sockets(SocketFate::Refused);
    phone.signs_in("John Doe");
    phone.run(600_000);

    phone.line().lay_down_for_sockets(SocketFate::Opens);
    let again = || AskedRequest::BeginSignIn(AccountId::new("John Doe").unwrap());
    phone.store().change_account(again).unwrap();
    phone.step();
    phone.run(200);
    let [first] = phone.line().open_sockets()[..] else {
        panic!("one is open");
    };

    phone.store().change_account(again).unwrap();
    phone.step();
    phone.run(200);
    let [second] = phone.line().open_sockets()[..] else {
        panic!("one is open");
    };
    assert_ne!(first, second);

    // What failed before is of no account to it: the next one waits as after a first that broke.
    phone.line().break_sockets();
    phone.run(1_500);
    assert_eq!(phone.line().open_sockets().len(), 1);
}

// We hear of it by a word, and of nothing that it said.
#[test]
fn a_message_that_nobody_can_read_ends_its_socket_and_is_told_of() {
    let folder = Folder::new("unreadable");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = listening(&folder, &service, "John Doe");
    let before = phone.whole();

    let [socket] = phone.line().open_sockets()[..] else {
        panic!("one is open");
    };
    let bytes = b"Dear diary".to_vec();
    phone.hear(Heard::LiveMessage { socket, bytes });
    // The next one may be open already: its wait is drawn at random and may be none at all.
    assert!(!phone.line().open_sockets().contains(&socket));
    assert_eq!(phone.take_failures(), [StoreError::LiveMessage]);
    assert_eq!(
        StoreError::LiveMessage.told(),
        ("sync.live_unreadable", None)
    );
    assert_eq!(phone.whole(), before);

    phone.run(1_200);
    assert_eq!(phone.line().open_sockets().len(), 1);
}

#[test]
fn a_service_that_says_what_nobody_can_read_for_an_hour_is_told_of_once() {
    let folder = Folder::new("unreadable_for_an_hour");
    let service: Rc<dyn Service> = Rc::new(NewerService::new());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(3_600_000);

    let tries = opened(&phone.line().take_said());
    assert!(tries > 100, "{tries}");
    assert_eq!(phone.take_failures(), [StoreError::LiveMessage]);

    phone.writes_page("2026-01-01");
    phone.run(1_000);
    assert_eq!(service.records().len(), 1);
}

#[test]
fn more_than_a_store_may_hold_ends_the_socket_and_is_pulled() {
    let one = br#"{"op":"unknown"}"#.to_vec();
    let floods = [
        vec![one; 257],
        vec![vec![b' '; 131_073]],
        vec![vec![b' '; 131_072]; 9],
    ];
    for flood in floods {
        let folder = Folder::new("flooded");
        let service: Rc<dyn Service> = Rc::from(service::journal());
        let mut phone = listening(&folder, &service, "John Doe");
        let pulls = phone.pulls().len();

        let [socket] = phone.line().open_sockets()[..] else {
            panic!("one is open");
        };
        for bytes in flood {
            phone.store().hear(Heard::LiveMessage { socket, bytes });
        }
        phone.step();
        assert!(!phone.line().open_sockets().contains(&socket));
        assert_eq!(phone.pulls().len(), pulls + 1);
        assert_eq!(phone.take_failures(), []);
    }
}

#[test]
fn a_page_goes_out_before_the_messages_that_were_there_first() {
    let folder = Folder::new("page_before_messages");
    let other_folder = Folder::new("page_before_messages_other");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = listening(&folder, &service, "John Doe");
    let mut other = listening(&other_folder, &service, "John Doe");
    for day in ["2026-01-01", "2026-01-02", "2026-01-03"] {
        other.writes_page(day);
        other.run(1_000);
    }

    for (socket, text) in phone.line().brought() {
        let bytes = text.unwrap().into_bytes();
        phone.store().hear(Heard::LiveMessage { socket, bytes });
    }
    assert!(phone.step_once());
    assert_eq!(phone.days(), ["2026-01-01"]);
    phone.saves_page("2026-02-01");
    assert!(phone.step_once());
    let last = phone.line().sent().last().unwrap().question().clone();
    assert!(matches!(last, Question::Push(_)));
    assert_eq!(phone.days(), ["2026-01-01", "2026-02-01"]);

    phone.step();
    let days = ["2026-01-01", "2026-01-02", "2026-01-03", "2026-02-01"];
    assert_eq!(phone.days(), days);
}
