use std::time::Duration;

use device_account::ai_answers::AiFeature;
use device_ai::passes::{PassNumber, PassSeat};
use device_app::coach_turn::{CoachTurn, TurnNext};
use device_app::turn::{End, Lane, Turn};
use device_gym::coach::records::chat::Chat as GymChat;
use device_gym::coach::room::conversation::RoomMessage as GymMessage;
use device_gym::gym::Gym;
use device_kit::store::DataPlace;
use device_roadmap::coach::records::chat_drafts::Chat as RoadmapChat;
use device_roadmap::coach::records::interrupt_stale_turn::ReadRunningAnswers;
use device_roadmap::coach::room::conversation::RoomMessage as RoadmapMessage;
use device_roadmap::roadmaps::Roadmaps;
use sync_core::id::AccountId;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// How the answers of the last conversation of the gym and of the roadmaps stand on a phone.
fn standings(phone: &WholePhone<'_>) -> [String; 2] {
    let list = phone.device.gym_conversations().0.unwrap();
    let thread = list.shown().window(0, 1).unwrap()[0].thread().id().clone();
    let read = phone.device.gym_conversation(thread).0.unwrap();
    let gym = match read.shown().window(0, 9).unwrap().pop() {
        Some(GymMessage::Answer(answer)) => format!("{:?}", answer.standing()),
        Some(GymMessage::Question(_)) | None => panic!("the question has its answer"),
    };

    let list = phone.device.roadmap_conversations(None, None).0.unwrap();
    let thread = list.shown().window(0, 1)[0].row().thread().id().clone();
    let read = phone.device.roadmap_conversation(thread).0.unwrap();
    let roadmap = match read.shown().window(0, 9).pop() {
        Some(RoadmapMessage::Answer(answer)) => format!("{:?}", answer.standing()),
        Some(RoadmapMessage::Question(_)) | None => panic!("the question has its answer"),
    };
    [gym, roadmap]
}

#[test]
fn an_answer_that_its_phone_left_is_ended_by_another_after_half_an_hour_of_the_servers_clock() {
    let services = Services::new();
    let of_john = || PassSeat::Account(AccountId::new("John Doe").unwrap());
    let goes_on = |turn: &CoachTurn| {
        while !matches!(turn.next().0, TurnNext::Sends(_) | TurnNext::Over(_)) {
            turn.step();
            turn.hear_pass(Ok(PassNumber::new(1)));
        }
        matches!(turn.next().0, TurnNext::Sends(_))
    };

    // Its battery is empty before the service has said a word.
    let left_folder = Folder::new("a_phone_that_never_returns");
    let mut left = WholePhone::new(&left_folder, &services);
    left.signs_in("John Doe");
    left.device.answer_ai(AiFeature::Coach, true);
    left.types_question("Big task?");
    let field = left.device.gym_question(GymChat::New).0.unwrap();
    assert!(!goes_on(
        &left.device.take_up_gym_coach(of_john()).0.unwrap()
    ));
    assert!(goes_on(
        &left.device.ask_gym_coach(&field, of_john()).0.unwrap()
    ));
    drop(left);

    let mut left = WholePhone::new(&left_folder, &services);
    let field = left.device.roadmap_question(RoadmapChat::new(None, None)).0.unwrap();
    let kept = left.device.keep_roadmap_question(&field, "Small task?".to_owned(), None);
    assert_eq!(kept.end(), &End::Done(()));
    let field = left.device.roadmap_question(RoadmapChat::new(None, None)).0.unwrap();
    assert!(!goes_on(
        &left.device.take_up_roadmap_coach(of_john()).0.unwrap()
    ));
    assert!(goes_on(
        &left.device.ask_roadmap_coach(&field, None, of_john()).0.unwrap()
    ));
    left.comes_to_the_front();
    drop(left);

    let lanes = [Lane::Journal, Lane::Gym, Lane::Roadmap];
    let ends_none = |phone: &WholePhone<'_>| {
        lanes.iter().all(|lane| phone.device.end_abandoned_turns(*lane) == Turn::default())
    };

    // A minute before, nobody ends it.
    services.go_on(Duration::from_mins(29));
    let early_folder = Folder::new("a_phone_a_minute_early");
    let mut early = WholePhone::new(&early_folder, &services).listening();
    early.signs_in("John Doe");
    early.comes_to_the_front();
    assert_eq!(standings(&early), ["WorkingElsewhere", "WorkingElsewhere"]);
    assert!(ends_none(&early));

    // Afterwards nobody does who does not hear of a change as it is made: their clock may be wrong, and the answer may be older here than it is.
    services.go_on(Duration::from_mins(2));
    let deaf_folder = Folder::new("a_phone_without_word");
    let mut deaf = WholePhone::new(&deaf_folder, &services);
    deaf.signs_in("John Doe");
    deaf.comes_to_the_front();
    assert_eq!(standings(&deaf), ["WorkingElsewhere", "WorkingElsewhere"]);
    assert!(ends_none(&deaf));
    drop(deaf);

    // So it is with one whose own clock says that years have gone by.
    let place = DataPlace::new(deaf_folder.path(), deaf_folder.path());
    let years_later = ClockReading::new(4_000_000_000_000, 0, "first boot");
    let gym = Gym::new(&place, Presence::new(true)).unwrap();
    let ends = gym.running_answers(years_later.clone()).unwrap().into_parts().0.unwrap();
    assert_eq!(ends.shown().len(), 0);
    let roadmaps = Roadmaps::new(&place, Presence::new(true)).unwrap();
    let read = ReadRunningAnswers::new(years_later);
    let ends = roadmaps.store().read(read).unwrap().into_parts().0.unwrap();
    assert_eq!(ends.shown().len(), 0);
    drop((gym, roadmaps));

    // Whoever does ends it once, for all of the person's phones.
    let folder = Folder::new("a_phone_that_listens");
    let mut phone = WholePhone::new(&folder, &services).listening();
    phone.signs_in("John Doe");
    phone.comes_to_the_front();
    assert_eq!(standings(&phone), ["WorkingElsewhere", "WorkingElsewhere"]);
    for lane in lanes {
        let ended = phone.device.end_abandoned_turns(lane);
        phone.follow(ended);
    }
    assert_eq!(standings(&phone), ["Interrupted", "Interrupted"]);
    assert!(ends_none(&phone));

    let mut deaf = WholePhone::new(&deaf_folder, &services);
    deaf.comes_to_the_front();
    assert_eq!(standings(&deaf), ["Interrupted", "Interrupted"]);
}
