use std::sync::Arc;
use std::thread;
use std::time::Duration;

use device_account::ai_answers::AiFeature;
use device_ai::passes::{PassNumber, PassSeat};
use device_app::coach_turn::{CoachTurn, TurnNext};
use device_app::service_line::SentCall;
use device_app::turn::Turn;
use device_gym::coach::link_call::LinkCall;
use device_gym::coach::records::chat::Chat;
use device_gym::coach::room::conversation::RoomMessage;
use device_kit::service_call::{CallFault, ServiceAnswer};
use product_gym::ids::WorkoutId;
use sync_core::id::AccountId;
use sync_core::json::Json;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// What there is to do for a turn once its store and its pass are seen to.
fn next(turn: &CoachTurn) -> TurnNext {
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

fn sent(turn: &CoachTurn) -> SentCall {
    match next(turn) {
        TurnNext::Sends(sent) => sent,
        TurnNext::Steps
        | TurnNext::NeedsPass { .. }
        | TurnNext::Asks(_)
        | TurnNext::Waits
        | TurnNext::Over(_) => unreachable!("the model is asked"),
    }
}

fn asked_link(turn: &CoachTurn) -> LinkCall {
    match next(turn) {
        TurnNext::Asks(link) => link,
        TurnNext::Steps
        | TurnNext::NeedsPass { .. }
        | TurnNext::Sends(_)
        | TurnNext::Waits
        | TurnNext::Over(_) => unreachable!("the gym's service is asked"),
    }
}

fn hears(turn: &CoachTurn, answer: Option<(u16, &str)>) -> (Option<CallFault>, Turn) {
    let answer = answer.map(|(status, body)| (status, body.as_bytes()));

    turn.hear_link(ServiceAnswer::new(answer))
}

// John asks for a link, and the model answers with a few words and these calls, each an ability and its workout.
fn calling(phone: &mut WholePhone<'_>, calls: &[(&str, &str)]) -> Arc<CoachTurn> {
    let of_john = || PassSeat::Account(AccountId::new("John Doe").unwrap());
    phone.device.answer_ai(AiFeature::Coach, true);
    phone.types_question("A link, please?");
    next(&phone.device.take_up_gym_coach(of_john()).0.unwrap());
    let field = phone.device.gym_question(Chat::New).0.unwrap();
    let turn = phone.device.ask_gym_coach(&field, of_john()).0.unwrap();

    let parts = calls.iter().zip(1..).map(|((ability, workout), id)| {
        format!(r#"{{"toolCall":{{"id":"{id}","input":{{"sessionId":"{workout}"}},"name":"{ability}"}}}}"#)
    });
    let parts = parts.collect::<Vec<String>>().join(",");
    let sent = sent(&turn);
    let call = sent.path().split('/').nth(3).unwrap();
    let started = format!(r#"{{"callId":"{call}","maxTokens":2000,"served":"medium"}}"#);
    let words = r#"{"delta":"One moment."}"#;
    let ended = format!(
        r#"{{"allowance":null,"charged":"0","message":{{"carry":"opaque","parts":[{{"text":"One moment."}},{parts}],"role":"assistant"}},"stop":"tool_calls"}}"#
    );
    let events = [
        ("started", started.as_str()),
        ("text", words),
        ("ended", &ended),
    ];
    let events = events.iter().zip(1..);
    let events =
        events.map(|((name, data), id)| format!("id: {id}\nevent: {name}\ndata: {data}\n\n"));
    let events = events.collect::<String>();
    turn.begin_answer(200, "text/event-stream");
    turn.hear_bytes(events.as_bytes());
    turn.end_answer();
    turn
}

// The steps of the answer in the last conversation, and how it stands.
fn steps(phone: &WholePhone<'_>) -> (Vec<String>, String) {
    let list = phone.device.gym_conversations().0.unwrap();
    let thread = list.shown().window(0, 1).unwrap()[0].thread().id().clone();
    let read = phone.device.gym_conversation(thread).0.unwrap();
    let Some(RoomMessage::Answer(answer)) = read.shown().window(0, 9).unwrap().pop() else {
        panic!("the question has its answer");
    };
    let calls = answer.message().calls().unwrap();
    let steps = calls.all().iter();
    let steps = steps.map(|call| format!("{} {}", call.name(), call.outcome().name()));

    (steps.collect(), format!("{:?}", answer.standing()))
}

#[test]
fn coach_reads_an_address_only_where_the_service_made_a_link_and_every_phone_shows_what_it_did() {
    let services = Services::new();
    let folder = Folder::new("coach_shares");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    let turn = calling(
        &mut phone,
        &[
            ("share_session", "big-workout"),
            ("share_session", "not-sent-yet"),
            ("share_session", "small-workout"),
            ("revoke_share", "big-workout"),
        ],
    );

    let big = || WorkoutId::new("big-workout").unwrap();
    let made = r#"{"token":"0123abcd","url":"https://windmill.works/#/gym/shared/0123abcd","expiresAt":1802592000000}"#;
    assert!(asked_link(&turn) == LinkCall::Make(big()));
    assert_eq!(hears(&turn, Some((200, made))).0, None);
    assert_eq!(hears(&turn, Some((200, made))).1.changed(), []);

    asked_link(&turn);
    let unknown = hears(&turn, Some((404, r#"{"code":"unknown-record"}"#))).0;
    asked_link(&turn);
    let unanswered = hears(&turn, None).0;
    let faults = [CallFault::Refused, CallFault::NoAnswer].map(Some);
    assert_eq!([unknown, unanswered], faults);

    assert!(asked_link(&turn) == LinkCall::End(big()));
    assert_eq!(hears(&turn, Some((204, ""))).0, None);

    let read = Json::parse(sent(&turn).body()).unwrap();
    let messages = read.get("messages").and_then(Json::as_array).unwrap();
    let results = messages.last().and_then(|said| said.get("results")).unwrap();
    let results = results.as_array().unwrap().iter();
    let results = results.map(|result| result.get("content").and_then(Json::as_str).unwrap());
    assert_eq!(
        results.collect::<Vec<&str>>(),
        [
            r#"{"expiresAt":1802592000000,"token":"0123abcd","url":"https://windmill.works/#/gym/shared/0123abcd"}"#,
            r#"{"code":"refused","message":""}"#,
            r#"{"code":"refused","message":""}"#,
            r#"{"revoked":true,"sessionId":"big-workout"}"#,
        ]
    );

    phone.comes_to_the_front();
    let other_folder = Folder::new("coach_shares_elsewhere");
    let mut other = WholePhone::new(&other_folder, &services);
    other.signs_in("John Doe");
    other.comes_to_the_front();
    let shown = [
        "share_session ok",
        "share_session refused",
        "share_session refused",
        "revoke_share ok",
    ];
    assert_eq!(steps(&phone).0, shown);
    assert_eq!(steps(&other).0, shown);
}

#[test]
fn an_answer_of_the_service_is_heard_though_words_are_due_that_nobody_has_shown_yet() {
    let services = Services::new();
    let folder = Folder::new("coach_shares_late");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    let turn = calling(&mut phone, &[("revoke_share", "big-workout")]);

    asked_link(&turn);
    thread::sleep(Duration::from_millis(turn.shows_in().unwrap_or(0)));
    assert_eq!(turn.shows_in().unwrap_or(0), 0);
    assert_eq!(hears(&turn, None).0, Some(CallFault::NoAnswer));

    sent(&turn);
    assert_eq!(steps(&phone).0, ["revoke_share refused"]);
}

#[test]
fn a_link_on_its_way_is_written_down_after_stop_and_not_once_the_phone_changes_hands() {
    let made = r#"{"token":"0123abcd","url":"https://windmill.works/#/gym/shared/0123abcd","expiresAt":1802592000000}"#;
    let calls = [
        ("share_session", "big-workout"),
        ("share_session", "small-workout"),
    ];
    let services = Services::new();

    let folder = Folder::new("coach_shares_stopped");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    let stopped = calling(&mut phone, &calls);
    asked_link(&stopped);
    stopped.stop();
    asked_link(&stopped);
    hears(&stopped, Some((200, made)));
    assert!(matches!(next(&stopped), TurnNext::Over(_)));
    assert_eq!(
        steps(&phone),
        (vec!["share_session ok".to_owned()], "Stopped".to_owned())
    );

    let folder = Folder::new("coach_shares_left");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    let left = calling(&mut phone, &calls);
    asked_link(&left);
    left.change_seat();
    assert_eq!(hears(&left, Some((200, made))).1.changed(), []);
    assert!(matches!(next(&left), TurnNext::Over(_)));
    assert_eq!(steps(&phone), (vec![], "Interrupted".to_owned()));
}
