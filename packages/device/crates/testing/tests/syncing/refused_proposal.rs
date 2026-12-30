use std::sync::Arc;

use device_ai::ids::CallId;
use device_ai::words::{WordedJson, Words};
use device_app::turn::{End, Lane};
use device_coach::call::AbilityCall;
use device_coach::end::{EndState, TurnEnd};
use device_coach::product::{Abilities, RoundMark, TurnRecords};
use device_coach::told::SeatKind;
use device_gym::coach::gym_turn::{GymTurn, TurnSubject};
use device_gym::coach::profile::GymCoach;
use device_gym::coach::records::chat::Chat;
use device_gym::coach::turn_store::TurnStore;
use device_gym::gym::Gym;
use device_gym::proposals::board::ProposalBoard;
use device_gym::proposals::decision::ProposalStanding;
use device_gym::proposals::sent::{NotApplied, SentDecision};
use device_kit::acts::Held;
use device_kit::clock::PhoneClock;
use device_kit::store::DataPlace;
use product_gym::addresses::AppOrigin;
use product_gym::ids::RoutineId;
use product_gym::proposal::{Outdated, Verdict};
use sync_core::json::Json;
use sync_replica::instance::presence::Presence;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// Coach's turn over the files of a phone, as it asks what waits in the field and proposes three heavy squats.
fn coach_proposes(folder: &Folder, routine: &RoutineId) {
    let place = DataPlace::new(folder.path(), folder.path());
    let gym = Arc::new(Gym::new(&place, Presence::new(true)).unwrap());
    let binding = gym.store().binding().unwrap();
    let store = TurnStore::new(gym, Box::new(PhoneClock::new("first boot")), binding);
    let mut turn = GymTurn::new(
        store,
        Arc::new(GymCoach::new().unwrap()),
        AppOrigin::new("https://example.test"),
        SeatKind::Bound,
        TurnSubject::Draft(Chat::New),
    );

    let call = CallId::new(&"A".repeat(22)).unwrap();
    turn.open().unwrap();
    turn.keep_round(&RoundMark::new(call.clone(), 0), &Words::default()).unwrap();

    let entries = r#"[{"exerciseId":"back-squat","sets":[{"reps":3,"weightKg":100}]}]"#;
    let input = format!(
        r#"{{"id":"prop_1","name":null,"routineId":"{}","summary":"Heavier","entries":{entries},"removes":[]}}"#,
        routine.as_str()
    );
    let said = format!(
        r#"{{"parts":[{{"toolCall":{{"id":"one","name":"propose_routine_change","input":{input}}}}}]}}"#
    );
    let said = WordedJson::new(Json::parse(said.as_bytes()).unwrap());
    let asked = AbilityCall::parsed(&said).unwrap().remove(0);
    turn.run(&asked, &call).unwrap();

    let words = Words::new("Three heavy squats.".to_owned());
    turn.end(&TurnEnd::new(EndState::Completed, words, false, None)).unwrap();
}

fn board(phone: &WholePhone<'_>) -> Held<ProposalBoard> {
    phone.device.gym_proposals().0.unwrap()
}

// Where the one proposal stands, and what the account made of what was said to it.
fn told(phone: &WholePhone<'_>) -> (ProposalStanding, Option<SentDecision>) {
    let board = board(phone);
    let [card] = board.shown().all() else {
        panic!("Coach proposed once");
    };

    (card.standing(), card.sent())
}

// The routine by its name, and in how many sets each movement of it goes.
fn routine(phone: &WholePhone<'_>) -> (String, Vec<Option<usize>>) {
    let gym = phone.gym();
    let routine = &gym.shown().program().routines().all()[0];
    let sets = routine.entries().iter().map(|line| line.targets().sets().map(<[_]>::len));

    (routine.name().as_str().to_owned(), sets.collect())
}

#[test]
fn a_proposal_the_account_does_not_apply_leaves_the_routine_as_it_has_it_and_says_why() {
    let services = Services::new();
    let folders = [
        Folder::new("proposal_first"),
        Folder::new("proposal_second"),
    ];
    let mut first = WholePhone::signed_in(&folders[0], &services);
    first.comes_to_the_front();
    first.makes_routine("Big day");
    first.types_question("Big task?");
    let id = first.gym().shown().program().routines().all()[0].id().clone();
    drop(first);
    coach_proposes(&folders[0], &id);

    let mut first = WholePhone::new(&folders[0], &services);
    first.comes_to_the_front();
    let mut second = WholePhone::signed_in(&folders[1], &services);
    second.comes_to_the_front();
    assert_eq!(told(&second), (ProposalStanding::Waiting, None));

    // The routine changes on one phone, while the other applies what was proposed over it as it was.
    second.down = Some(Lane::Gym);
    first.renames_routine("Small day");
    let shown = board(&second);
    let proposal = shown.shown().all()[0].name().clone();
    let applied = second.device.decide_gym_proposal(&shown, proposal, Verdict::Apply);
    assert_eq!(applied.end(), &End::Done(()));
    second.follow(applied.turn().clone());
    assert_eq!(routine(&second), ("Big day".to_owned(), vec![Some(1)]));
    let unanswered = Some(SentDecision::Unanswered(Verdict::Apply));
    assert_eq!(
        told(&second),
        (ProposalStanding::Decided(Verdict::Apply), unanswered)
    );

    second.down = None;
    second.comes_to_the_front();
    assert_eq!(routine(&second), ("Small day".to_owned(), vec![None]));
    let why = Outdated::RoutineChanged;
    let not_applied = Some(SentDecision::NotApplied(NotApplied::Outdated(why)));
    assert_eq!(
        told(&second),
        (ProposalStanding::Outdated(why), not_applied)
    );
    assert_eq!(told(&first), (ProposalStanding::Outdated(why), None));
}
