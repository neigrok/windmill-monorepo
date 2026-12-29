use std::fs;
use std::path::Path;

use rusqlite::Connection;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::probe_hooks::ProbeHooks;
use sync_conformance::scratch_folder::ScratchFolder;
use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ReplicaId};
use sync_core::json::Json;
use sync_core::stamp::Actor;
use sync_replica::call::{Call, Request};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::lifecycle::engine_start::EngineStart;
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::given::Given;
use sync_replica::hooks::questions::ProductHooks;
use sync_replica::instance::actor::EngineActor;
use sync_replica::instance::presence::Presence;
use sync_replica::instance::value::Instance;
use sync_replica::model::device::Device;
use sync_replica::model::device_meta::BackupCopy;
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;

use crate::connections::Writer;
use crate::entropy::SystemEntropy;
use crate::file::StoreFile;
use crate::killing::{DoomedWrite, KilledWrites};

// The store as a file holds it: every body, with the search keys its index finds it by, and without the file's own count of its turns.
fn bodies(path: &Path) -> Vec<(Vec<u8>, Vec<u8>, Option<String>)> {
    let store = Connection::open(path).unwrap();
    let sound: String = store.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
    assert_eq!(sound, "ok");

    let bodies = "SELECT place, value, (SELECT group_concat(hex(place) ORDER BY place) \
                                       FROM search WHERE body = body.id) \
                  FROM body WHERE place != x'00' ORDER BY place";
    let mut bodies = store.prepare(bodies).unwrap();
    let bodies = bodies.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)));
    bodies.unwrap().map(Result::unwrap).collect()
}

fn seed(replica: &Replica, path: &Path, device: &str) {
    let device = Json::parse(device.as_bytes()).unwrap();
    let device = Device::decode(&device, replica.registry()).unwrap();
    let seed = Call::new(Request::SeedDevice(SeedDevice::new(device)));

    let mut writer = StoreFile::new(path).open_writer().unwrap();
    let turn = writer.turn(replica).unwrap();
    turn.decide(seed, &SystemEntropy, &mut Rounds::new("seedDevice")).unwrap();
}

// The probe with its hooks, which each turn of these changes is asked by.
fn probe() -> Replica {
    let replica = Replica::new(load_probe_registry().unwrap());
    replica.with_hooks(ProbeHooks.hooks()).unwrap()
}

