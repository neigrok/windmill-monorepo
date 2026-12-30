use std::fs;

use device_account::account_desk::Standstill;
use device_account::ai_answers::AiFeature;
use device_account::closing::NotClosed;
use device_account::event_queue::{Event, EventSource};
use device_account::phone_stores::SignedIn;
use device_account::shell::{Appearance, Room, Shell};
use device_ai::passes::{PassNumber, PassSeat};
use device_app::account::Progress;
use device_app::coach_turn::{CoachTurn, TurnNext};
use device_app::store_on_phone::{StoreOnPhone, Tried};
use device_app::turn::{Lane, Turn};
use device_coach::end::AnswerStanding;
use device_gym::coach::records::chat::Chat;
use device_gym::coach::room::conversation::RoomMessage;
use device_gym::gym::Gym;
use device_gym::refused_change::{RefusedChange, WhyRefused};
use device_journal::journal::Journal;
use device_kit::day::EpochMillis;
use device_kit::store::DataPlace;
use device_roadmap::roadmaps::Roadmaps;
use product_journal::day::Day;
use rusqlite::Connection;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_replica::account_change::change::SignOutAnswer;
use sync_replica::decisions::lifecycle::sign_in::SignInChoice;
use sync_replica::instance::presence::Presence;
use sync_replica::queries::device::DeviceQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::closing_kills::files_with;
use crate::pages::Folder;
use crate::whole_phone::{Reach, Services, WholePhone};

fn john() -> AccountId {
    AccountId::new("John Doe").unwrap()
}

fn rests() -> Progress {
    Progress::Stands(Standstill::Rests)
}

#[derive(Clone)]
struct ReadReplicas;

impl ReadingFunction for ReadReplicas {
    type Answer = Vec<String>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Vec<String>, TurnError> {
        let device = store.read(&DeviceQuery::Stored)?.canonical().into_string();
        let device = Json::parse(device.as_bytes()).unwrap();

        let replicas = device.get("replicas").unwrap().as_array().unwrap().iter();
        let ids = replicas.map(|replica| replica.get("meta").unwrap().get("replica").unwrap());
        Ok(ids.map(|id| id.as_str().unwrap().to_owned()).collect())
    }
}

// The ids that the three stores of a phone write under, of which every service tells phones apart. Nobody else has the stores open.
fn replicas(folder: &Folder) -> Vec<String> {
    let place = DataPlace::new(folder.path(), folder.path());
    let presence = Presence::new(true);
    let roadmap = Roadmaps::new(&place, presence).unwrap();
    let journal = Journal::new(&place, presence).unwrap();
    let gym = Gym::new(&place, presence).unwrap();

    let stores = [roadmap.store(), journal.store(), gym.store()];
    stores.iter().flat_map(|store| store.read(ReadReplicas).unwrap().into_parts().0).collect()
}

fn have_no_replica_in_common(folders: &[&Folder]) -> bool {
    let mut all: Vec<String> = folders.iter().flat_map(|folder| replicas(folder)).collect();
    let count = all.len();
    all.sort();
    all.dedup();

    count >= 3 * folders.len() && all.len() == count
}

// The repetitions of each set of the open workout.
fn sets(phone: &WholePhone<'_>) -> Vec<u32> {
    let gym = phone.gym();
    let open = gym.shown().workout().unwrap().unwrap();
    open.movements()[0].sets().iter().map(|noted| noted.set().reps().count()).collect()
}

fn words(phone: &WholePhone<'_>, day: &str) -> String {
    let journal = phone.device.journal_room().0.unwrap();
    journal.shown().page(Day::new(day).unwrap()).document().body().to_owned()
}

fn question(phone: &WholePhone<'_>) -> Option<String> {
    let field = phone.device.gym_question(Chat::New).0.unwrap();
    field.shown().typed().map(|typed| typed.draft().text().to_owned())
}

// A set that both phones send is there once, and yet the service answers the second of them `invalid`: its rule asks whether a standing set's `completedAt` is written, and not whether it changes (engine.md, A.2). So that phone tells of a refused set that is not missing. The request #1267 mends the rule, and is held until Apple's review of 1.0 is over.
fn why_refused(phone: &WholePhone<'_>) -> Option<WhyRefused> {
    phone.gym().shown().refused().map(RefusedChange::why)
}

fn opens(phone: &WholePhone<'_>) {
    let source = EventSource::new("1.0.0", "7", "android-1.0.0", "test");
    let recorded = phone.device.record(&Event::new("app_opened", vec![]), &source);
    assert_eq!(recorded, Turn::default());
}

