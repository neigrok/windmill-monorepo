use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;

use device_ai::ids::{CallId, PictureId};
use device_ai::refusals::{CallRefusal, PassRefusal};
use device_ai::service::{
    AnswerEnd, Ask, MediaType, Picture, Said, ServiceEvent, ServiceHeard, Stop,
};
use device_ai::words::{WordedJson, Words};
use device_coach::call::{AbilityCall, AbilityRefusal, AbilityResult};
use device_coach::end::{TurnEnd, TurnOver};
use device_coach::product::{
    Abilities, DraftRow, MarkedTurn, OpenedTurn, ProductFailure, ProductRule, Question, Ran,
    RoundMark, TurnRecords,
};
use device_coach::profile::Profile;
use device_coach::told::{SeatKind, Told};
use device_coach::turn::{Heard, Next, Turn};
use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::phone::Phone;

fn words(text: &str) -> Words {
    Words::new(text.to_owned())
}

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

fn profile() -> Json {
    json(
        r#"{
            "name": "test.coach", "version": 1, "label": "test", "system": ["Be useful."], "model": "small", "effort": "low",
            "output": { "maxTokens": 100, "minTokens": null },
            "limits": { "modelCalls": 2, "abilityCalls": 4, "writes": 4 },
            "firstContent": { "historyPrefix": "", "contextPrefix": "", "questionPrefix": "", "emptyQuestion": "Look." },
            "tools": [{ "name": "write", "description": "write", "input": {}, "countsAsWrite": true }],
            "groups": [{ "name": "write", "tools": ["write"], "maxSuccesses": 2, "code": "two-writes" }], "refusals": { "load-floor": "Too light." }
        }"#,
    )
}

// A product that writes down what it is asked for, and fails where a test says so.
#[derive(Default)]
struct Desk {
    calls: Vec<String>,
    fails: Option<(&'static str, ProductFailure)>,
    panics: Option<&'static str>,
    runs_elsewhere: bool,
    // The ability call that the product runs and refuses.
    refuses: Option<&'static str>,
    pictures: Vec<Picture>,
    marked: Option<MarkedTurn>,
}

impl Desk {
    fn called(&mut self, name: &str, with: &str) -> Result<(), ProductFailure> {
        self.calls.push(format!("{name} {with}").trim().to_owned());

        assert_ne!(self.panics, Some(name), "the product panics");
        match self.fails.filter(|(failing, _)| *failing == name) {
            Some((_, failure)) => Err(failure),
            None => Ok(()),
        }
    }
}

impl TurnRecords for Desk {
    fn open(&mut self) -> Result<OpenedTurn, ProductFailure> {
        self.called("open", "")?;
        let question = Question::new(words("Big task?"), self.pictures.clone());
        Ok(OpenedTurn::new(question, words(""), Vec::new()))
    }

    fn recover(&mut self) -> Result<Option<MarkedTurn>, ProductFailure> {
        self.called("recover", "")?;
        Ok(self.marked.clone())
    }

    fn keep_round(&mut self, round: &RoundMark, text: &Words) -> Result<(), ProductFailure> {
        let round = format!("{:.1} {}", round.call().as_str(), round.bytes_before());
        self.called("keep", &format!("{round} '{}'", text.as_str()))
    }

    fn show(&mut self, text: &Words) -> Result<(), ProductFailure> {
        self.called("show", &format!("'{}'", text.as_str()))
    }

    fn end(&mut self, end: &TurnEnd) -> Result<TurnEnd, ProductFailure> {
        self.called("end", &told_end(end))?;
        Ok(end.clone())
    }

    fn withdraw(&mut self, question: &Question) -> Result<DraftRow, ProductFailure> {
        let pictures = question.pictures().len();
        self.called(
            "withdraw",
            &format!("'{}' {pictures}", question.words().as_str()),
        )?;
        Ok(DraftRow::new("draft"))
    }
}

impl Abilities for Desk {
    fn check(
        &mut self,
        rule: ProductRule,
        call: &AbilityCall,
    ) -> Result<Option<AbilityRefusal>, ProductFailure> {
        self.called("check", &format!("{rule:?} {}", call.id()))?;
        Ok(None)
    }

