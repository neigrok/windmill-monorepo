use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::{env, fs};

use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::several_stores::{
    Person, Played, SeveralStores, SignInDecision, SignOutNote,
};
use sync_conformance::scratch_folder::ScratchFolder;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_replica::account_change::change::{AccountChange, SignOutAnswer};
use sync_replica::account_change::step::AccountStep;
use sync_replica::account_change::stores::{RememberedBy, StoreName};
use sync_replica::model::session::SignInAs;
use sync_replica::replica::Replica;

use crate::sqlite_host::SqliteHost;

fn john() -> AccountId {
    AccountId::new("John Doe").unwrap()
}

// Android's stores, each in its file, and the note of a sign-out in another: a person's process opens them in this order.
fn opened<'r>(
    replica: &'r Replica,
    folder: &Path,
    credentials: Vec<AccountId>,
    answer: SignOutAnswer,
) -> SeveralStores<'r> {
    let stores = ["roadmap", "journal", "gym"].map(|name| {
        let host = SqliteHost::new(replica, &folder.join(name).with_extension("db"));
        (
            StoreName::new(name),
            Box::new(host) as Box<dyn StepHost + 'r>,
        )
    });
    let person = Person::new([SignInDecision::Add; 2], [answer; 2]);
    let note = SignOutNote::InFile(folder.join("note"));
    SeveralStores::new(RememberedBy::TheSeat, stores.into(), credentials, person).noting_in(note)
}

fn answer(leaving: &str) -> SignOutAnswer {
    match leaving {
        "keeps" => SignOutAnswer::Keep,
        _ => SignOutAnswer::Discard,
    }
}

// John signs in with a task in every store, and then signs out and keeps it or discards it, or deletes his account.
fn changes(leaving: &str) -> [AccountChange; 2] {
    let signs_in = AccountChange::SignIn {
        signing_in: SignInAs::Account(john()),
        question: None,
    };
    let leaves = match leaving {
        "deletes" => AccountChange::Close(john()),
        _ => AccountChange::SignOut {
            account: john(),
            answered: None,
        },
    };
    [signs_in, leaves]
}

#[test]
#[ignore = "it stops between two turns until it is killed: the test below runs it, in processes of its own"]
fn changes_that_wait_to_be_killed() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let folder = PathBuf::from(env::var("SYNC_KILLED_STORES").unwrap());
    let killed_after: usize = env::var("SYNC_KILLED_AFTER").unwrap().parse().unwrap();
    let leaving = env::var("SYNC_KILLED_LEAVING").unwrap();

    let mut stores =
        opened(&replica, &folder, Vec::new(), answer(&leaving)).dying_after(killed_after);
    for change in changes(&leaving) {
        if stores.play(change).unwrap() == Played::Cut {
            break;
        }
    }

    // Its files stay open. Where the test that kills it is gone itself, its end of the pipe closes and nothing is left waiting.
    println!("waits to be killed");
    io::stdin().read_line(&mut String::new()).unwrap();
    process::exit(1);
}

// The process is killed before each turn of each file. The next one opens the three as they were left, goes on by what they say alone, and John asks again for what was cut.
#[test]
fn a_change_of_account_over_three_files_killed_between_any_two_turns_goes_on_from_the_files() {
    let folder = ScratchFolder::new("several_stores").unwrap();
    let replica = Replica::new(load_probe_registry().unwrap());
    let seeded = |name: &str| {
        let seeded = folder.path().join(name);
        fs::create_dir(&seeded).unwrap();
        for store in ["roadmap", "journal", "gym"] {
            let device = format!(
                r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{{
                    "meta":{{"replica":"rp_000000000000000000000000000000a1","state":"anon","nextN":1,
                             "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:",
                             "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}},
                    "outbox":[{{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"ready","commitOrder":1,
                               "lineage":"anon","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                               "intent":{{"scope":"self/probe","gestureId":"g1",
                                         "d":[{{"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa",
                                               "life":["alive","1000:0:r_aaaaaaaaaaaa"],
                                               "f":{{"title":["Task in {store}","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}]}}]}}"#
            );
            let device = Json::parse(device.as_bytes()).unwrap();
            let mut host = SqliteHost::new(&replica, &seeded.join(store).with_extension("db"));
            host.request(&StepCall::seed_device(&device)).unwrap();
        }
        seeded
    };

    for leaving in ["discards", "keeps", "deletes"] {
        let mut whole = opened(
            &replica,
            &seeded(&format!("{leaving} whole")),
            Vec::new(),
            answer(leaving),
        );
        let [signs_in, leaves] = changes(leaving);
        whole.play(signs_in.clone()).unwrap();
        let signed_in = whole.shown().unwrap();
        let turns_signing_in = whole.turns();
        whole.play(leaves.clone()).unwrap();
        let left = whole.shown().unwrap();
        for (store, name) in signed_in.iter().zip(["roadmap", "journal", "gym"]) {
            assert_eq!(store.account(), Some("John Doe"));
            assert_eq!(store.drawn(), [format!("Task in {name}")]);
        }

        // A Discard leaves nothing of his work in any file, and a Keep all of it.
        let held = left.iter().map(|store| store.held().len());
        let holds = usize::from(leaving == "keeps");
        assert_eq!(held.collect::<Vec<usize>>(), [holds; 3]);

        let mut noted = 0;
        for killed_after in 0..=whole.turns() {
            let stores = seeded(&format!("{leaving} {killed_after}"));
            let waiting = "several_stores::changes_that_wait_to_be_killed";
            let mut process = Command::new(env::current_exe().unwrap())
                .args(["--exact", waiting, "--ignored", "--nocapture"])
                .env("SYNC_KILLED_STORES", &stores)
                .env("SYNC_KILLED_AFTER", killed_after.to_string())
                .env("SYNC_KILLED_LEAVING", leaving)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut said = BufReader::new(process.stdout.take().unwrap()).lines();
            said.find(|line| line.as_ref().unwrap().ends_with("waits to be killed"))
                .unwrap()
                .unwrap();
            process.kill().unwrap();
            process.wait().unwrap();

            // Cut in the sign-in, a start asks about what is left and binds it. Cut in the leaving once the answer was noted, it finishes that and asks nobody: a person who would now say the opposite is not heard.
            let is_noted = stores.join("note").exists();
            let answer = match (is_noted, answer(leaving)) {
                (true, SignOutAnswer::Keep) | (false, SignOutAnswer::Discard) => {
                    SignOutAnswer::Discard
                }
                (true, SignOutAnswer::Discard) | (false, SignOutAnswer::Keep) => {
                    SignOutAnswer::Keep
                }
            };
            let mut next = opened(&replica, &stores, vec![john()], answer);
            next.play(AccountChange::Resume).unwrap();
            noted += usize::from(is_noted);
            if is_noted {
                assert_eq!(next.shown().unwrap(), left, "{leaving}: {killed_after}");
            }
            if killed_after < turns_signing_in {
                next.play(signs_in.clone()).unwrap();
                assert_eq!(
                    next.shown().unwrap(),
                    signed_in,
                    "{leaving}: {killed_after}"
                );
            }
            let ended = next.play(leaves.clone()).unwrap();

            assert_eq!(ended, Played::Ended(AccountStep::Done));
            assert_eq!(next.credentials(), []);
            assert!(!stores.join("note").exists());
            assert_eq!(next.shown().unwrap(), left, "{leaving}: {killed_after}");
        }

        // The note stands before three stores leave, before what each of them has to clear, and before it goes itself.
        let expected = match leaving {
            "deletes" => 0,
            _ => 7,
        };
        assert_eq!(noted, expected, "{leaving}");
    }
}
