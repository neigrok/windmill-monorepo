use std::io::{BufRead, BufReader, Write, stdin};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::rc::Rc;
use std::{env, iter};

use device_kit::syncing::orders::{AskId, Heard, Request, Socket, SocketId, Speaker};
use device_testing::line::Line;
use device_testing::phone::Phone;
use device_testing::service::{self, LiveService, Service};
use product_journal::day::Day;
use sync_core::id::AccountId;

use crate::pages::{Folder, Person};
use crate::pulling::written_elsewhere;

// The service as a phone in a process of its own reaches it: a request goes out as one line of this process's output, and its answer comes as one line of its input.
struct ServiceOfTheParent;

impl Service for ServiceOfTheParent {
    fn answer(&self, request: &Request, server_now: u64) -> (u16, Vec<u8>) {
        let account = request.speaker().account().unwrap().as_str();
        let body = request.body().unwrap_or_default();
        println!(
            "\nREQUEST\t{server_now}\t{account}\t{}\t{}\t{body}",
            request.schema(),
            request.path()
        );

        let mut answer = String::new();
        stdin().read_line(&mut answer).unwrap();
        let (status, body) = answer.trim_end().split_once('\t').unwrap();
        (status.parse().unwrap(), body.as_bytes().to_vec())
    }

    fn live(&self) -> Option<&dyn LiveService> {
        Some(self)
    }

    fn records(&self) -> Vec<String> {
        unreachable!("the parent reads what its service holds")
    }
}

impl ServiceOfTheParent {
    // What the parent answers for its sockets: words parted by tabs, the first of them never empty.
    fn asks(asked: &str) -> Vec<String> {
        println!("\nLIVE\t{asked}");

        let mut answer = String::new();
        stdin().read_line(&mut answer).unwrap();
        answer.trim_end().split('\t').map(str::to_owned).collect()
    }
}

impl LiveService for ServiceOfTheParent {
    fn open(&self, socket: &Socket, server_now: u64) -> Option<u64> {
        let account = socket.account().as_str();
        let path = socket.path();
        let (_, schema) = path.split_once('=').unwrap();
        let opened = ServiceOfTheParent::asks(&format!("open\t{server_now}\t{account}\t{schema}"));
        opened[0].parse().ok()
    }

    fn hear(&self, socket: u64, text: &str) {
        ServiceOfTheParent::asks(&format!("hear\t{socket}\t{text}"));
    }

    fn says(&self, socket: u64) -> Option<Vec<String>> {
        let said = ServiceOfTheParent::asks(&format!("says\t{socket}"));
        (said[0] == "open").then(|| said[1..].to_vec())
    }

    fn hang_up(&self, socket: u64) {
        ServiceOfTheParent::asks(&format!("hang up\t{socket}"));
    }

    fn sockets(&self) -> Vec<u64> {
        unreachable!("the parent counts what its service keeps")
    }
}