    fn run(&mut self, call: &AbilityCall, asked_in: &CallId) -> Result<Ran, ProductFailure> {
        self.called("run", &format!("{} of {:.1}", call.id(), asked_in.as_str()))?;
        if self.refuses == Some(call.id()) {
            return Ok(Ran::Answered(AbilityResult::Refused(AbilityRefusal::new(
                "load-floor",
            ))));
        }
        match self.runs_elsewhere {
            true => Ok(Ran::Elsewhere),
            false => Ok(Ran::Answered(AbilityResult::Done(words("made")))),
        }
    }
}

#[test]
fn a_refusal_says_what_it_is_about_only_by_a_code_the_profile_knows() {
    let profile = Profile::new(&profile()).unwrap();
    let read = |code: &str| {
        let refusal = AbilityRefusal::new(code).with_about("first").with_place(2);
        Canonical::new(&profile.refusal(&refusal)).into_string()
    };

    let told = ["load-floor", "a code of nobody's"].map(read);

    assert_eq!(
        told,
        [
            r#"{"at":2,"code":"load-floor","id":"first","message":"Too light."}"#,
            r#"{"code":"product-refused","message":"product-refused"}"#,
        ]
    );
}

fn told_end(end: &TurnEnd) -> String {
    let code = end.code().map_or("-", |code| code.text());
    format!("{} {code} '{}'", end.state().name(), end.text().as_str())
}

// A turn, its phone and its product, taken from one thing it asks for to the next.
struct Scene {
    phone: Phone,
    desk: Desk,
    turn: Turn,
    now: u64,
    number: u64,
}

impl Scene {
    fn new(desk: Desk) -> Scene {
        Scene::with_turn(Phone::new(true), desk, Turn::new)
    }

    fn recovered(marked: MarkedTurn) -> Scene {
        let marked = Some(marked);
        let desk = Desk {
            marked,
            ..Desk::default()
        };
        Scene::with_turn(Phone::new(true), desk, Turn::recovered)
    }

    fn with_turn(
        phone: Phone,
        desk: Desk,
        made: fn(Arc<Profile>, SeatKind, device_coach::turn::TurnPorts, u64) -> Turn,
    ) -> Scene {
        let profile = Arc::new(Profile::new(&profile()).unwrap());
        let ports = phone.ports(vec![Scene::call("A"), Scene::call("B")]);
        Scene {
            turn: made(profile, SeatKind::Bound, ports, 0),
            phone,
            desk,
            now: 0,
            number: 0,
        }
    }

    fn call(letter: &str) -> CallId {
        CallId::new(&letter.repeat(22)).unwrap()
    }

    // Takes every step there is, and says what the turn asks for then.
    fn next(&mut self) -> String {
        loop {
            match self.turn.next(self.now) {
                Next::Step(_) => {}
                Next::Wait { until } => return format!("wait until {until}"),
                Next::Elsewhere => return "elsewhere".to_owned(),
                Next::Ask { number, ask, .. } => {
                    self.number = number;
                    return match ask {
                        Ask::Pass { is_renewed: false } => "pass".to_owned(),
                        Ask::Pass { is_renewed: true } => "new pass".to_owned(),
                        Ask::Picture(_) => "picture".to_owned(),
                        Ask::Words(leaving) => format!("words {:.1}", leaving.call().as_str()),
                        Ask::Answer { call, after } => {
                            format!("answer {:.1} after {after:?}", call.as_str())
                        }
                    };
                }
                Next::Over(over) => {
                    return match over {
                        TurnOver::Recorded(end) => format!("recorded {}", told_end(end)),
                        TurnOver::Unrecorded(end) => format!("unrecorded {}", told_end(end)),
                        TurnOver::Withdrawn { why, question } => {
                            format!("withdrawn {} to {}", told_end(why), question.key())
                        }
                        TurnOver::Gone => "gone".to_owned(),
                    };
                }
            }
            self.turn.step(&mut self.desk, self.now);
        }
    }