// The id its next events go under, where any wait.
fn events_go_under(phone: &WholePhone<'_>) -> Option<String> {
    let batch = phone.device.next_events().0?;
    let body = Json::parse(batch.body().as_bytes()).unwrap();
    Some(body.get("sessionKey").unwrap().as_str().unwrap().to_owned())
}

// It opens as the old phone was left, down to the words that were typed and not sent. From then on each of the two makes its own, and an account that takes them both has all of it once.
#[test]
fn a_phone_set_up_from_a_signed_out_one_opens_with_all_of_it_and_each_goes_on() {
    let services = Services::new();
    let folder = Folder::new("moved_signed_out");
    let mut old = WholePhone::new(&folder, &services);
    old.resumes();
    old.device.keep_introduction_seen();
    old.device.keep_appearance(Appearance::Dark);
    old.device.keep_last_room(Room::Gym);
    old.writes_page("2026-01-02");
    old.makes_routine("Big day");
    old.starts_workout("Big day");
    old.logs_set();
    old.plants_roadmap("# Big roadmap\n\n- Big task\n- Small task\n");
    old.types_question("Big task?");

    let new_folder = folder.copied("moved_signed_out_new");
    let mut new = WholePhone::new(&new_folder, &services);
    assert_eq!(new.resumes(), rests());
    assert_eq!(new.device.signed_in().0, Some(SignedIn::Nobody));
    let as_it_was_left = Shell::new(true, Appearance::Dark, Some(Room::Gym), true);
    assert_eq!(new.device.shell().0, as_it_was_left);
    assert_eq!(new.shown(), old.shown());
    assert_eq!(new.shown()[0], ["2026-01-02"]);
    assert_eq!(sets(&new).len(), 1);
    assert_eq!(question(&new).as_deref(), Some("Big task?"));

    old.logs_set();
    new.logs_set();
    new.writes_page("2026-01-03");
    old.signs_in("John Doe");
    old.comes_to_the_front();
    new.signs_in("John Doe");
    assert_eq!(new.answers(SignInChoice::Add), rests());
    new.comes_to_the_front();
    old.comes_to_the_front();

    for phone in [&old, &new] {
        let [days, routines, titles] = phone.shown();
        assert_eq!(days, ["2026-01-02", "2026-01-03"]);
        assert_eq!(routines, ["Big day"]);
        assert_eq!(titles, ["Big roadmap"]);
        assert_eq!(sets(phone).len(), 3);
    }
    assert_eq!(why_refused(&old), None);
    assert_eq!(why_refused(&new), Some(WhyRefused::Other));
    drop((old, new));
    assert!(have_no_replica_in_common(&[&folder, &new_folder]));
}

// No credential is copied. So the new phone shows all of it by its person's name, and waits for them to sign in again. What the old one had not sent goes from both, and stands once.
#[test]
fn a_phone_set_up_from_a_signed_in_one_shows_all_of_it_and_pauses_until_its_person_signs_in() {
    let services = Services::new();
    let folder = Folder::new("moved_signed_in");
    let mut old = WholePhone::new(&folder, &services);
    old.signs_in("John Doe");
    old.writes_page("2026-01-02");
    old.down = Some(Lane::Gym);
    old.makes_routine("Big day");
    opens(&old);

    let new_folder = folder.copied("moved_signed_in_new");
    let mut new = WholePhone::new(&new_folder, &services);
    new.is_let_in = false;
    assert_eq!(events_go_under(&new), None);
    assert_eq!(new.resumes(), rests());
    let person = WholePhone::person(john());
    let paused = SignedIn::Paused(person.clone());
    assert_eq!(new.device.signed_in().0, Some(paused));
    assert_eq!(new.shown(), old.shown());
    assert_eq!(new.shown()[1], ["Big day"]);

    // Coach answers nobody else on it meanwhile, and takes up what its own person left.
    let nobody = new.device.take_up_gym_coach(PassSeat::Installation);
    let own = new.device.take_up_gym_coach(PassSeat::Account(john()));
    assert!(nobody.0.is_none());
    assert!(own.0.is_some());

    // The event that waited is the old phone's to send, and each of the two goes by an id of its own.
    opens(&new);
    let ids = [&old, &new].map(events_go_under);
    assert!(ids.iter().all(Option::is_some));
    assert_ne!(ids[0], ids[1]);

    new.writes_page("2026-01-03");
    new.is_let_in = true;
    assert_eq!(new.signs_in("John Doe"), rests());
    let signed_in = SignedIn::Account(person);
    assert_eq!(new.device.signed_in().0, Some(signed_in));
    new.comes_to_the_front();
    old.down = None;
    old.comes_to_the_front();
    new.comes_to_the_front();
    assert_eq!(new.shown(), old.shown());
    assert_eq!(new.shown()[0], ["2026-01-02", "2026-01-03"]);
    assert!(services.counts(Lane::Journal).contains(&"page 2".to_owned()));
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);

    new.take_reports();
    drop((old, new));
    assert!(have_no_replica_in_common(&[&folder, &new_folder]));
}