// John Doe is signed in and Jane Roe, who signed out, left her work. Each holds a card nobody sent, a refused save and a device row. John has two cards more, one the server was sent and one it took, and a rack.
fn two_accounts() -> String {
    let answered = |id: &str, n: u64, state: &str, title: &str, result: &str| {
        format!(
            r#",{{"localId":"{id}/0","gestureId":"{id}","scope":"self/probe","state":"{state}","commitOrder":{order},"lineage":"John Doe",
                  "releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa","n":{n},
                  "digest":"5204c96c125d25bc0ddeddcfae82f5c55bb4fa72bf7622f552748d12027c4a3f"{result},
                  "intent":{{"scope":"self/probe","gestureId":"{id}","n":{n},
                            "d":[{{"t":"card","id":"card00{id}","f":{{"title":["{title}","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#,
            order = n + 1
        )
    };
    let answered = [
        answered(
            "t1",
            1,
            "acked",
            "Taken task",
            r#","resultSeq":3,"resultEpoch":"ep-1""#,
        ),
        answered("t2", 2, "sent", "Sent task", ""),
    ]
    .concat();

    let replica = |id: &str,
                   state: &str,
                   account: &str,
                   first_name: &str,
                   answered: &str,
                   rack: &str| {
        format!(
            r#""meta":{{"replica":"rp_000000000000000000000000000000{id}","state":"{state}","account":"{account}","nextN":3,
                      "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:",
                      "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
               "outbox":[{{"localId":"g{id}/0","gestureId":"g{id}","scope":"self/probe","state":"ready","commitOrder":1,
                          "lineage":"{account}","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                          "intent":{{"scope":"self/probe","gestureId":"g{id}",
                                    "d":[{{"t":"card","id":"card00{id}","born":"1000:0:r_aaaaaaaaaaaa",
                                          "life":["alive","1000:0:r_aaaaaaaaaaaa"],
                                          "f":{{"title":["{first_name}s task","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}{answered}],
               "notices":[{{"id":"notice:n{id}/0","scope":"self/probe","code":"too-large","at":1000,
                           "content":{{"d":[{{"t":"card","id":"note00{id}","f":{{"title":["{first_name}s page","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}],
               "device":{{"probe":{{"picture:card00{id}":"{first_name}s photo"{rack}}}}}"#
        )
    };
    format!(
        r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{{{johns},
                "known":{{"tree/b_00000001":"not-found"}}}},{{{janes}}}]}}"#,
        johns = replica(
            "b1",
            "bound",
            "John Doe",
            "John",
            &answered,
            r#","rack":{"own":"Johns rack"}"#
        ),
        janes = replica("c1", "dormant", "Jane Roe", "Jane", "", ""),
    )
}

// One turn of the changes, by the name of its request, the id its host minted for it, and its arguments.
struct Turn {
    name: &'static str,
    minted: &'static str,
    args: &'static str,
}

impl Turn {
    // The server says John's replica has another device's id, and then is restored, so what it took is his alone again. John leaves and his work stays. A card is made signed out and added to what Jane left, who discards everything as she leaves. One more is made signed out, John's sign-in is remembered and its question counted, he signs in, is asked, turns away, comes again and adds it to his own.
    const ALL: [Self; 13] = [
        Self {
            name: "reidentify",
            minted: "rp_000000000000000000000000000000b2",
            args: "{}",
        },
        Self {
            name: "epochChange",
            minted: "rp_000000000000000000000000000000b3",
            args: r#"{"epoch":"ep-2"}"#,
        },
        Self {
            name: "signOut",
            minted: "rp_000000000000000000000000000000a1",
            args: r#"{"choice":"keep"}"#,
        },
        Self {
            name: "commit",
            minted: "g1",
            args: r#"{"binding":{"handle":"rp_000000000000000000000000000000a1"},"scope":"self/probe",
                      "changes":[{"op":"create","t":"card","id":"card0001","f":{"title":"First task"}}],
                      "opts":{"local":{"picture:card0001":"First photo"}}}"#,
        },
        Self {
            name: "signIn",
            minted: "rp_000000000000000000000000000000a2",
            args: r#"{"account":"Jane Roe","holdsRecords":{"probe":true},"decisions":{"probe":"add"}}"#,
        },
        Self {
            name: "signOut",
            minted: "rp_000000000000000000000000000000a3",
            args: r#"{"choice":"discard"}"#,
        },
        Self {
            name: "commitAct",
            minted: "g2",
            args: r#"{"binding":{"handle":"rp_000000000000000000000000000000a3"},"gestures":[
                      {"scope":"self/probe","changes":[{"op":"create","t":"card","id":"card0002","f":{"title":"Next task"}}],
                       "opts":{"local":{"picture:card0002":{"text":"Next photo","work":true},"rack":{"next":"Next rack"}}}},
                      {"scope":"self/probe","changes":[{"op":"create","t":"board","id":"b_00000002"}]},
                      {"scope":"tree/b_00000002","changes":[{"op":"write","t":"meta","id":"meta","f":{"title":"Next roadmap"}}]}]}"#,
        },
        Self {
            name: "beginSignIn",
            minted: "",
            args: r#"{"account":"John Doe"}"#,
        },
        Self {
            name: "askSignIn",
            minted: "",
            args: r#"{"holdsRecords":{"probe":true}}"#,
        },
        Self {
            name: "signIn",
            minted: "rp_000000000000000000000000000000a4",
            args: r#"{"account":"John Doe","holdsRecords":{"probe":true}}"#,
        },
        Self {
            name: "cancelSignIn",
            minted: "",
            args: r#"{"account":"John Doe"}"#,
        },
        Self {
            name: "signIn",
            minted: "rp_000000000000000000000000000000a4",
            args: r#"{"account":"John Doe","holdsRecords":{"probe":true}}"#,
        },
        Self {
            name: "signIn",
            minted: "rp_000000000000000000000000000000a4",
            args: r#"{"account":"John Doe","holdsRecords":{"probe":true},"decisions":{"probe":"add"}}"#,
        },
    ];

    // A page hears John's session and he leaves from it, turns back, and leaves from it again. His work stays, the page ends the session at the server and clears its own copies.
    const LEAVING: [Self; 9] = [
        Self {
            name: "hearSession",
            minted: "",
            args: r#"{"read":{"id":"first session","account":"John Doe","pushedReplica":null}}"#,
        },
        Self {
            name: "beginSignOut",
            minted: "",
            args: r#"{"holder":"first tab"}"#,
        },
        Self {
            name: "flushSignOut",
            minted: "",
            args: "{}",
        },
        Self {
            name: "cancelSignOut",
            minted: "",
            args: r#"{"holder":"first tab"}"#,
        },
        Self {
            name: "beginSignOut",
            minted: "",
            args: r#"{"holder":"first tab"}"#,
        },
        Self {
            name: "flushSignOut",
            minted: "",
            args: "{}",
        },
        Self {
            name: "signOut",
            minted: "rp_000000000000000000000000000000a1",
            args: r#"{"holder":"first tab","choice":"keep","cleanup":"cleanup-1","knownSession":"first session"}"#,
        },
        Self {
            name: "endSession",
            minted: "",
            args: r#"{"session":"first session"}"#,
        },
        Self {
            name: "clearCleanup",
            minted: "",
            args: r#"{"token":"cleanup-1"}"#,
        },
    ];

    // What the next page does where the first is gone and John is signed in still: it ends the sign-out of the page that died, and he leaves from this one.
    const LEAVING_FROM_THE_NEXT_PAGE: [Self; 5] = [
        Self {
            name: "hearSession",
            minted: "",
            args: r#"{"read":{"id":"first session","account":"John Doe","pushedReplica":null}}"#,
        },
        Self {
            name: "cancelSignOut",
            minted: "",
            args: r#"{"holder":"first tab"}"#,
        },
        Self {
            name: "beginSignOut",
            minted: "",
            args: r#"{"holder":"next tab"}"#,
        },
        Self {
            name: "flushSignOut",
            minted: "",
            args: "{}",
        },
        Self {
            name: "signOut",
            minted: "rp_000000000000000000000000000000a1",
            args: r#"{"holder":"next tab","choice":"keep","cleanup":"cleanup-1","knownSession":"first session"}"#,
        },
    ];

    // John writes the title of his refused save again, and the gesture lets go of the notice that kept it.
    const CARRYING_ON: Self = Self {
        name: "commit",
        minted: "g1",
        args: r#"{"binding":{"handle":"rp_000000000000000000000000000000b1","account":"John Doe"},"scope":"self/probe",
                  "changes":[{"op":"create","t":"card","id":"card0001","f":{"title":"Johns page"}}],
                  "opts":{"letGo":[{"id":"notice:nb1/0","dependents":0}]}}"#,
    };

    fn run(&self, writer: &mut Writer, replica: &Replica) {
        let given = match self.name {
            "commit" | "commitAct" => {
                let actor = EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap();
                Given::new(
                    Some(Instance::new(actor)),
                    Some(ClockReading::new(5000, 1000, "first boot")),
                    Some(vec![GestureId::new(self.minted)]),
                    Some(Vec::new()),
                )
            }
            "reidentify" | "epochChange" => {
                let actor = EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap();
                let renewed = EngineActor::new(Actor::new("r_cccccccccccc").unwrap()).unwrap();
                let minted = ReplicaId::new(self.minted).unwrap();
                let given = Given::new(Some(Instance::new(actor)), None, None, None);
                given.with_minted(Some(vec![minted]), Some(vec![renewed]), None)
            }
            // A flush is asked for as its deadline comes.
            "beginSignOut" => {
                let now = ClockReading::new(5000, 1000, "first boot");
                Given::new(None, Some(now), None, None)
            }
            "flushSignOut" => {
                let now = ClockReading::new(10_000, 6000, "first boot");
                Given::new(None, Some(now), None, None)
            }
            "beginSignIn" | "askSignIn" | "cancelSignIn" | "cancelSignOut" | "hearSession"
            | "endSession" | "clearCleanup" => Given::new(None, None, None, None),
            _ => {
                let minted = ReplicaId::new(self.minted).unwrap();
                Given::new(None, None, None, None).with_minted(Some(vec![minted]), None, None)
            }
        };
        let args = Json::parse(self.args.as_bytes()).unwrap();
        let request = Request::decode(replica.registry(), self.name, &args, given).unwrap();

        let turn = writer.turn(replica).unwrap().with_products(&ProbeHooks);
        turn.decide(
            Call::new(request),
            &SystemEntropy,
            &mut Rounds::new(self.name),
        )
        .unwrap();
    }
}

#[test]
#[ignore = "it stops between two accounts until it is killed: the test below runs it, in processes of its own"]
fn changes_of_account_that_wait_to_be_killed() {
    let doomed = DoomedWrite::new();
    let replica = probe();
    let mut writer = StoreFile::new(doomed.store()).open_writer().unwrap();

    doomed.count(writer.connection());
    for turn in &Turn::ALL {
        turn.run(&mut writer, &replica);
    }
    DoomedWrite::wait();
}

// Killed as each statement of each change is about to run, and once more after the last.
#[test]
fn a_change_of_account_killed_anywhere_left_the_store_between_two_turns_and_goes_on_from_there() {
    let folder = ScratchFolder::new("cut_accounts").unwrap();
    let replica = probe();
    let seeded = folder.new_store();
    seed(&replica, &seeded, &two_accounts());

    // The store before the first turn and after each, and what a person made that it holds there.
    let whole = folder.new_store();
    fs::copy(&seeded, &whole).unwrap();
    let mut writer = StoreFile::new(&whole).open_writer().unwrap();
    let statements = KilledWrites::watch_statements(writer.connection());
    let mut stood = vec![bodies(&whole)];
    for turn in &Turn::ALL {
        turn.run(&mut writer, &replica);
        stood.push(bodies(&whole));
    }
    drop(writer);

    let made = |stood: &[(Vec<u8>, Vec<u8>, Option<String>)]| {
        let texts: Vec<&str> =
            stood.iter().map(|(_, body, _)| str::from_utf8(body).unwrap()).collect();
        let made = [
            "Johns task",
            "Johns page",
            "Johns photo",
            "Johns rack",
            "Taken task",
            "Sent task",
            "Janes task",
            "Janes page",
            "Janes photo",
            "First task",
            "First photo",
            "Next task",
            "Next photo",
            "Next rack",
            "Next roadmap",
        ];
        let kept = made.into_iter().filter(|made| texts.iter().any(|text| text.contains(made)));
        kept.collect::<Vec<&str>>().join(", ")
    };
    let johns = "Johns task, Johns page, Johns photo, Johns rack, Taken task, Sent task";
    let janes = "Janes task, Janes page, Janes photo";
    let first = "First task, First photo";
    let next = "Next task, Next photo, Next rack, Next roadmap";
    assert_eq!(
        stood.iter().map(|stood| made(stood)).collect::<Vec<String>>(),
        [
            format!("{johns}, {janes}"),
            format!("{johns}, {janes}"),
            format!("{johns}, {janes}"),
            format!("{johns}, {janes}"),
            format!("{johns}, {janes}, {first}"),
            format!("{johns}, {janes}, {first}"),
            johns.into(),
            format!("{johns}, {next}"),
            format!("{johns}, {next}"),
            format!("{johns}, {next}"),
            format!("{johns}, {next}"),
            format!("{johns}, {next}"),
            format!("{johns}, {next}"),
            format!("{johns}, {next}"),
        ]
    );

    // Each process left the store as it stands after a whole number of turns, one more at each commit, and the turns after them end in the same store.
    let waiting = "cut_changes::changes_of_account_that_wait_to_be_killed";
    let killed = KilledWrites::new(statements, waiting, &seeded, &folder);
    for (killed_at, (store, _)) in killed.stores().iter().enumerate() {
        let turns = killed.commits(killed_at);
        assert!(bodies(store) == stood[turns], "killed at {killed_at}");

        let mut writer = StoreFile::new(store).open_writer().unwrap();
        for turn in &Turn::ALL[turns..] {
            turn.run(&mut writer, &replica);
        }
        assert!(
            bodies(store) == stood[Turn::ALL.len()],
            "killed at {killed_at}"
        );
    }
}

#[test]
#[ignore = "it stops while an account leaves until it is killed: the test below runs it, in processes of its own"]
fn a_sign_out_that_waits_to_be_killed() {
    let doomed = DoomedWrite::new();
    let replica = probe();
    let mut writer = StoreFile::new(doomed.store()).open_writer().unwrap();

    doomed.count(writer.connection());
    for turn in &Turn::LEAVING {
        turn.run(&mut writer, &replica);
    }
    DoomedWrite::wait();
}

// The page that holds a sign-out dies as each statement of it is about to run. The store stands between two of its steps, with John signed in or gone, and the next page takes it from there: it ends the dead page's sign-out by its name and finishes its own, or ends what a finished one owes. Whatever the page died in, the store ends the same.
#[test]
fn a_sign_out_whose_page_died_anywhere_is_ended_by_the_next_page_and_loses_nothing() {
    let folder = ScratchFolder::new("cut_sign_out").unwrap();
    let replica = probe();
    let seeded = folder.new_store();
    let held = two_accounts().replacen(r#""state":"ready""#, r#""state":"held""#, 1);
    seed(&replica, &seeded, &held);

    let whole = folder.new_store();
    fs::copy(&seeded, &whole).unwrap();
    let mut writer = StoreFile::new(&whole).open_writer().unwrap();
    let statements = KilledWrites::watch_statements(writer.connection());
    let mut stood = vec![bodies(&whole)];
    for turn in &Turn::LEAVING {
        turn.run(&mut writer, &replica);
        stood.push(bodies(&whole));
    }
    drop(writer);

    // What the store says of itself after each step, and that each entry the server did not take is in it.
    let said = stood.iter().map(|stood| {
        let texts: Vec<&str> =
            stood.iter().map(|(_, body, _)| str::from_utf8(body).unwrap()).collect();
        for made in ["Johns task", "Sent task", "Janes task"] {
            assert!(texts.iter().any(|text| text.contains(made)), "{made}");
        }
        let said = [
            r#""phase":"flush""#,
            r#""phase":"decision""#,
            r#""state":"owed""#,
            r#""state":"ended""#,
            "cleanup-1",
        ];
        let said = said.into_iter().filter(|said| texts.iter().any(|text| text.contains(said)));
        said.collect::<Vec<&str>>().join(" ")
    });
    assert_eq!(
        said.collect::<Vec<String>>(),
        [
            "",
            "",
            r#""phase":"flush""#,
            r#""phase":"decision""#,
            "",
            r#""phase":"flush""#,
            r#""phase":"decision""#,
            r#""state":"owed" cleanup-1"#,
            r#""state":"ended" cleanup-1"#,
            r#""state":"ended""#,
        ]
    );

    let waiting = "cut_changes::a_sign_out_that_waits_to_be_killed";
    let killed = KilledWrites::new(statements, waiting, &seeded, &folder);
    let finished = 7;
    for (killed_at, (store, _)) in killed.stores().iter().enumerate() {
        let turns = killed.commits(killed_at);
        assert!(bodies(store) == stood[turns], "killed at {killed_at}");

        let mut writer = StoreFile::new(store).open_writer().unwrap();
        if turns < finished {
            for turn in &Turn::LEAVING_FROM_THE_NEXT_PAGE {
                turn.run(&mut writer, &replica);
            }
        }
        for turn in &Turn::LEAVING[turns.max(finished)..] {
            turn.run(&mut writer, &replica);
        }
        assert!(
            bodies(store) == stood[Turn::LEAVING.len()],
            "killed at {killed_at}"
        );
    }
}

#[test]
#[ignore = "it stops as a refused title is written again until it is killed: the test below runs it, in processes of its own"]
fn a_gesture_that_lets_go_waits_to_be_killed() {
    let doomed = DoomedWrite::new();
    let replica = probe();
    let mut writer = StoreFile::new(doomed.store()).open_writer().unwrap();

    doomed.count(writer.connection());
    Turn::CARRYING_ON.run(&mut writer, &replica);
    DoomedWrite::wait();
}

// Dismissed in a write of its own, the notice would be gone before the title is queued, or be told of beside it: a process that died between the two would lose what John wrote or say it twice.
#[test]
fn what_a_gesture_carries_on_stands_in_one_place_wherever_its_process_is_killed() {
    let folder = ScratchFolder::new("cut_letting_go").unwrap();
    let replica = probe();
    let seeded = folder.new_store();
    seed(&replica, &seeded, &two_accounts());

    let whole = folder.new_store();
    fs::copy(&seeded, &whole).unwrap();
    let mut writer = StoreFile::new(&whole).open_writer().unwrap();
    let statements = KilledWrites::watch_statements(writer.connection());
    Turn::CARRYING_ON.run(&mut writer, &replica);
    drop(writer);

    // The bodies that hold the title: a notice that is told of, a notice that is not, or an entry.
    let places = |store: &Path| -> Vec<&'static str> {
        let bodies = bodies(store).into_iter();
        let texts = bodies.map(|(_, body, _)| String::from_utf8(body).unwrap());
        let places = texts.filter(|text| text.contains("Johns page")).map(|text| {
            match (
                text.contains(r#""id":"notice:nb1/0""#),
                text.contains(r#""dismissed":true"#),
            ) {
                (true, false) => "told",
                (true, true) => "let go",
                (false, _) => "queued",
            }
        });
        let mut places: Vec<&str> = places.collect();
        places.sort_unstable();
        places
    };
    assert_eq!(places(&seeded), ["told"]);
    assert_eq!(places(&whole), ["let go", "queued"]);

    let waiting = "cut_changes::a_gesture_that_lets_go_waits_to_be_killed";
    let killed = KilledWrites::new(statements, waiting, &seeded, &folder);
    for (killed_at, (store, _)) in killed.stores().iter().enumerate() {
        let left = [&seeded, &whole][killed.commits(killed_at)];
        assert!(bodies(store) == bodies(left), "killed at {killed_at}");
    }
}

// The probe as an older build declared it, whose cards had no cap.
fn older_build() -> Replica {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let older = probe.replace(r#""version": 6"#, r#""version": 5"#).replace(r#""cap": 3,"#, "");
    let older = Registry::load(&Json::parse(older.as_bytes()).unwrap()).unwrap();
    Replica::new(older)
}

// A process starts over a store, a turn at a time until it is keyed whole.
fn start(writer: &mut Writer, replica: &Replica) -> usize {
    let actor = EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap();
    let start = EngineStart::new(
        Presence::new(true),
        BackupCopy::NotKept,
        Some(actor),
        Vec::new(),
        None,
    );

    let mut turns = 0;
    let mut keyed_through = None;
    loop {
        let start = start.clone().with_keyed_through(keyed_through);
        let turn = writer.turn(replica).unwrap();
        let started = turn
            .decide(
                Call::new(Request::EngineStart(start)),
                &SystemEntropy,
                &mut Rounds::new("engineStart"),
            )
            .unwrap();

        turns += 1;
        keyed_through = started.next().keyed_through().cloned();
        if keyed_through.is_none() {
            return turns;
        }
    }
}

#[test]
#[ignore = "it stops while it keys a store until it is killed: the test below runs it, in processes of its own"]
fn a_keying_that_waits_to_be_killed() {
    let doomed = DoomedWrite::new();
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut writer = StoreFile::new(doomed.store()).open_writer().unwrap();

    doomed.count(writer.connection());
    start(&mut writer, &replica);
    DoomedWrite::wait();
}

#[test]
fn a_keying_killed_anywhere_begins_again_and_ends_in_the_store_todays_build_makes() {
    let folder = ScratchFolder::new("cut_keying").unwrap();
    let todays = Replica::new(load_probe_registry().unwrap());

    // A capped card, and one more device row than a turn keys.
    let pictures: Vec<String> =
        (1..=17).map(|place| format!(r#""picture:card{place:04}":"Picture {place}""#)).collect();
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
            "meta":{{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                     "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:",
                     "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}},
            "outbox":[{{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"ready","commitOrder":1,
                       "lineage":"anon","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                       "intent":{{"scope":"self/probe","gestureId":"g1",
                                 "d":[{{"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa",
                                       "life":["alive","1000:0:r_aaaaaaaaaaaa"]}}]}}}}],
            "device":{{"probe":{{{pictures}}}}}}}]}}"#,
        pictures = pictures.join(","),
    );
    let made_today = folder.new_store();
    seed(&todays, &made_today, &device);
    let made_today = bodies(&made_today);
    let seeded = folder.new_store();
    seed(&older_build(), &seeded, &device);

    let whole = folder.new_store();
    fs::copy(&seeded, &whole).unwrap();
    let mut writer = StoreFile::new(&whole).open_writer().unwrap();
    let statements = KilledWrites::watch_statements(writer.connection());
    assert_eq!(start(&mut writer, &todays), 2);
    drop(writer);
    assert!(bodies(&whole) == made_today);

    let waiting = "cut_changes::a_keying_that_waits_to_be_killed";
    let killed = KilledWrites::new(statements, waiting, &seeded, &folder);
    for (killed_at, (store, _)) in killed.stores().iter().enumerate() {
        let done = killed_at == killed.statements().len();
        assert_eq!(bodies(store) == made_today, done, "killed at {killed_at}");

        let mut writer = StoreFile::new(store).open_writer().unwrap();
        start(&mut writer, &todays);
        assert!(bodies(store) == made_today, "killed at {killed_at}");
    }
}