#[test]
#[ignore = "it is killed on the way: the test below runs it, in a process of its own"]
fn a_phone_whose_process_is_killed() {
    let folder = env::var("DEVICE_KILLED_FOLDER").unwrap();
    let store = Folder::open_at(Path::new(&folder));
    let phone = Phone::new(store, Line::new(Rc::new(ServiceOfTheParent)));
    let mut phone = match env::var("DEVICE_KILLED_AFTER") {
        Ok(lives) => phone.dying_after(lives.parse().unwrap()),
        Err(_) => phone,
    };

    if !phone.days().contains(&String::from("2026-01-01")) {
        phone.writes_page("2026-01-01");
    }
    if !phone.is_signed_in() {
        phone.signs_in("John Doe");
    }
    phone.step();
    phone.run(1_000);
    if !phone.days().contains(&String::from("2026-01-02")) {
        phone.writes_held_page("2026-01-02");
    }
    phone.run(60_000);

    assert!(!phone.whole().contains(r#""state":"sent""#));
}

// Its person writes a page that waits for an Undo, and leaves the app at once.
#[test]
#[ignore = "it is killed on the way: a test below runs it, in a process of its own"]
fn a_phone_whose_process_is_killed_as_it_is_left() {
    let folder = env::var("DEVICE_KILLED_FOLDER").unwrap();
    let store = Folder::open_at(Path::new(&folder));
    let mut phone = Phone::new(store, Line::new(Rc::new(ServiceOfTheParent)));
    if !phone.is_signed_in() {
        phone.signs_in("John Doe");
    }
    phone.step();
    phone.run(1_000);

    if let Ok(lives) = env::var("DEVICE_KILLED_AFTER") {
        phone.writes_held_page("2026-01-01");
        phone = phone.dying_after(lives.parse().unwrap());
        phone.hear(Heard::Behind);
        phone.run(1_000);
    }
}

// It reads a year of pages that another phone wrote, and is killed on the way too.
#[test]
#[ignore = "it is killed on the way: a test below runs it, in a process of its own"]
fn a_phone_whose_process_is_killed_as_it_reads() {
    let folder = env::var("DEVICE_KILLED_FOLDER").unwrap();
    let store = Folder::open_at(Path::new(&folder));
    let phone = Phone::new(store, Line::new(Rc::new(ServiceOfTheParent)));
    let mut phone = match env::var("DEVICE_KILLED_AFTER") {
        Ok(lives) => phone.dying_after(lives.parse().unwrap()),
        Err(_) => phone,
    };

    // What an earlier process took in is shown before anything is asked for again.
    println!("\nDAYS\t{}", phone.days().join(" "));
    if !phone.is_signed_in() {
        phone.signs_in("John Doe");
    }
    phone.step();
    phone.run(10_000);
    println!("\nDAYS\t{}", phone.days().join(" "));
}

// It wrote a day on which another phone did too, and the two together are longer than a page may be. Its person makes the page shorter once the account has refused it.
#[test]
#[ignore = "it is killed on the way: a test below runs it, in a process of its own"]
fn a_phone_whose_process_is_killed_as_it_carries_refused_words_on() {
    let folder = env::var("DEVICE_KILLED_FOLDER").unwrap();
    let store = Folder::open_at(Path::new(&folder));
    let phone = Phone::new(store, Line::new(Rc::new(ServiceOfTheParent)));
    let mut phone = match env::var("DEVICE_KILLED_AFTER") {
        Ok(lives) => phone.dying_after(lives.parse().unwrap()),
        Err(_) => phone,
    };

    let day = Day::new("2026-01-01").unwrap();
    if !phone.shown_words(day).contains("later") {
        phone.saves_words(day, &"later ".repeat(16_000));
    }
    if !phone.is_signed_in() {
        phone.signs_in("John Doe");
    }
    phone.step();
    phone.run(1_000);
    let words = phone.shown_words(day);
    if words.len() > 100_000 {
        assert_eq!(words.matches("first").count(), 16_000);
        assert_eq!(words.matches("later").count(), 16_000);
        phone.saves_words(day, "first later");
    }
    phone.run(60_000);
}

// How a phone's process ended, and the days it said it shows, each time it said so.
struct Ended {
    status: ExitStatus,
    shown: Vec<Vec<String>>,
}

// What a service answers to one line about its sockets.
fn answer_of_sockets(live: &dyn LiveService, asked: &[&str]) -> String {
    let number = |socket: &str| socket.parse().unwrap();
    match asked {
        ["open", server_now, account, schema] => {
            let account = AccountId::new(account).unwrap();
            let socket = Socket::new(SocketId::new(1), account, schema.parse().unwrap());
            let opened = live.open(&socket, server_now.parse().unwrap());
            opened.map_or(String::from("refused"), |socket| socket.to_string())
        }
        ["hear", socket, text] => {
            live.hear(number(socket), text);
            String::from("heard")
        }
        ["says", socket] => match live.says(number(socket)) {
            Some(texts) => {
                iter::once(String::from("open")).chain(texts).collect::<Vec<_>>().join("\t")
            }
            None => String::from("closed"),
        },
        ["hang up", socket] => {
            live.hang_up(number(socket));
            String::from("closed")
        }
        asked => panic!("nothing answers {asked:?}"),
    }
}

// Runs one of the phones above against a service of this process, to its end or its death.
fn run_phone(
    phone: &str,
    folder: &Path,
    service: &dyn Service,
    dies_after: Option<usize>,
) -> Ended {
    let run = format!("kills::{phone}");
    let mut phone = Command::new(env::current_exe().unwrap());
    phone
        .args(["--exact", &run, "--ignored", "--nocapture"])
        .env("DEVICE_KILLED_FOLDER", folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(lives) = dies_after {
        phone.env("DEVICE_KILLED_AFTER", lives.to_string());
    }

    let mut phone = phone.spawn().unwrap();
    let mut answers = phone.stdin.take().unwrap();
    let said = BufReader::new(phone.stdout.take().unwrap());
    let mut shown = vec![];
    for line in said.lines() {
        let line = line.unwrap();
        let parts: Vec<&str> = line.split('\t').collect();
        let [server_now, account, schema, door, body] = match parts[..] {
            ["REQUEST", server_now, account, schema, door, body] => {
                [server_now, account, schema, door, body]
            }
            ["LIVE", ref asked @ ..] => {
                writeln!(
                    answers,
                    "{}",
                    answer_of_sockets(service.live().unwrap(), asked)
                )
                .unwrap();
                continue;
            }
            ["DAYS", days] => {
                shown.push(days.split_whitespace().map(str::to_owned).collect());
                continue;
            }
            _ => continue,
        };

        let question = service::question(door, body.as_bytes());
        let speaker = Speaker::Account(AccountId::new(account).unwrap());
        let request = Request::new(AskId::new(1), question, speaker, schema.parse().unwrap());
        let (status, body) = service.answer(&request, server_now.parse().unwrap());
        writeln!(answers, "{status}\t{}", String::from_utf8(body).unwrap()).unwrap();
    }
    let status = phone.wait().unwrap();
    // The connections of a process end with it.
    let live = service.live().unwrap();
    live.sockets().into_iter().for_each(|socket| live.hang_up(socket));
    Ended { status, shown }
}

// It is killed before each step, between a step and what it ordered, and between an order and its answer, one of them in each run. The next start takes up what the store holds, and the service ends with every page once.
#[test]
fn a_phone_that_is_killed_at_any_instant_loses_no_page_and_sends_none_twice() {
    let mut deaths = 0;

    loop {
        let folder = Folder::new(&format!("killed_{deaths}"));
        let service = service::journal();

        let phone = "a_phone_whose_process_is_killed";
        let first = run_phone(phone, folder.path(), &*service, Some(deaths));
        if first.status.success() {
            break;
        }
        let second = run_phone(phone, folder.path(), &*service, None);

        assert!(second.status.success(), "after a death at {deaths}");
        assert_eq!(
            service.records(),
            [
                r#"acct:John Doe/journal page "2026-01-01""#,
                r#"acct:John Doe/journal page "2026-01-02""#,
            ],
            "after a death at {deaths}"
        );
        deaths += 1;
        assert!(deaths < 200, "its work has no end");
    }
    assert!(deaths > 20, "it died at {deaths} instants alone");
}

// Little time is left once the app is behind. What was released is in the store by then, so the next start sends it whether or not this one did.
#[test]
fn a_page_that_was_held_as_the_app_was_left_is_sent_though_the_process_dies_at_once() {
    let mut deaths = 0;

    loop {
        let folder = Folder::new(&format!("killed_leaving_{deaths}"));
        let service = service::journal();

        let phone = "a_phone_whose_process_is_killed_as_it_is_left";
        let first = run_phone(phone, folder.path(), &*service, Some(deaths));
        let is_whole = first.status.success();
        if !is_whole {
            let second = run_phone(phone, folder.path(), &*service, None);
            assert!(second.status.success(), "after a death at {deaths}");
        }
        assert_eq!(
            service.records(),
            [r#"acct:John Doe/journal page "2026-01-01""#],
            "after a death at {deaths}"
        );
        if is_whole {
            break;
        }
        deaths += 1;
        assert!(deaths < 200, "its work has no end");
    }
    assert!(deaths > 5, "it died at {deaths} instants alone");
}

// Some rows of an answer are in and the others are not as it dies. What is in stays and is shown, and the next start takes in the rest.
#[test]
fn a_phone_that_is_killed_as_it_reads_a_long_journal_goes_on_from_where_it_stood() {
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let days = written_elsewhere(&service);
    let mut stood = vec![];

    loop {
        let deaths = stood.len();
        let folder = Folder::new(&format!("killed_reading_{deaths}"));
        let phone = "a_phone_whose_process_is_killed_as_it_reads";
        let first = run_phone(phone, folder.path(), &*service, Some(deaths));
        if first.status.success() {
            break;
        }

        let second = run_phone(phone, folder.path(), &*service, None);
        let [before, after] = &second.shown[..] else {
            panic!("after a death at {deaths}");
        };
        assert!(before.iter().all(|day| days.contains(day)));
        assert_eq!(*after, days, "after a death at {deaths}");
        stood.push(before.len());
        assert!(stood.len() < 200, "its work has no end");
    }

    // Each death later than another finds as much or more.
    assert!(stood.is_sorted(), "{stood:?}");
    stood.dedup();
    assert_eq!(stood, [0, 64, 122, 168]);
}

// Between the refusal and the save that carries its words on, and between that save and its answer, nothing is lost and nothing is said twice.
#[test]
fn refused_words_are_carried_on_once_wherever_the_process_dies() {
    let day = Day::new("2026-01-01").unwrap();
    let mut deaths = 0;

    loop {
        let folder = Folder::new(&format!("killed_carrying_{deaths}"));
        let other_folder = Folder::new(&format!("killed_carrying_{deaths}_elsewhere"));
        let service: Rc<dyn Service> = Rc::from(service::journal());
        let mut other = other_folder.phone(&service);
        other.signs_in("John Doe");
        other.saves_words(day, &"first ".repeat(16_000));
        other.run(1_000);

        let phone = "a_phone_whose_process_is_killed_as_it_carries_refused_words_on";
        let first = run_phone(phone, folder.path(), &*service, Some(deaths));
        let is_whole = first.status.success();
        if !is_whole {
            let second = run_phone(phone, folder.path(), &*service, None);
            assert!(second.status.success(), "after a death at {deaths}");
        }

        other.hear(Heard::InFront);
        other.run(1_000);
        assert_eq!(
            other.shown_words(day),
            "first later",
            "after a death at {deaths}"
        );
        if is_whole {
            break;
        }
        deaths += 1;
        assert!(deaths < 200, "its work has no end");
    }
    assert!(deaths > 20, "it died at {deaths} instants alone");
}
