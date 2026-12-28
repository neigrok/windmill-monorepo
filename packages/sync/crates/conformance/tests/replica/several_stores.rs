use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::{StepCall, StepHost, StepHosts};
use sync_conformance::replica::several_stores::{
    Arrival, Person, Played, SeveralStores, SignInDecision, SignOutNote,
};
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_replica::account_change::change::{AccountChange, SignOutAnswer};
use sync_replica::account_change::step::AccountStep;
use sync_replica::account_change::stores::{RememberedBy, StoreName};
use sync_replica::model::session::{SessionId, SignInAs};
use sync_replica::replica::Replica;

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

fn account(name: &str) -> AccountId {
    AccountId::new(name).unwrap()
}

// A host's stores in its order: the browser's, the iPhone's and Android's.
fn hosts() -> [(RememberedBy, [&'static str; 3]); 3] {
    [
        (RememberedBy::EveryStore, ["roadmap", "journal", "gym"]),
        (RememberedBy::TheSeat, ["roadmap", "gym", "journal"]),
        (RememberedBy::TheSeat, ["roadmap", "journal", "gym"]),
    ]
}

// What a store holds of one person: a card made in it that nobody sent, in a replica of that person's.
fn replica(id: &str, state: &str, title: &str) -> String {
    let lineage = match state {
        "bound" => "John Doe",
        "dormant" => "Jane Roe",
        _ => "anon",
    };
    let account = match state {
        "anon" => String::new(),
        _ => format!(r#""account":"{lineage}","#),
    };
    format!(
        r#"{{"meta":{{"replica":"rp_000000000000000000000000000000{id}","state":"{state}",{account}"nextN":1,
                     "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:",
                     "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}},
             "outbox":[{{"localId":"g{id}/0","gestureId":"g{id}","scope":"self/probe","state":"ready","commitOrder":1,
                        "lineage":"{lineage}","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                        "intent":{{"scope":"self/probe","gestureId":"g{id}",
                                  "d":[{{"t":"card","id":"card00{id}","born":"1000:0:r_aaaaaaaaaaaa",
                                        "life":["alive","1000:0:r_aaaaaaaaaaaa"],
                                        "f":{{"title":["{title}","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}]}}"#
    )
}

// Every store with a task of whoever is signed in, John Doe or nobody, beside one Jane Roe left as she signed out. In a browser each heard John's session.
fn devices(remembered_by: RememberedBy, stores: [&str; 3], state: &str) -> Vec<Json> {
    let heard = match remembered_by {
        RememberedBy::EveryStore => {
            r#""meta":{"session":{"id":"first session","account":"John Doe","pushedReplica":null,"state":"held"}},"#
        }
        RememberedBy::TheSeat => "",
    };
    let owner = match state {
        "bound" => "Johns",
        _ => "Nobodys",
    };
    let devices = stores.iter().map(|store| {
        let active = replica("a1", state, &format!("{owner} {store}"));
        let left = replica("b1", "dormant", &format!("Janes {store}"));
        json(&format!(
            r#"{{{heard}"active":"rp_000000000000000000000000000000a1","replicas":[{active},{left}]}}"#
        ))
    });
    devices.collect()
}

fn late_task() -> Json {
    json(
        r#"{"op":"commit","scope":"self/probe","opts":{"gestureId":"late"},"changes":[{"op":"create","t":"card","id":"card0009","f":{"title":"Late task"}}]}"#,
    )
}

// Android notes what a person answered as they sign out. The browser and the iPhone do not.
fn no_note((remembered_by, names): (RememberedBy, [&str; 3])) -> SignOutNote {
    match (remembered_by, names[1]) {
        (RememberedBy::TheSeat, "journal") => SignOutNote::InMemory(None),
        (RememberedBy::TheSeat | RememberedBy::EveryStore, _) => SignOutNote::NotKept,
    }
}

// The stores of a host whose process starts over these devices.
fn opened<'h>(
    replica: &'h Replica,
    (remembered_by, names): (RememberedBy, [&str; 3]),
    devices: &[Json],
    credentials: &[AccountId],
    person: Person,
) -> SeveralStores<'h> {
    let stores = names.iter().zip(devices).map(|(name, device)| {
        let mut host: Box<dyn StepHost + 'h> = replica.open();
        host.request(&StepCall::seed_device(device)).unwrap();
        (StoreName::new(name), host)
    });
    SeveralStores::new(
        remembered_by,
        stores.collect(),
        credentials.to_vec(),
        person,
    )
    .noting_in(no_note((remembered_by, names)))
}

fn signing_in(remembered_by: RememberedBy) -> SignInAs {
    match remembered_by {
        RememberedBy::EveryStore => SignInAs::Session(SessionId::new("first session")),
        RememberedBy::TheSeat => SignInAs::Account(account("John Doe")),
    }
}

// John signs in with work in every store and adds it, or discards it. He signs out and keeps his work, or discards it. His account is deleted. In every host's order, each is cut short before any turn of any store. The next process goes on from where the stores stand, and he does the same again.
#[test]
fn a_change_cut_short_after_any_turn_of_any_store_ends_as_a_whole_one_does() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let johns = [account("John Doe")];
    let answers = [
        (SignInDecision::Add, SignOutAnswer::Keep),
        (SignInDecision::Discard, SignOutAnswer::Discard),
    ];

    let mut turns = Vec::new();
    for host in hosts() {
        let (remembered_by, names) = host;
        for (signing_in, signing_out) in answers {
            let person = Person::new([signing_in; 2], [signing_out; 2]);
            let as_john = AccountChange::SignIn {
                signing_in: self::signing_in(remembered_by),
                question: None,
            };
            let leaves = AccountChange::SignOut {
                account: account("John Doe"),
                answered: None,
            };
            let changes = [
                ("anon", vec![], as_john),
                ("bound", johns.to_vec(), leaves),
                (
                    "bound",
                    johns.to_vec(),
                    AccountChange::Close(account("John Doe")),
                ),
            ];

            for (state, credentials, change) in changes {
                let devices = devices(remembered_by, names, state);
                let open = || opened(&registry, host, &devices, &credentials, person);

                let mut whole = open();
                let ended = whole.play(change.clone()).unwrap();
                assert_eq!(ended, Played::Ended(AccountStep::Done));
                let whole_shown = whole.shown().unwrap();
                turns.push(whole.turns());

                for cut_at in 0..whole.turns() {
                    let mut cut = open().dying_after(cut_at);
                    assert_eq!(cut.play(change.clone()).unwrap(), Played::Cut);

                    let left = cut.devices().unwrap();
                    let is_noted = cut.note().read().unwrap().is_some();
                    let mut next = opened(&registry, host, &left, cut.credentials(), person)
                        .noting_in(cut.note().clone());
                    next.play(AccountChange::Resume).unwrap();
                    let resumed = next.shown().unwrap();
                    if is_noted {
                        assert_eq!(resumed, whole_shown, "cut at {cut_at}");
                    }
                    let ended = next.play(change.clone()).unwrap();
                    let shown = next.shown().unwrap();

                    // Whoever is signed in sees their own work and nobody else's, before the change is asked again and after.
                    for store in resumed.iter().chain(&shown) {
                        let foreign = store.drawn().into_iter().filter(|title| {
                            let owner = title.split(' ').next().unwrap();
                            owner == "Janes" || owner == "Johns" && store.account().is_none()
                        });
                        assert_eq!(foreign.count(), 0, "cut at {cut_at}: {store:?}");
                    }
                    assert_eq!(ended, Played::Ended(AccountStep::Done));

                    // A sign-out nobody noted keeps as it is taken up again, so of what a Discard named a store may hold more, set aside.
                    for (store, whole) in shown.iter().zip(&whole_shown) {
                        assert_eq!(store.account(), whole.account(), "cut at {cut_at}");
                        assert_eq!(store.drawn(), whole.drawn(), "cut at {cut_at}");
                        let lost = whole.held();
                        let lost = lost.iter().filter(|title| !store.held().contains(title));
                        assert_eq!(lost.count(), 0, "cut at {cut_at}: {store:?}");
                    }
                    let is_sign_out = matches!(change, AccountChange::SignOut { .. });
                    if !is_sign_out || *cut.note() != SignOutNote::NotKept {
                        assert_eq!(shown, whole_shown, "cut at {cut_at}");
                    }
                }
            }
        }
    }

    let browser = [9, 18, 9, 9, 18, 9];
    // Android writes its note and takes it away.
    let iphone = [10, 15, 6, 10, 15, 6];
    let android = [10, 17, 6, 10, 17, 6];
    assert_eq!(turns, [browser, iphone, android].concat());
}

// John turns away from a sign-in that was cut short before any turn of any store. On a phone everything it bound is let go of, and what he had made is set aside for him. A browser whose first store is bound is signed in, and the Cancel comes too late.
#[test]
fn a_cancel_after_a_sign_in_cut_short_anywhere_loses_nothing_and_leaves_no_store_half_way() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let person = Person::new([SignInDecision::Add; 2], [SignOutAnswer::Keep; 2]);

    let mut ends = Vec::new();
    for host in hosts() {
        let (remembered_by, names) = host;
        let devices = devices(remembered_by, names, "anon");
        let as_john = AccountChange::SignIn {
            signing_in: signing_in(remembered_by),
            question: None,
        };
        let cancel = AccountChange::CancelSignIn {
            turned_away: signing_in(remembered_by),
            asked: names.map(StoreName::new).to_vec(),
        };
        let mut whole = opened(&registry, host, &devices, &[], person);
        whole.play(as_john.clone()).unwrap();

        for cut_at in 0..whole.turns() {
            let mut cut = opened(&registry, host, &devices, &[], person).dying_after(cut_at);
            cut.play(as_john.clone()).unwrap();
            let ended = cut.living().play(cancel.clone()).unwrap();

            let shown = cut.shown().unwrap();
            for (store, name) in shown.iter().zip(names) {
                let titles = [format!("Janes {name}"), format!("Nobodys {name}")];
                assert_eq!(store.held(), titles, "cut at {cut_at}");
            }
            let signed_in = shown.iter().filter(|store| store.account() == Some("John Doe"));
            ends.push((ended, signed_in.count()));
        }
    }

    let let_go = (Played::Ended(AccountStep::Done), 0);
    let too_late = |stores: usize| (Played::Ended(AccountStep::Overtaken), stores);
    let browser = [vec![let_go.clone(); 7], vec![too_late(1), too_late(2)]].concat();
    let phones = vec![let_go; 20];
    assert_eq!(ends, [browser, phones].concat());
}

// A gesture made in one store before any turn of a change. A person who discards what they were asked of is asked again of what came since, and keeps it then. So it is gone only where the first question counted it.
#[test]
fn work_that_comes_while_an_account_changes_is_discarded_only_once_a_question_counted_it() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let person = Person::new(
        [SignInDecision::Discard, SignInDecision::Add],
        [SignOutAnswer::Discard, SignOutAnswer::Keep],
    );

    for host in hosts() {
        let (remembered_by, names) = host;
        let as_john = AccountChange::SignIn {
            signing_in: signing_in(remembered_by),
            question: None,
        };
        let leaves = AccountChange::SignOut {
            account: account("John Doe"),
            answered: None,
        };

        for (state, change) in [("anon", as_john), ("bound", leaves)] {
            let devices = devices(remembered_by, names, state);
            let open = || opened(&registry, host, &devices, &[account("John Doe")], person);
            let mut whole = open();
            whole.play(change.clone()).unwrap();

            // The turns before the first store is counted: a phone's seat remembers a sign-in, and each store ends its holds as John leaves.
            let before_the_question = match (state, remembered_by) {
                ("bound", _) => names.len(),
                (_, RememberedBy::TheSeat) => 1,
                (_, RememberedBy::EveryStore) => 0,
            };
            for (place, name) in names.iter().enumerate() {
                let mut gone = Vec::new();
                for after_turns in 0..whole.turns() {
                    let late = Arrival::new(after_turns, StoreName::new(name), late_task());
                    let mut stores = open().with_arrival(late);
                    let ended = stores.play(change.clone()).unwrap();
                    assert_eq!(ended, Played::Ended(AccountStep::Done));

                    if !stores.shown().unwrap()[place].held().contains(&"Late task") {
                        gone.push(after_turns);
                    }
                }
                let counted: Vec<usize> = (0..=before_the_question + place).collect();
                assert_eq!(gone, counted, "{state} {name}");
            }
        }
    }
}

// John discards his work and his process dies once the seat has left. What it noted cannot be read by the next one, which says so and asks nobody: what the other stores hold is kept, set aside. Nor is work discarded that a note does not count.
#[test]
fn a_note_that_cannot_be_read_and_work_it_does_not_count_are_kept() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let android = (RememberedBy::TheSeat, ["roadmap", "journal", "gym"]);
    let devices = devices(android.0, android.1, "bound");
    let person = Person::new([SignInDecision::Add; 2], [SignOutAnswer::Discard; 2]);
    let leaves = AccountChange::SignOut {
        account: account("John Doe"),
        answered: None,
    };

    // The holds of three stores end, the three are counted twice, the answer is noted and the seat leaves.
    let johns = [account("John Doe")];
    let mut cut = opened(&registry, android, &devices, &johns, person).dying_after(11);
    assert_eq!(cut.play(leaves).unwrap(), Played::Cut);
    let left = cut.devices().unwrap();
    let noted = cut.note().read().unwrap().unwrap();

    let without_the_gym = noted.replace(
        r#"{"store":"gym","work":["ga1/0"]}"#,
        r#"{"store":"gym","work":[]}"#,
    );
    let notes = ["", "{", r#"{"account":"John Doe"}"#, &without_the_gym];
    let after = notes.map(|note| {
        let noted = SignOutNote::InMemory(Some(note.into()));
        let mut next = opened(&registry, android, &left, &[], person).noting_in(noted);
        let ended = next.play(AccountChange::Resume).unwrap();
        assert_eq!(ended, Played::Ended(AccountStep::Done));
        assert_eq!(*next.note(), SignOutNote::InMemory(None));

        let kept = next.shown().unwrap();
        let kept = kept.iter().map(|store| (store.account().is_some(), store.held().len()));
        (next.unread_notes(), kept.collect::<Vec<(bool, usize)>>())
    });

    assert_eq!(
        &*noted,
        r#"{"account":"John Doe","answer":"discard","counted":[{"store":"roadmap","work":["ga1/0"]},{"store":"journal","work":["ga1/0"]},{"store":"gym","work":["ga1/0"]}]}"#
    );
    let kept = (1, vec![(false, 1), (false, 2), (false, 2)]);
    let gym_kept = (0, vec![(false, 1), (false, 1), (false, 2)]);
    assert_eq!(after, [kept.clone(), kept.clone(), kept, gym_kept]);
}
