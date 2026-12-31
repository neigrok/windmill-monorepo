use std::fs;
use std::path::Path;
use std::sync::{Arc, Barrier};
use std::thread;

use device_account::ai_answers::AiFeature;
use device_account::person::Person;
use device_account::phone_file::PhoneFile;
use device_ai::doors::DoorFault;
use device_ai::passes::{PassNumber, PassSeat};
use device_ai::refusals::PassRefusal;
use device_app::account::Progress;
use device_app::coach_turn::{CoachAsk, CoachTurn, TurnNext};
use device_app::device::{Device, DeviceStart};
use device_app::report::{CallName, Cause, Report};
use device_app::service_line::SentCall;
use device_app::turn::Lane;
use device_coach::end::TurnOver;
use device_kit::day::EpochMillis;
use device_kit::store::DataPlace;
use device_kit::syncing::orders::Heard;
use sync_core::id::AccountId;
use sync_replica::account_change::answered_sign_out::AnsweredSignOut;
use sync_replica::account_change::change::SignOutAnswer;
use sync_replica::instance::presence::Presence;

use crate::kept::KeptProduct;
use crate::kills::{Folder, Life, Script, hear_reply, profile};
use crate::wire;

// One process of the app on a phone where Coach is on, with a question typed in its field when the phone is new.
struct Process {
    device: Device,
    product: KeptProduct,
    life: Arc<Life>,
}

impl Process {
    fn new(folder: &Folder) -> Process {
        let life = Life::new(&folder.0, None);
        let product = KeptProduct::new(&folder.0.join("coach"), &life);
        if !product.held().is_seeded() {
            product.seed();
        }

        let place = DataPlace::new(&folder.0, &folder.0);
        let zones = Path::new("/usr/share/zoneinfo");
        let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", zones);
        let device = Device::new(&place, &start);
        device.answer_ai(AiFeature::Coach, true);
        Process {
            device,
            product,
            life,
        }
    }

    fn coach(&self, seat: PassSeat) -> CoachAsk {
        CoachAsk::new(Box::new(self.product.clone()), profile(), seat)
    }

    fn take_up(&self) -> Option<Arc<CoachTurn>> {
        self.device.take_up_coach(self.coach(PassSeat::Installation))
    }

    fn ask(&self) -> Option<Arc<CoachTurn>> {
        self.device.ask_coach(self.coach(PassSeat::Installation))
    }

    // A question whose words are about to leave.
    fn sending(&self) -> (Arc<CoachTurn>, SentCall) {
        run(&self.take_up().unwrap(), &self.life);
        let turn = self.ask().unwrap();

        match go_on(&turn) {
            TurnNext::Sends(sent) => (turn, sent),
            TurnNext::Steps
            | TurnNext::NeedsPass { .. }
            | TurnNext::Asks(_)
            | TurnNext::Waits
            | TurnNext::Over(_) => {
                unreachable!("the words leave")
            }
        }
    }
}

// All that needs no service.
pub fn go_on(turn: &CoachTurn) -> TurnNext {
    loop {
        match turn.next().0 {
            TurnNext::Steps => {
                turn.step();
            }
            TurnNext::NeedsPass { .. } => {
                turn.hear_pass(Ok(PassNumber::new(1)));
            }
            next @ (TurnNext::Sends(_)
            | TurnNext::Asks(_)
            | TurnNext::Waits
            | TurnNext::Over(_)) => return next,
        }
    }
}

fn run(turn: &CoachTurn, life: &Life) -> TurnOver {
    loop {
        match go_on(turn) {
            TurnNext::Over(over) => return over,
            TurnNext::Sends(sent) => {
                hear_reply(turn, Script::TwoRounds.reply(life, &sent), || {});
            }
            TurnNext::Steps | TurnNext::NeedsPass { .. } | TurnNext::Asks(_) | TurnNext::Waits => {
                unreachable!("nothing breaks")
            }
        }
    }
}

fn john() -> AccountId {
    AccountId::new("John Doe").unwrap()
}

#[test]
fn what_a_process_left_is_taken_up_by_one_of_all_who_come_for_it_and_before_a_new_question() {
    let folder = Folder::new("one_of_all");
    let (left, sent) = {
        let process = Process::new(&folder);
        let (_, sent) = process.sending();
        // The service takes the words, and nobody is left to read its answer.
        Script::TwoRounds.reply(&process.life, &sent);
        (process.product.held().told(), sent)
    };
    assert_eq!(left, r#"running """#);

    let process = Process::new(&folder);
    assert!(process.ask().is_none());
    let gate = Barrier::new(8);
    let taken: Vec<Arc<CoachTurn>> = thread::scope(|scope| {
        let comers: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    gate.wait();
                    process.take_up()
                })
            })
            .collect();
        comers.into_iter().filter_map(|comer| comer.join().unwrap()).collect()
    });

    assert_eq!(taken.len(), 1);
    assert!(process.ask().is_none());
    run(&taken[0], &process.life);
    assert!(process.take_up().is_none());
    assert_eq!(process.product.held().told(), r#"interrupted "One ""#);
    let asked = process.life.ledger();
    let read = format!("GET {}", sent.path().split('/').nth(3).unwrap());
    assert_eq!(asked[asked.len() - 2..], [read, "sweep".to_owned()]);
}