    fn hear(&mut self, heard: Heard) -> String {
        self.turn.hear(heard, self.now);
        self.next()
    }

    fn answer(&mut self, heard: ServiceHeard) -> String {
        let number = self.number;
        self.hear(Heard::Service { number, heard })
    }

    fn event(&mut self, id: u64, said: Said) -> String {
        self.answer(ServiceHeard::Event(ServiceEvent::new(id, said)))
    }

    fn ended(&mut self, id: u64, stop: Stop, message: &str) -> String {
        let end = AnswerEnd::new(stop, WordedJson::new(json(message)));
        self.event(id, Said::Ended(end))
    }

    fn calls_abilities(&mut self, ids: &[&str]) -> String {
        let calls = ids.iter().map(|id| {
            format!(r#"{{"toolCall":{{"id":"{id}","name":"write","input":{{"said":"Zebra"}}}}}}"#)
        });
        let parts = calls.collect::<Vec<String>>().join(",");
        let message = format!(r#"{{"role":"assistant","parts":[{parts}]}}"#);
        self.ended(9, Stop::ToolCalls, &message)
    }

    // To the first round, sent and not answered yet.
    fn sent(desk: Desk) -> Scene {
        Scene::new(desk).asked()
    }

    // As `sent`, on a phone that writes the words of an answer once a second.
    fn paced() -> Scene {
        let phone = Phone {
            shown_every_ms: 1_000,
            ..Phone::new(true)
        };
        Scene::with_turn(phone, Desk::default(), Turn::new).asked()
    }

    fn asked(mut self) -> Scene {
        assert_eq!(self.next(), "pass");
        assert_eq!(self.answer(ServiceHeard::PassReady), "words A");
        self
    }

    fn says(&mut self, now: u64, id: u64, piece: &str) -> String {
        self.now = now;
        self.event(id, Said::Text(words(piece)))
    }

    fn wake(&mut self, now: u64) -> String {
        self.now = now;
        self.hear(Heard::Clock)
    }
}

#[test]
fn a_turn_whose_coach_is_turned_off_while_its_pass_is_fetched_sends_nothing() {
    let mut scene = Scene::new(Desk::default());
    assert_eq!(scene.next(), "pass");

    scene.phone.consent.turn_off();
    let over = scene.answer(ServiceHeard::PassReady);
    assert_eq!(over, "withdrawn interrupted - '' to draft");
    assert_eq!(
        scene.desk.calls,
        ["open", "keep A 0 ''", "withdraw 'Big task?' 0"]
    );
}

#[test]
fn stop_while_the_first_pass_is_fetched_sends_nothing() {
    let mut scene = Scene::new(Desk::default());
    assert_eq!(scene.next(), "pass");

    assert_eq!(scene.hear(Heard::Stop), "recorded stopped - ''");
}

#[test]
fn a_result_of_an_ability_stays_on_the_phone_once_coach_is_off() {
    let mut scene = Scene::sent(Desk::default());
    assert_eq!(scene.calls_abilities(&["first"]), "pass");

    scene.phone.consent.turn_off();
    let over = scene.answer(ServiceHeard::PassReady);
    assert_eq!(over, "recorded interrupted - ''");
}

#[test]
fn words_under_a_new_pass_leave_only_if_coach_is_on_and_nobody_pressed_stop() {
    let mut turned_off = Scene::sent(Desk::default());
    let expired = ServiceHeard::Refused(CallRefusal::PassExpired);
    assert_eq!(turned_off.answer(expired.clone()), "new pass");
    turned_off.phone.consent.turn_off();
    let over = turned_off.answer(ServiceHeard::PassReady);
    assert_eq!(over, "withdrawn interrupted - '' to draft");

    let mut stopped = Scene::sent(Desk::default());
    assert_eq!(stopped.answer(expired), "new pass");
    assert_eq!(stopped.hear(Heard::Stop), "new pass");
    assert_eq!(
        stopped.answer(ServiceHeard::PassReady),
        "recorded stopped - ''"
    );
}

#[test]
fn an_answer_lost_before_coach_was_turned_off_is_read_and_the_words_are_not_sent_again() {
    let mut scene = Scene::sent(Desk::default());
    assert_eq!(scene.answer(ServiceHeard::Lost), "wait until 1000");
    assert!(scene.turn.is_reconnecting());
    scene.phone.consent.turn_off();
    assert_eq!(scene.wake(1_000), "pass");
    assert_eq!(scene.answer(ServiceHeard::PassReady), "answer A after None");

    assert_eq!(
        scene.event(1, Said::Text(words("One"))),
        "answer A after Some(1)"
    );
    assert!(!scene.turn.is_reconnecting());
    let over = scene.ended(2, Stop::Completed, "{}");
    assert_eq!(over, "recorded completed - 'One'");
}

#[test]
fn words_that_never_arrived_before_coach_was_turned_off_end_the_turn_without_a_fault() {
    let mut scene = Scene::sent(Desk::default());
    scene.answer(ServiceHeard::Lost);
    scene.phone.consent.turn_off();
    scene.wake(1_000);
    assert_eq!(scene.answer(ServiceHeard::PassReady), "answer A after None");

    let over = scene.answer(ServiceHeard::Refused(CallRefusal::CallUnknown));
    assert_eq!(over, "recorded interrupted - ''");
    let told = scene.turn.take_told();
    assert!(
        told.iter().all(|told| !matches!(told, Told::Fault(_))),
        "{told:?}"
    );
}

#[test]
fn a_picture_leaves_only_if_coach_is_on_as_it_leaves() {
    let id = PictureId::new(&"P".repeat(22)).unwrap();
    let picture = Picture::new(id, MediaType::Png, vec![1, 2].into());
    let desk = || Desk {
        pictures: vec![picture.clone(), picture.clone()],
        ..Desk::default()
    };

    let mut scene = Scene::new(desk());
    assert_eq!(scene.next(), "pass");
    assert_eq!(scene.answer(ServiceHeard::PassReady), "picture");
    assert_eq!(scene.answer(ServiceHeard::PictureKept), "pass");
    scene.phone.consent.turn_off();
    let over = scene.answer(ServiceHeard::PassReady);
    assert_eq!(over, "withdrawn interrupted - '' to draft");
    assert_eq!(scene.desk.calls, ["open", "withdraw 'Big task?' 2"]);

    let mut scene = Scene::new(desk());
    scene.next();
    assert_eq!(scene.answer(ServiceHeard::PassReady), "picture");
    let expired = ServiceHeard::Refused(CallRefusal::PassExpired);
    assert_eq!(scene.answer(expired), "new pass");
    scene.phone.consent.turn_off();
    let over = scene.answer(ServiceHeard::PassReady);
    assert_eq!(over, "withdrawn interrupted - '' to draft");

    // The service let go of the pictures, and they would have to go again.
    let mut scene = Scene::new(desk());
    scene.next();
    for asked in ["picture", "pass", "picture", "pass", "words A"] {
        let heard = match asked {
            "pass" => ServiceHeard::PictureKept,
            _ => ServiceHeard::PassReady,
        };
        assert_eq!(scene.answer(heard), asked);
    }
    let gone = ServiceHeard::Refused(CallRefusal::PictureGone);
    assert_eq!(scene.answer(gone), "pass");
    scene.phone.consent.turn_off();
    let over = scene.answer(ServiceHeard::PassReady);
    assert_eq!(over, "withdrawn interrupted - '' to draft");
}

#[test]
fn an_ability_that_runs_elsewhere_is_waited_for_and_answered_once() {
    let mut scene = Scene::sent(Desk {
        runs_elsewhere: true,
        ..Desk::default()
    });
    assert_eq!(scene.calls_abilities(&["first", "second"]), "elsewhere");
    assert_eq!(scene.wake(60_000), "elsewhere");

    let result = Heard::Ability(Ok(Ran::Answered(AbilityResult::Done(words("made")))));
    assert_eq!(scene.hear(result.clone()), "elsewhere");
    assert_eq!(
        scene.hear(Heard::Ability(Ok(Ran::Answered(AbilityResult::Refused(
            AbilityRefusal::new("load-floor")
        ))))),
        "pass"
    );
    assert_eq!(scene.hear(result), "pass");

    let runs = scene.desk.calls.iter().filter(|call| call.starts_with("run"));
    assert_eq!(
        runs.collect::<Vec<_>>(),
        ["run first of A", "run second of A"]
    );
}

#[test]
fn a_turn_whose_record_is_gone_as_an_ability_comes_back_is_over() {
    let mut scene = Scene::sent(Desk {
        runs_elsewhere: true,
        ..Desk::default()
    });
    assert_eq!(scene.calls_abilities(&["first"]), "elsewhere");

    assert_eq!(scene.hear(Heard::Ability(Ok(Ran::Elsewhere))), "elsewhere");
    let gone = Heard::Ability(Err(ProductFailure::Gone));
    assert_eq!(scene.hear(gone.clone()), "gone");
    assert_eq!(scene.hear(gone), "gone");
}

#[test]
fn a_write_that_the_product_refused_leaves_room_for_another() {
    let mut scene = Scene::sent(Desk {
        refuses: Some("first"),
        ..Desk::default()
    });
    let asked = scene.calls_abilities(&["first", "second", "third", "fourth"]);
    assert_eq!(asked, "pass");

    let runs = scene.desk.calls.iter().filter(|call| call.starts_with("run"));
    assert_eq!(
        runs.collect::<Vec<_>>(),
        ["run first of A", "run second of A", "run third of A"]
    );
}

#[test]
fn stop_and_a_new_seat_are_heard_while_an_ability_runs_elsewhere() {
    let elsewhere = || {
        let mut scene = Scene::sent(Desk {
            runs_elsewhere: true,
            ..Desk::default()
        });
        assert_eq!(scene.calls_abilities(&["first", "second"]), "elsewhere");
        scene
    };
    let result = Heard::Ability(Ok(Ran::Answered(AbilityResult::Done(words("made")))));

    let mut stopped = elsewhere();
    assert_eq!(stopped.hear(Heard::Stop), "elsewhere");
    assert_eq!(stopped.hear(result.clone()), "recorded stopped - ''");

    let mut replaced = elsewhere();
    assert_eq!(
        replaced.hear(Heard::SeatChanges),
        "recorded interrupted - ''"
    );
    assert_eq!(replaced.hear(result), "recorded interrupted - ''");
    let ends = replaced.desk.calls.iter().filter(|call| call.starts_with("end"));
    assert_eq!(ends.count(), 1);
}

#[test]
fn an_ability_that_panics_is_not_run_again() {
    let mut scene = Scene::sent(Desk {
        panics: Some("run"),
        ..Desk::default()
    });
    let panicked = panic::catch_unwind(AssertUnwindSafe(|| scene.calls_abilities(&["first"])));
    assert!(panicked.is_err());

    assert_eq!(scene.next(), "recorded failed host-fault ''");
    let runs = scene.desk.calls.iter().filter(|call| call.starts_with("run"));
    assert_eq!(runs.count(), 1);
}

#[test]
fn an_end_that_panics_is_left_to_the_next_start() {
    let mut scene = Scene::sent(Desk {
        panics: Some("end"),
        ..Desk::default()
    });
    let panicked = panic::catch_unwind(AssertUnwindSafe(|| scene.hear(Heard::SeatChanges)));
    assert!(panicked.is_err());

    assert_eq!(scene.next(), "unrecorded interrupted - ''");
}

#[test]
fn a_product_that_fails_ends_the_turn_by_what_failed() {
    let failures = [
        ProductFailure::Gone,
        ProductFailure::StaleSeat,
        ProductFailure::Refused("load-floor"),
        ProductFailure::Refused("a code of nobody's"),
        ProductFailure::RecordRefused,
        ProductFailure::Fault,
    ];
    let ends = |failing: &'static str| {
        failures.map(|failure| {
            let mut scene = Scene::new(Desk {
                fails: Some((failing, failure)),
                ..Desk::default()
            });
            let mut asked = scene.next();
            if asked == "pass" {
                scene.answer(ServiceHeard::PassReady);
                asked = scene.event(1, Said::Text(words("One")));
            }
            if asked.starts_with("answer A") {
                asked = scene.calls_abilities(&["first"]);
            }
            let told = scene.turn.take_told();
            let faults = told.iter().filter(|told| matches!(told, Told::Fault(_)));
            format!("{asked}, {}", faults.count())
        })
    };

    assert_eq!(
        ends("open"),
        [
            "gone, 0",
            "unrecorded interrupted - '', 0",
            "unrecorded failed load-floor '', 0",
            "unrecorded failed product-refused '', 0",
            "unrecorded failed host-fault '', 0",
            "unrecorded failed host-fault '', 1",
        ]
    );
    assert_eq!(
        ends("keep"),
        [
            "gone, 0",
            "recorded interrupted - '', 0",
            "recorded failed load-floor '', 0",
            "recorded failed product-refused '', 0",
            "recorded failed host-fault '', 0",
            "recorded failed host-fault '', 1",
        ]
    );
    for failing in ["show", "check", "run"] {
        assert_eq!(
            ends(failing),
            [
                "gone, 0",
                "recorded interrupted - 'One', 0",
                "recorded failed load-floor 'One', 0",
                "recorded failed product-refused 'One', 0",
                "recorded failed host-fault 'One', 0",
                "recorded failed host-fault 'One', 1",
            ]
        );
    }
}

#[test]
fn an_end_the_store_does_not_take_is_told_and_leaves_the_turn_to_the_next_start() {
    let ends = |failing: &'static str, failure: ProductFailure| {
        let mut scene = Scene::sent(Desk {
            fails: Some((failing, failure)),
            ..Desk::default()
        });
        let over = match failing {
            "end" => scene.ended(1, Stop::Declined, "{}"),
            _ => scene.answer(ServiceHeard::Refused(CallRefusal::SubjectExhausted)),
        };
        let faults = scene.turn.take_told();
        let faults = faults.iter().filter(|told| matches!(told, Told::Fault(_))).count();
        format!("{over}, {faults}")
    };