// The old phone went on for a day, and the new one sends what waited in the copy only then. Nothing that was deleted since comes back, nothing older stands over what was written later, and no set is there twice.
#[test]
fn a_copy_that_is_a_day_old_undoes_nothing_that_the_old_phone_did_since() {
    let services = Services::new();
    let folder = Folder::new("moved_late");
    let mut old = WholePhone::new(&folder, &services);
    old.signs_in("John Doe");
    old.down = Some(Lane::Gym);
    old.makes_routine("Big day");
    old.starts_workout("Big day");
    old.logs_set();
    old.logs_set();
    old.makes_routine("Small day");
    assert_eq!(old.device.is_backed_up().0, Some(false));
    let new_folder = folder.copied("moved_late_new");

    old.down = None;
    old.comes_to_the_front();
    assert_eq!(old.device.is_backed_up().0, Some(true));
    old.renames_routine("Biggest day");
    let left = old.shown()[1].iter().find(|name| *name != "Biggest day").unwrap().clone();
    old.deletes_routine(&left);
    old.deletes_set();
    old.corrects_set();
    old.logs_set();
    assert_eq!(old.device.is_backed_up().0, Some(true));
    let done = sets(&old);
    assert_eq!(done.len(), 2);
    let records = services.counts(Lane::Gym);

    let mut new = WholePhone::new(&new_folder, &services);
    new.is_let_in = false;
    assert_eq!(new.resumes(), rests());
    assert_eq!(new.shown()[1], ["Big day", "Small day"]);

    new.is_let_in = true;
    assert_eq!(new.signs_in("John Doe"), rests());
    new.comes_to_the_front();
    old.comes_to_the_front();
    for phone in [&old, &new] {
        assert_eq!(phone.shown()[1], ["Biggest day"]);
        assert_eq!(sets(phone), done);
    }
    assert_eq!(services.counts(Lane::Gym), records);
    assert_eq!(why_refused(&old), None);
    assert_eq!(why_refused(&new), Some(WhyRefused::Other));
}

// Words are joined and never dropped, and no service can tell those of the copy from words that somebody wrote anew. So what the copy had not sent of a page is there once where the page still says it, and beside the page's words where the old phone wrote over it or erased it since (engine.md, 6.11: where the merge must err, words stand twice).
#[test]
fn words_that_the_copy_had_not_sent_join_what_the_page_says_by_now() {
    let services = Services::new();
    let folder = Folder::new("moved_words");
    let mut old = WholePhone::new(&folder, &services);
    old.signs_in("John Doe");
    old.down = Some(Lane::Journal);
    let days = ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04"];
    for day in days {
        old.writes_page(day);
    }
    let new_folder = folder.copied("moved_words_new");

    old.down = None;
    old.comes_to_the_front();
    old.writes_over(days[1], "Big task", "Big task and a small one");
    old.writes_over(days[2], "Big task", "Bigger task");
    old.writes_over(days[3], "Big task", "");

    let mut new = WholePhone::new(&new_folder, &services);
    new.signs_in("John Doe");
    new.comes_to_the_front();
    old.comes_to_the_front();
    let expected = [
        "Big task",
        "Big task and a small one",
        "Bigger task\n\nBig task",
        "Big task",
    ];
    for phone in [&old, &new] {
        assert_eq!(days.map(|day| words(phone, day)), expected);
    }
}

#[test]
fn a_copy_that_is_copied_itself_and_one_that_was_opened_first_are_phones_of_their_own() {
    let services = Services::new();
    let folder = Folder::new("moved_twice");
    let mut first = WholePhone::new(&folder, &services);
    first.resumes();
    first.writes_page("2026-01-02");
    drop(first);

    let unopened = folder.copied("moved_twice_unopened");
    let of_unopened = unopened.copied("moved_twice_of_unopened");
    WholePhone::new(&unopened, &services).writes_page("2026-01-03");
    let of_opened = unopened.copied("moved_twice_of_opened");

    let all = [&folder, &unopened, &of_unopened, &of_opened];
    for folder in all {
        let phone = WholePhone::new(folder, &services);
        assert_eq!(phone.device.signed_in().0, Some(SignedIn::Nobody));
    }
    assert!(have_no_replica_in_common(&all));

    // A start that is none of a copy's changes no id.
    let before = all.map(replicas);
    for folder in all {
        WholePhone::new(folder, &services).resumes();
    }
    assert_eq!(all.map(replicas), before);
}

