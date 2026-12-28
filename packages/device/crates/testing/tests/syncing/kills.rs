use std::env;
use std::io::{BufRead, BufReader, Write, stdin};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::rc::Rc;

use device_kit::syncing::orders::{AskId, Request};
use device_testing::line::Line;
use device_testing::phone::Phone;
use device_testing::service::{self, Service};
use sync_core::id::AccountId;

use crate::pages::{Folder, Person};
use crate::pulling::written_elsewhere;

// The service as a phone in a process of its own reaches it: a request goes out as one line of this process's output, and its answer comes as one line of its input.
struct ServiceOfTheParent;

impl Service for ServiceOfTheParent {
    fn answer(&self, request: &Request, server_now: u64) -> (u16, Vec<u8>) {
        let account = request.account().as_str();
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

    fn records(&self) -> Vec<String> {
        unreachable!("the parent reads what its service holds")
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

// How a phone's process ended, and the days it said it shows, each time it said so.
struct Ended {
    status: ExitStatus,
    shown: Vec<Vec<String>>,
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
            ["DAYS", days] => {
                shown.push(days.split_whitespace().map(str::to_owned).collect());
                continue;
            }
            _ => continue,
        };

        let question = service::question(door, body.as_bytes());
        let account = AccountId::new(account).unwrap();
        let request = Request::new(AskId::new(1), question, account, schema.parse().unwrap());
        let (status, body) = service.answer(&request, server_now.parse().unwrap());
        writeln!(answers, "{status}\t{}", String::from_utf8(body).unwrap()).unwrap();
    }
    let status = phone.wait().unwrap();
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
