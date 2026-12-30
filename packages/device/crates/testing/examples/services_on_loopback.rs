use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, process, thread};

use device_gym::gym::Gym;
use device_journal::journal::Journal;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::syncing::orders::{AskId, Request, Socket, SocketId, Speaker};
use device_roadmap::roadmaps::Roadmaps;
use device_testing::service::{self, Service};
use sync_core::id::AccountId;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::asked::AskedRequest;

// What a connection says once the phone at its other end is gone, whether it was asking or being answered.
const PHONE_LEFT: [ErrorKind; 4] = [
    ErrorKind::UnexpectedEof,
    ErrorKind::ConnectionReset,
    ErrorKind::ConnectionAborted,
    ErrorKind::BrokenPipe,
];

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
        match stream.and_then(|stream| serve(&services, stream)) {
            // A phone that broke off ends its own connection. Whatever else goes wrong ends them all.
            Err(error) if PHONE_LEFT.contains(&error.kind()) => {}
            served => served.unwrap(),
        }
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

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    u64::try_from(now.as_millis()).unwrap()
}

// A socket by requests, since no WebSocket is spoken here: one opens it and is told its number, and others carry what is said over it either way.
fn serve_live(
    service: &dyn Service,
    door: &str,
    account: &AccountId,
    body: Vec<u8>,
) -> (u16, Vec<u8>) {
    let live = service.live().unwrap();
    if let Some((_, schema)) = door.split_once("?schema=") {
        let id = SocketId::new(1);
        let socket = Socket::new(id, account.clone(), schema.parse().unwrap());
        return match live.open(&socket, now()) {
            Some(socket) => (200, socket.to_string().into_bytes()),
            None => (503, vec![]),
        };
    }

    let (socket, act) = door.trim_start_matches("v1/sync/live/").split_once('/').unwrap();
    let socket = socket.parse().unwrap();
    match act {
        "says" => match live.says(socket) {
            Some(texts) => (200, texts.join("\n").into_bytes()),
            None => (410, vec![]),
        },
        "hear" => {
            live.hear(socket, &String::from_utf8(body).unwrap());
            (200, vec![])
        }
        "hang_up" => {
            live.hang_up(socket);
            (200, vec![])
        }
        act => panic!("no socket does {act}"),
    }
}

// One request of a connection, which ends with its answer.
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
    let speaker = match header("Authorization") {
        Some(line) => line
            .strip_prefix("Bearer session of ")
            .map(|name| Speaker::Account(AccountId::new(name).unwrap())),
        None => Some(Speaker::Nobody),
    };
    let (status, answer) = match (door, speaker) {
        ("records", _) => (200, service.records().join("\n").into_bytes()),
        // A credential of nobody's.
        (_, None) => (401, vec![]),
        (door, Some(Speaker::Account(account))) if door.starts_with("v1/sync/live") => {
            serve_live(&**service, door, &account, body)
        }
        (door, Some(speaker)) => {
            let question = service::question(&format!("/{door}"), &body);
            let schema = header("Sync-Schema").unwrap().parse().unwrap();
            let request = Request::new(AskId::new(1), question, speaker, schema);

            service.answer(&request, now())
        }
    };

    let length = answer.len();
    let head = format!(
        "HTTP/1.1 {status} Answered\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    let mut stream = &stream;
    stream.write_all(head.as_bytes())?;
    stream.write_all(&answer)
}