// The new phone was set up as the deletion was under way, and has no session to look for the account with. It asks for the deletion once in each process: a service that is closing the account says so again, and one that is not closes nothing for a phone without a session.
#[test]
fn a_copy_of_a_phone_that_asked_for_a_deletion_learns_whether_the_account_is_gone() {
    let not_closed = |why: NotClosed| Progress::Stands(Standstill::NotClosed(why));
    for is_closed in [true, false] {
        let services = Services::new();
        let folder = Folder::new(&format!("moved_as_it_closes_{is_closed}"));
        let mut old = WholePhone::new(&folder, &services);
        old.signs_in("John Doe");
        old.writes_page("2026-01-02");
        old.reach = match is_closed {
            true => Reach::AnswerLost,
            false => Reach::Unreached,
        };
        assert_eq!(old.deletes("John Doe"), not_closed(NotClosed::NoAnswer));

        let new_folder = folder.copied(&format!("moved_as_it_closes_{is_closed}_new"));
        let mut new = WholePhone::new(&new_folder, &services);
        services.accounts.asked.borrow_mut().clear();
        new.reach = Reach::Unreached;
        assert_eq!(new.resumes(), not_closed(NotClosed::NoAnswer));
        assert_eq!(new.shown()[0], ["2026-01-02"]);
        new.reach = Reach::Answers;

        if is_closed {
            assert_eq!(new.resumes(), rests());
            assert_eq!(*services.accounts.asked.borrow(), ["delete"]);
            assert_eq!(new.shown(), [vec![], vec![], Vec::<String>::new()]);
            let until = EpochMillis::new(1_802_592_000_000);
            assert_eq!(new.device.closed_until().0, Some(until));
            assert_eq!(new.device.signed_in().0, Some(SignedIn::Nobody));
            continue;
        }

        let paused = SignedIn::Paused(WholePhone::person(john()));
        for _ in 0..3 {
            assert_eq!(new.resumes(), not_closed(NotClosed::Unconfirmed));
            assert_eq!(new.device.signed_in().0, Some(paused.clone()));
        }
        assert_eq!(*services.accounts.asked.borrow(), ["delete"]);
        assert!(!services.accounts.is_closed("John Doe"));
        assert_eq!(new.shown()[0], ["2026-01-02"]);

        drop(new);
        let mut new = WholePhone::new(&new_folder, &services);
        assert_eq!(new.resumes(), not_closed(NotClosed::Unconfirmed));
        assert_eq!(*services.accounts.asked.borrow(), ["delete", "delete"]);
        assert_eq!(new.signs_in("John Doe"), rests());
        assert_eq!(new.shown()[0], ["2026-01-02"]);
    }
}

// The copy was made before the account was deleted, and its person opens it once nothing of the account is left. The same address makes another account then, so the old one is somebody else to this phone: its person keeps or discards what is here of it, by the question of every sign-out, and neither account sees anything of the other.
#[test]
fn a_copy_from_before_the_account_was_erased_lets_its_person_begin_anew() {
    for answer in [SignOutAnswer::Keep, SignOutAnswer::Discard] {
        let services = Services::new();
        let folder = Folder::new(&format!("moved_before_{answer:?}"));
        let mut old = WholePhone::new(&folder, &services);
        old.signs_in("John Doe");
        old.writes_page("2026-01-02");
        old.down = Some(Lane::Gym);
        old.makes_routine("Big day");
        let new_folder = folder.copied(&format!("moved_before_{answer:?}_new"));
        assert_eq!(old.deletes("John Doe"), rests());
        services.accounts.erases_what_it_closed();

        let mut new = WholePhone::new(&new_folder, &services);
        new.is_let_in = false;
        assert_eq!(new.resumes(), rests());
        let paused = SignedIn::Paused(WholePhone::person(john()));
        assert_eq!(new.device.signed_in().0, Some(paused.clone()));
        assert_eq!(new.device.closed_until().0, None);
        let [days, routines, _] = new.shown();
        assert_eq!([days, routines], [["2026-01-02"], ["Big day"]]);

        // John Doe's address has a new account, whose id is another.
        let taken = Progress::Stands(Standstill::Taken(john()));
        assert_eq!(new.signs_in("John Doe again"), taken);
        assert_eq!(new.device.signed_in().0, Some(paused));
        let asks = new.leaves("John Doe");
        assert!(matches!(asks, Progress::Stands(Standstill::AsksToLeave(_))));
        assert_eq!(new.answers_to_leave(answer), rests());
        new.is_let_in = true;
        assert_eq!(new.signs_in("John Doe again"), rests());
        new.comes_to_the_front();
        assert_eq!(new.shown(), [vec![], vec![], Vec::<String>::new()]);
        assert_eq!(services.counts(Lane::Gym), [""; 0]);

        let new_place = new_folder.path().join("stores");
        let his = files_with(&new_place, &["Big day"]);
        assert_eq!(his.is_empty(), answer == SignOutAnswer::Discard);
    }
}

