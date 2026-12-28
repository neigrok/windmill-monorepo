use std::env;
use std::io::{BufRead, BufReader, Write, stdin};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::rc::Rc;

use device_kit::syncing::orders::{AskId, Question, Request};
use device_testing::line::Line;
use device_testing::phone::Phone;
use device_testing::service::{self, Service};
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;

use crate::pages::{Folder, Person};

// The service as a phone in a process of its own reaches it: a request goes out as one line of this process's output, and its answer comes as one line of its input.
struct ServiceOfTheParent;

impl Service for ServiceOfTheParent {
    fn answer(&self, request: &Request, server_now: u64) -> (u16, Vec<u8>) {
        let account = request.account().as_str();
        let body = request.body().unwrap_or_default();
        println!(
            "\nREQUEST\t{server_now}\t{account}\t{}\t{body}",
            request.schema()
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

    assert_eq!(phone.waits(), None);
    assert!(!phone.whole().contains(r#""state":"sent""#));
}

// Runs the phone's process against a service of this one, to its end or its death.
fn run_phone(folder: &Path, service: &dyn Service, dies_after: Option<usize>) -> ExitStatus {
    let mut phone = Command::new(env::current_exe().unwrap());
    phone
        .args([
            "--exact",
            "kills::a_phone_whose_process_is_killed",
            "--ignored",
            "--nocapture",
        ])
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
    for line in said.lines() {
        let line = line.unwrap();
        let parts: Vec<&str> = line.split('\t').collect();
        let ["REQUEST", server_now, account, schema, body] = parts[..] else {
            continue;
        };

        let question = match body.is_empty() {
            true => Question::Hello,
            false => Question::Push(Canonical::parse(body.as_bytes()).unwrap()),
        };
        let account = AccountId::new(account).unwrap();
        let request = Request::new(AskId::new(1), question, account, schema.parse().unwrap());
        let (status, body) = service.answer(&request, server_now.parse().unwrap());
        writeln!(answers, "{status}\t{}", String::from_utf8(body).unwrap()).unwrap();
    }
    phone.wait().unwrap()
}

// It is killed before each step, between a step and what it ordered, and between an order and its answer, one of them in each run. The next start takes up what the store holds, and the service ends with every page once.
#[test]
fn a_phone_that_is_killed_at_any_instant_loses_no_page_and_sends_none_twice() {
    let mut deaths = 0;

    loop {
        let folder = Folder::new(&format!("killed_{deaths}"));
        let service = service::journal();

        let first = run_phone(folder.path(), &*service, Some(deaths));
        if first.success() {
            break;
        }
        let second = run_phone(folder.path(), &*service, None);

        assert!(second.success(), "after a death at {deaths}");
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
