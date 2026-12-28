use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, process, thread};

use device_gym::gym::Gym;
use device_journal::journal::Journal;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::syncing::orders::{AskId, Question, Request};
use device_roadmap::roadmaps::Roadmaps;
use device_testing::service::{self, Service};
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::asked::AskedRequest;

// The three services by their own rules, on a port of this machine, for the app's tests in Kotlin: services_on_loopback <folder> … Each folder is a phone's, and its stores are signed in as John Doe first, which the app itself cannot do yet. It says its port and serves until its input ends.
fn main() {
    for folder in env::args().skip(1) {
        let backed_up = Path::new(&folder).join("backed_up");
        let left_out = Path::new(&folder).join("left_out");
        fs::create_dir_all(&backed_up).unwrap();
        fs::create_dir_all(&left_out).unwrap();

        let place = DataPlace::new(&backed_up, &left_out);
        let presence = Presence::new(false);
        sign_in(Journal::new(&place, presence).unwrap().store());
        sign_in(Gym::new(&place, presence).unwrap().store());
        sign_in(Roadmaps::new(&place, presence).unwrap().store());
    }

    thread::spawn(|| {
        io::copy(&mut io::stdin(), &mut io::sink()).unwrap();
        process::exit(0);
    });

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    println!("{}", listener.local_addr().unwrap().port());
    let services = [
        ("journal", service::journal()),
        ("gym", service::gym()),
        ("roadmap", service::roadmap()),
    ];
    for stream in listener.incoming() {
        serve(&services, stream.unwrap()).unwrap();
    }
}

fn sign_in(store: &ProductStore) {
    let sign_in = || AskedRequest::SignIn {
        account: AccountId::new("John Doe").unwrap(),
        holds_records: Default::default(),
        answers: Default::default(),
        asks: false,
    };
    store.change_account(sign_in).unwrap();
}

// One request of a connection, which ends with its answer. A phone that gave up in between is no fault here.
fn serve(services: &[(&str, Box<dyn Service>)], stream: TcpStream) -> io::Result<()> {
    let mut reader = BufReader::new(&stream);
    let mut lines = vec![];
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        match line.trim_end() {
            "" => break,
            line => lines.push(line.to_owned()),
        }
    }

    let header = |name: &str| {
        lines.iter().find_map(|line| {
            let (named, value) = line.split_once(": ")?;
            named.eq_ignore_ascii_case(name).then_some(value)
        })
    };
    let mut body = vec![0; header("Content-Length").map_or(0, |length| length.parse().unwrap())];
    reader.read_exact(&mut body)?;

    let path = lines[0].split(' ').nth(1).unwrap();
    let (product, door) = path.trim_start_matches('/').split_once('/').unwrap();
    let service = services.iter().find(|(name, _)| *name == product);
    let (_, service) = service.unwrap();
    let (status, answer) = match door {
        "records" => (200, service.records().join("\n").into_bytes()),
        door => {
            let question = match body.is_empty() {
                true => Question::Hello,
                false => Question::Push(Canonical::parse(&body).unwrap()),
            };
            let account = header("Authorization").unwrap().strip_prefix("Bearer session of ");
            let account = AccountId::new(account.unwrap()).unwrap();
            let schema = header("Sync-Schema").unwrap().parse().unwrap();
            let request = Request::new(AskId::new(1), question, account, schema);
            assert_eq!(request.path(), format!("/{door}"));

            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
            service.answer(&request, u64::try_from(now.as_millis()).unwrap())
        }
    };

    let length = answer.len();
    let head = format!(
        "HTTP/1.1 {status} Answered\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    let mut stream = &stream;
    let sent = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&answer));
    sent.or(Ok(()))
}