// Nobody opens it with this version, and nothing in it changes. Once a newer version does, it is a copy still.
#[test]
fn a_file_of_a_newer_app_waits_untouched_for_one_and_a_store_set_aside_stays_on_the_old_phone() {
    let services = Services::new();
    let folder = Folder::new("moved_newer");
    let mut old = WholePhone::new(&folder, &services);
    old.device.keep_appearance(Appearance::Dark);
    old.writes_page("2026-01-02");
    drop(old);
    let aside = folder.path().join("set_aside/journal-1");
    fs::create_dir_all(&aside).unwrap();
    fs::write(aside.join("journal.db"), "Original entity").unwrap();

    let new_folder = folder.copied("moved_newer_new");
    let place = DataPlace::new(new_folder.path(), new_folder.path());
    let set_layout = |of: &str, layout: u32| {
        let file = Connection::open(place.store(of)).unwrap();
        file.pragma_update(None, "user_version", layout).unwrap();
        file.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
    };
    set_layout("phone", 2);
    set_layout("journal", 2);
    let held = |of: &str| fs::read(place.store(of)).unwrap();
    let before = ["phone", "journal"].map(held);

    let new = WholePhone::new(&new_folder, &services);
    for store in [StoreOnPhone::Phone, StoreOnPhone::Product(Lane::Journal)] {
        assert_eq!(new.device.try_store(store).0, Tried::Shut);
    }
    assert!(new.device.gym_picture().0.is_some());
    drop(new);
    assert_eq!(["phone", "journal"].map(held), before);
    let guards = ["phone", "journal", "gym"].map(|of| place.guard(of).exists());
    assert_eq!(guards, [false, false, true]);

    set_layout("phone", 1);
    set_layout("journal", 1);
    let new = WholePhone::new(&new_folder, &services);
    assert_eq!(new.device.shell().0.appearance(), Appearance::Dark);
    assert_eq!(new.shown()[0], ["2026-01-02"]);
    assert_eq!(place.has_set_aside("journal"), Ok(false));
    drop(new);
    assert!(have_no_replica_in_common(&[&folder, &new_folder]));
}

// The account holds the turn, so its phone is the one that ends it, and the copy only looks on.
#[test]
fn a_turn_of_somebody_signed_in_is_left_to_the_phone_that_runs_it() {
    let services = Services::new();
    let folder = Folder::new("moved_as_coach_answers");
    let mut old = WholePhone::new(&folder, &services);
    old.signs_in("John Doe");
    old.device.answer_ai(AiFeature::Coach, true);
    let of_john = || PassSeat::Account(john());
    let goes_on = |turn: &CoachTurn| {
        while !matches!(turn.next().0, TurnNext::Sends(_) | TurnNext::Over(_)) {
            turn.step();
            turn.hear_pass(Ok(PassNumber::new(1)));
        }
    };
    goes_on(&old.device.take_up_gym_coach(of_john()).0.unwrap());
    old.types_question("Big task?");
    let field = old.device.gym_question(Chat::New).0.unwrap();
    let turn = old.device.ask_gym_coach(&field, of_john()).0.unwrap();
    goes_on(&turn);
    assert!(matches!(turn.next().0, TurnNext::Sends(_)));

    let new_folder = folder.copied("moved_as_coach_answers_new");
    let mut new = WholePhone::new(&new_folder, &services);
    assert_eq!(new.signs_in("John Doe"), rests());
    goes_on(&new.device.take_up_gym_coach(of_john()).0.unwrap());
    new.comes_to_the_front();
    let list = new.device.gym_conversations().0.unwrap();
    let thread = list.shown().window(0, 1).unwrap()[0].thread().id().clone();
    let read = new.device.gym_conversation(thread).0.unwrap();
    let Some(RoomMessage::Answer(answer)) = read.shown().window(0, 9).unwrap().pop() else {
        panic!("the question has its answer")
    };
    assert_eq!(answer.standing(), AnswerStanding::WorkingElsewhere);
}