    assert_eq!(
        ends("end", ProductFailure::Fault),
        "unrecorded declined - '', 1"
    );
    assert_eq!(
        ends("end", ProductFailure::RecordRefused),
        "unrecorded declined - '', 0"
    );
    assert_eq!(ends("end", ProductFailure::StaleSeat), "gone, 0");
    let withdrawn = ends("withdraw", ProductFailure::Fault);
    assert_eq!(withdrawn, "unrecorded failed subject_exhausted '', 1");
}

#[test]
fn what_an_older_ask_still_says_is_not_heard() {
    let mut scene = Scene::sent(Desk::default());
    let older = scene.number;
    scene.answer(ServiceHeard::Lost);
    scene.wake(1_000);
    assert_eq!(scene.answer(ServiceHeard::PassReady), "words A");

    let late = ServiceEvent::new(1, Said::Text(words("late")));
    let late = Heard::Service {
        number: older,
        heard: ServiceHeard::Event(late),
    };
    assert_eq!(scene.hear(late), "words A");
    assert_eq!(scene.turn.text().as_str(), "");
}

#[test]
fn a_timer_that_is_early_or_late_does_no_harm() {
    let mut scene = Scene::sent(Desk::default());
    assert_eq!(scene.answer(ServiceHeard::Lost), "wait until 1000");
    assert_eq!(scene.wake(999), "wait until 1000");
    assert_eq!(scene.wake(600_000), "pass");
    assert_eq!(scene.answer(ServiceHeard::Lost), "wait until 602000");

    // The phone slept past the longest that an answer is kept.
    assert_eq!(scene.wake(9_000_000), "recorded failed answer-timeout ''");
}

#[test]
fn an_answer_that_hangs_is_given_up_after_twenty_minutes_from_its_sending() {
    let mut scene = Scene::new(Desk::default());
    scene.next();
    scene.now = 5_000;
    assert_eq!(scene.answer(ServiceHeard::PassReady), "words A");

    assert_eq!(scene.wake(1_204_999), "words A");
    assert_eq!(scene.wake(1_205_000), "recorded failed answer-timeout ''");
}

#[test]
fn a_pass_that_is_refused_gives_the_question_back() {
    let over = |refusal: PassRefusal| {
        let mut scene = Scene::new(Desk::default());
        scene.next();
        let over = scene.answer(ServiceHeard::PassRefused(refusal));
        let told = scene.turn.take_told();
        let faults = told.iter().filter(|told| matches!(told, Told::Fault(_)));
        (over, faults.count())
    };

    for refusal in PassRefusal::ALL {
        let withdrawn = format!("withdrawn failed {} '' to draft", refusal.code());
        assert_eq!(over(refusal), (withdrawn, usize::from(refusal.is_defect())));
    }
}

#[test]
fn pieces_that_come_faster_than_they_are_shown_are_shown_as_one() {
    let mut scene = Scene::sent(Desk::default());
    let number = scene.number;
    for (id, piece) in [(1, "One "), (2, "two "), (3, "three")] {
        let heard = ServiceHeard::Event(ServiceEvent::new(id, Said::Text(words(piece))));
        scene.turn.hear(Heard::Service { number, heard }, 0);
    }

    assert_eq!(scene.next(), "answer A after Some(3)");
    assert_eq!(
        scene.desk.calls,
        ["open", "keep A 0 ''", "show 'One two three'"]
    );
}

#[test]
fn words_are_written_once_a_second_and_the_last_of_them_though_nothing_follows() {
    let mut scene = Scene::paced();
    assert_eq!(scene.turn.shows_at(), None);

    scene.says(400, 1, "One ");
    scene.says(900, 2, "two ");
    assert_eq!(scene.turn.shows_at(), Some(1_000));
    assert_eq!(scene.desk.calls, ["open", "keep A 0 ''"]);

    scene.now = 1_000;
    scene.next();
    assert_eq!(scene.turn.shows_at(), None);

    scene.says(1_100, 3, "three");
    assert_eq!(scene.turn.shows_at(), Some(2_000));
    scene.now = 2_000;
    scene.next();
    assert_eq!(scene.turn.shows_at(), None);
    assert_eq!(
        scene.desk.calls.split_off(2),
        ["show 'One two '", "show 'One two three'"]
    );
}

#[test]
fn words_that_wait_as_the_turn_ends_are_written_with_its_end_and_never_after_it() {
    let written = |ends: fn(&mut Scene) -> String| {
        let mut scene = Scene::paced();
        scene.says(400, 1, "One");
        assert_eq!(scene.turn.shows_at(), Some(1_000));

        scene.now = 500;
        let over = ends(&mut scene);
        assert_eq!(scene.turn.shows_at(), None);
        scene.now = 1_000;
        assert_eq!(scene.next(), over);
        scene.desk.calls.split_off(2)
    };

    let completed = written(|scene| scene.ended(2, Stop::Completed, "{}"));
    assert_eq!(completed, ["end completed - 'One'"]);

    let stopped = written(|scene| {
        scene.hear(Heard::Stop);
        scene.ended(2, Stop::ToolCalls, "{}")
    });
    assert_eq!(stopped, ["end stopped - 'One'"]);

    let interrupted = written(|scene| scene.hear(Heard::SeatChanges));
    assert_eq!(interrupted, ["end interrupted - 'One'"]);
}

#[test]
fn words_that_wait_are_written_once_whether_the_line_is_lost_or_the_next_round_begins() {
    let mut lost = Scene::paced();
    lost.says(400, 1, "One");
    assert_eq!(lost.answer(ServiceHeard::Lost), "wait until 1400");
    assert_eq!(lost.turn.shows_at(), Some(1_000));
    assert_eq!(lost.wake(1_000), "wait until 1400");
    assert_eq!(lost.wake(1_400), "pass");
    assert_eq!(lost.turn.shows_at(), None);
    assert_eq!(lost.desk.calls.split_off(2), ["show 'One'"]);

    let mut called = Scene::paced();
    called.says(400, 1, "One");
    assert_eq!(called.calls_abilities(&["first"]), "pass");
    assert_eq!(called.turn.shows_at(), None);
    assert_eq!(
        called.desk.calls.split_off(2),
        [
            "check Seat first",
            "check Shape first",
            "check Product first",
            "run first of A",
            "keep B 3 'One'",
        ]
    );

    // The next round took them over at that moment, and its own words wait from there.
    assert_eq!(called.answer(ServiceHeard::PassReady), "words B");
    called.says(900, 1, "two");
    assert_eq!(called.turn.shows_at(), Some(1_400));
}

#[test]
fn a_mark_that_does_not_fit_its_text_ends_the_turn_and_is_told() {
    for bytes in [1, 3] {
        let round = RoundMark::new(Scene::call("A"), bytes);
        let mut scene = Scene::recovered(MarkedTurn::new(words("é"), Some(round)));

        assert_eq!(scene.next(), "recorded interrupted - 'é'");
        let told = scene.turn.take_told();
        assert!(
            matches!(&told[..], [Told::Fault(_), Told::Turn(_)]),
            "{told:?}"
        );
    }
}

#[test]
fn a_recovered_turn_asks_nobody_whether_coach_is_on() {
    let round = RoundMark::new(Scene::call("A"), 4);
    let mut scene = Scene::recovered(MarkedTurn::new(words("One tw"), Some(round)));
    scene.phone.consent.turn_off();
    scene.phone.connection.turn_off();

    assert_eq!(scene.next(), "pass");
    assert_eq!(scene.answer(ServiceHeard::Lost), "wait until 1000");
    assert_eq!(scene.wake(1_000), "pass");
    assert_eq!(scene.answer(ServiceHeard::PassReady), "answer A after None");
    scene.event(1, Said::Text(words("two")));
    assert_eq!(
        scene.ended(2, Stop::Truncated, "{}"),
        "recorded completed - 'One two'"
    );
}

#[test]
fn a_turn_that_is_stopped_before_its_first_step_leaves_the_question_where_it_was() {
    for heard in [Heard::Stop, Heard::SeatChanges] {
        let mut scene = Scene::new(Desk::default());
        assert!(scene.hear(heard).starts_with("unrecorded"));
        assert_eq!(scene.desk.calls, [""; 0]);
    }
}

#[test]
fn an_answer_with_calls_nobody_can_tell_apart_runs_none() {
    let messages = [
        r#"{"parts":[]}"#,
        r#"{"parts":[{"toolCall":{"id":"first","name":"write"}}]}"#,
        r#"{"parts":[{"toolCall":{"name":"write","input":{}}}]}"#,
        "{}",
    ];

    for message in messages {
        let mut scene = Scene::sent(Desk::default());
        let over = scene.ended(1, Stop::ToolCalls, message);
        assert_eq!(over, "recorded failed invalid-answer ''", "{message}");
    }
}

#[test]
fn a_profile_that_could_not_run_is_told_by_its_first_wrong_member() {
    let wrong = |path: &str, value: &str| {
        let text = Canonical::new(&profile()).into_string();
        assert!(text.contains(path), "{path}");
        let profile = json(&text.replace(path, value));
        Profile::new(&profile).err().map(|fault| fault.to_string())
    };
    let told = |member: &str| Some(format!("a Coach profile's `{member}` is not one"));

    assert_eq!(wrong(r#""version":1"#, r#""version":2"#), None);
    assert_eq!(wrong(r#""version":1"#, r#""version":0"#), told("version"));
    assert_eq!(
        wrong(r#""modelCalls":2"#, r#""modelCalls":0"#),
        told("modelCalls")
    );
    assert_eq!(
        wrong(r#""minTokens":null"#, r#""minTokens":101"#),
        told("output")
    );
    assert_eq!(
        wrong(r#""label":"test""#, r#""label":"a test""#),
        told("label")
    );
    assert_eq!(
        wrong(r#""system":["Be useful."]"#, r#""system":[1]"#),
        told("system")
    );
    let own = r#""tools":["write"]"#;
    assert_eq!(wrong(own, r#""tools":["read"]"#), told("groups"));
}