#[test]
fn what_an_account_left_waits_for_it_while_nobody_is_signed_in() {
    let folder = Folder::new("nobody");
    Process::new(&folder).sending();
    let process = Process::new(&folder);
    let before = process.life.ledger();

    let of_john = process.coach(PassSeat::Account(john()));
    assert!(process.device.take_up_coach(of_john).is_none());
    let of_john = process.coach(PassSeat::Account(john()));
    assert!(process.device.ask_coach(of_john).is_none());

    assert_eq!(process.life.ledger(), before);
    assert_eq!(process.product.held().told(), r#"running """#);
}

#[test]
fn a_change_of_account_ends_the_turn_before_it_goes_on() {
    let folder = Folder::new("seat");
    let process = Process::new(&folder);
    let (turn, sent) = process.sending();
    let mut parts = Script::TwoRounds.reply(&process.life, &sent).begin(&turn);
    let rest = parts.split_off(2);
    for part in parts {
        wire::hear(&turn, &part);
    }

    // They came within a second of the round's beginning, so they still wait.
    assert_eq!(process.product.held().told(), r#"running """#);

    let person = Person::new(john(), "John", "john@example.com");
    let (progress, turned) = process.device.begin_sign_in(person, &[john()]);
    assert!(matches!(progress, Progress::Stands(_)));
    assert!(turned.changed().contains(&Lane::Roadmap));
    assert_eq!(process.product.held().told(), r#"interrupted "One ""#);
    assert!(!process.product.held().has_mark());

    // The first byte that still comes of the answer is not listened to, and nobody goes on for the one who is leaving.
    assert!(turn.hear_bytes(&rest[0][..1]).0);
    assert!(matches!(
        turn.next().0,
        TurnNext::Over(TurnOver::Recorded(_))
    ));
    assert_eq!(process.product.held().effects, [""; 0]);
    assert!(process.ask().is_none());
}

#[test]
fn an_app_that_starts_again_with_the_same_account_leaves_the_turn_alone() {
    let folder = Folder::new("same_account");
    let process = Process::new(&folder);
    let (turn, sent) = process.sending();

    process.device.resume_account(&[]);

    hear_reply(&turn, Script::TwoRounds.reply(&process.life, &sent), || {});
    run(&turn, &process.life);
    assert_eq!(
        process.product.held().told(),
        r#"completed "One Two three""#
    );
}

#[test]
fn a_sign_out_that_was_answered_before_a_kill_ends_the_turn_that_the_next_process_took_up() {
    let folder = Folder::new("answered_sign_out");
    Process::new(&folder).sending();

    let place = DataPlace::new(&folder.0, &folder.0);
    let phone = PhoneFile::new(&place).unwrap();
    let answered = AnsweredSignOut::new(john(), SignOutAnswer::Keep, vec![]);
    phone.keep_answered_sign_out(&answered).unwrap();
    drop(phone);

    let process = Process::new(&folder);
    let turn = process.take_up().unwrap();
    go_on(&turn);
    process.device.resume_account(&[john()]);

    assert!(matches!(
        turn.next().0,
        TurnNext::Over(TurnOver::Recorded(_))
    ));
    assert_eq!(process.product.held().told(), r#"interrupted """#);
}

#[test]
fn a_deletion_of_the_account_ends_the_turn_before_its_service_is_asked() {
    let folder = Folder::new("deletion");
    let process = Process::new(&folder);
    let (turn, _) = process.sending();

    process.device.begin_closing(john(), &[john()]);

    assert!(matches!(
        turn.next().0,
        TurnNext::Over(TurnOver::Recorded(_))
    ));
    assert_eq!(process.product.held().told(), r#"interrupted """#);
}

#[test]
fn a_deletion_that_a_process_left_ends_the_turn_that_the_next_one_took_up() {
    for is_confirmed in [false, true] {
        let folder = Folder::new(&format!("left_deletion_{is_confirmed}"));
        Process::new(&folder).sending();

        let phone = PhoneFile::new(&DataPlace::new(&folder.0, &folder.0)).unwrap();
        match is_confirmed {
            true => phone.keep_closed(&john(), EpochMillis::new(1_000)).unwrap(),
            false => phone.keep_asked_closing(&john()).unwrap(),
        }
        drop(phone);

        let process = Process::new(&folder);
        let turn = process.take_up().unwrap();
        go_on(&turn);
        process.device.resume_account(&[john()]);

        assert!(matches!(
            turn.next().0,
            TurnNext::Over(TurnOver::Recorded(_))
        ));
        assert_eq!(process.product.held().told(), r#"interrupted """#);
    }
}

#[test]
fn a_question_goes_back_to_its_field_only_while_the_phone_has_no_network() {
    for (name, comes_back) in [("no_network", false), ("network_back", true)] {
        let folder = Folder::new(name);
        let process = Process::new(&folder);
        run(&process.take_up().unwrap(), &process.life);

        process.device.hear(Lane::Journal, Heard::NetworkGone);
        if comes_back {
            process.device.hear(Lane::Journal, Heard::NetworkBack);
        }
        run(&process.ask().unwrap(), &process.life);

        let asked = process.life.ledger().iter().any(|line| line.starts_with("PUT "));
        let told = process.product.held().told();
        match comes_back {
            true => assert_eq!((asked, &*told), (true, r#"completed "One Two three""#)),
            false => assert_eq!((asked, &*told), (false, "draft")),
        }
    }
}

#[test]
fn an_answer_is_read_on_after_stop_and_its_abilities_stay_undone() {
    let folder = Folder::new("stop");
    let process = Process::new(&folder);
    let (turn, sent) = process.sending();

    turn.stop();
    turn.wake();
    hear_reply(&turn, Script::TwoRounds.reply(&process.life, &sent), || {});
    run(&turn, &process.life);

    let held = process.product.held();
    assert_eq!(held.told(), r#"stopped "One ""#);
    assert_eq!(held.effects, [""; 0]);
}

#[test]
fn a_question_goes_back_to_its_field_once_coach_is_turned_off() {
    let folder = Folder::new("turned_off");
    let process = Process::new(&folder);
    run(&process.take_up().unwrap(), &process.life);
    let turn = process.ask().unwrap();
    turn.step();
    assert_eq!(process.product.held().told(), r#"running """#);

    process.device.answer_ai(AiFeature::Coach, false);

    run(&turn, &process.life);
    assert_eq!(process.product.held().told(), "draft");
    assert_eq!(process.life.ledger(), ["sweep"]);
}

#[test]
fn the_next_question_waits_until_the_pictures_that_nothing_names_are_let_go_of() {
    let folder = Folder::new("sweeps");
    let process = Process::new(&folder);
    let left = process.take_up().unwrap();

    left.step();
    assert_eq!(left.over(), None);
    assert!(process.ask().is_none());

    left.step();
    assert_eq!(left.over(), Some(TurnOver::Gone));
    assert_eq!(process.life.ledger(), ["sweep"]);
    assert!(process.ask().is_some());
}

#[test]
fn a_pass_that_is_refused_through_a_fault_of_ours_is_reported_and_any_other_refusal_is_not() {
    let told = [PassRefusal::InvalidRequest, PassRefusal::RateLimited].map(|refusal| {
        let folder = Folder::new(refusal.code());
        let process = Process::new(&folder);
        run(&process.take_up().unwrap(), &process.life);
        let turn = process.ask().unwrap();
        while let TurnNext::Steps = turn.next().0 {
            turn.step();
        }

        turn.hear_pass(Err(DoorFault::Refused(refusal))).reports().to_vec()
    });

    let fault = Report::new(CallName::new("coach.hear_pass"), Cause::word("ai-pass"));
    assert_eq!(told, [vec![fault], vec![]]);
}

#[test]
fn an_ability_that_panics_ends_the_turn_and_is_told_by_its_place_alone() {
    let folder = Folder::new("panics");
    let process = Process::new(&folder);
    let (turn, sent) = process.sending();
    hear_reply(&turn, Script::TwoRounds.reply(&process.life, &sent), || {});

    // The ability writes a line into the ledger, which is no file any more.
    fs::remove_file(folder.0.join("ledger")).unwrap();
    fs::create_dir(folder.0.join("ledger")).unwrap();
    let mut reports = vec![];
    while let TurnNext::Steps = turn.next().0 {
        reports.extend(turn.step().reports().to_vec());
    }

    let told = reports.iter().map(|report| (report.call().as_str(), report.cause()));
    let told: Vec<_> = told.collect();
    assert!(
        matches!(told[..], [("coach.step", Cause::Panic(Some(_)))]),
        "{told:?}"
    );
    assert_eq!(process.product.held().told(), r#"failed "One ""#);
    assert_eq!(process.product.held().effects, [""; 0]);
}

#[test]
fn a_turn_whose_end_the_store_refused_is_taken_up_before_the_next_question() {
    let folder = Folder::new("refused-end");
    let process = Process::new(&folder);
    run(&process.take_up().unwrap(), &process.life);
    let asked = process.ask().unwrap();

    process.product.refuse_next_end();
    assert!(matches!(
        run(&asked, &process.life),
        TurnOver::Unrecorded(_)
    ));
    assert!(process.product.held().told().starts_with("running"));
    assert!(process.ask().is_none());

    let left = process.take_up().unwrap();
    assert!(matches!(run(&left, &process.life), TurnOver::Recorded(_)));
    assert!(process.product.held().told().starts_with("completed"));
    assert!(process.take_up().is_none());
    assert!(process.ask().is_some());
}
