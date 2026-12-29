use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{env, process, vec};

use device_ai::refusals::CallRefusal;
use device_ai::service::{AnswerEnd, Ask, Said, ServiceEvent, ServiceHeard, Stop};
use device_ai::words::WordedJson;
use device_coach::end::TurnOver;
use device_coach::told::SeatKind;
use device_coach::turn::{Heard, Next, Turn};
use device_gym::coach::gym_turn::TurnSubject;
use device_gym::coach::records::chat::Chat;
use device_gym::coach::records::recover_turn::RecoverTurn;
use device_kit::clock::Clock;
use product_gym::note::Note;
use sync_replica::clock::ClockReading;

use crate::phone::{Folder, HeldPhone, Phone, parsed, ports, words};

// One process of the app, from its start to its end or to the so-many-th moment at which it is killed.
#[derive(Clone)]
struct Life {
    folder: PathBuf,
    killed_at: Option<u64>,
    moments: Arc<AtomicU64>,
}

impl Life {
    fn new(folder: &Path, killed_at: Option<u64>) -> Life {
        Life {
            folder: folder.to_owned(),
            killed_at,
            moments: Arc::new(AtomicU64::new(0)),
        }
    }

    fn passes(&self, moment: &str) {
        if self.killed_at == Some(self.moments.fetch_add(1, Ordering::SeqCst)) {
            println!("killed as {moment}");
            process::abort();
        }
    }

    // What the service saw, which outlives the app.
    fn wrote(&self, line: &str) {
        let ledger = self.folder.join("ledger");
        let mut ledger = OpenOptions::new().create(true).append(true).open(ledger).unwrap();
        writeln!(ledger, "{line}").unwrap();
    }

    fn ledger(&self) -> Vec<String> {
        let ledger = fs::read_to_string(self.folder.join("ledger")).unwrap_or_default();
        ledger.lines().map(str::to_owned).collect()
    }
}

// The clock is read before each write, so a life may end between two commits of one step of the turn.
impl Clock for Life {
    fn now(&self) -> ClockReading {
        self.passes("a write begins");

        let moments = self.moments.load(Ordering::SeqCst);
        ClockReading::new(10_000 + 2000 * moments, 1000, "first boot")
    }
}

// What the service does with each call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Script {
    // Four writes in the first round, and the answer in the second. The first write would go by an id that a note of the person's own has, so three stand.
    Writes,
    // The answer breaks after its first words, and is there when it is asked for again.
    Breaks,
    // Nothing was taken.
    Refused,
}

impl Script {
    const ALL: [Script; 3] = [Script::Writes, Script::Breaks, Script::Refused];

    fn answer(self, call: &str) -> Vec<Said> {
        let text = |text: &str| Said::Text(words(text));
        let ended = |stop: Stop, message: &str| {
            Said::Ended(AnswerEnd::new(stop, WordedJson::new(parsed(message))))
        };
        let entries = r#"[{"exerciseId":"back-squat","sets":[{"reps":3,"weightKg":100}]}]"#;
        let routine = Phone::ROUTINE;
        let calls = format!(
            r#"{{"role":"assistant","parts":[
            {{"toolCall":{{"id":"one","name":"save_note","input":{{"id":"note_1","title":"Big note","body":"Big words"}}}}}},
            {{"toolCall":{{"id":"two","name":"save_note","input":{{"id":"note_1","title":"Small note","body":"Small words"}}}}}},
            {{"toolCall":{{"id":"three","name":"create_routine","input":{{"id":"rt_1","name":"New routine","position":2,"entries":{entries}}}}}}},
            {{"toolCall":{{"id":"four","name":"propose_routine_change","input":{{"id":"prop_1","name":null,"routineId":"{routine}","summary":"Heavier","entries":{entries},"removes":[]}}}}}}]}}"#
        );

        if self == Script::Writes && call.starts_with('A') {
            return vec![Said::Started, text("One "), ended(Stop::ToolCalls, &calls)];
        }
        let end = ended(Stop::Completed, r#"{"role":"assistant","parts":[]}"#);
        vec![Said::Started, text("Two "), text("three"), end]
    }

    // What is heard of one ask, event by event. A call is taken on once, by its id, and answered from that again and again.
    fn heard(self, life: &Life, ask: Ask<'_>) -> Vec<ServiceHeard> {
        let (call, after, sends_words) = match ask {
            Ask::Pass { .. } => return vec![ServiceHeard::PassReady],
            Ask::Picture(_) => return vec![ServiceHeard::PictureKept],
            Ask::Words(leaving) => (leaving.call(), None, true),
            Ask::Answer { call, after } => (call, after, false),
        };
        let taken = format!("taken {}", call.as_str());
        let is_taken = life.ledger().contains(&taken);
        let verb = if sends_words { "PUT" } else { "GET" };
        life.wrote(&format!("{verb} {}", call.as_str()));

        if self == Script::Refused && sends_words {
            return vec![ServiceHeard::Refused(CallRefusal::SubjectExhausted)];
        }
        if !is_taken && !sends_words {
            return vec![ServiceHeard::Refused(CallRefusal::CallUnknown)];
        }
        if !is_taken {
            life.wrote(&taken);
        }

        let events = self.answer(call.as_str()).into_iter().zip(1..);
        let events = events.filter(|(_, id)| after.is_none_or(|after| *id > after));
        let events = events.map(|(said, id)| ServiceHeard::Event(ServiceEvent::new(id, said)));
        let mut events: Vec<ServiceHeard> = events.collect();
        if self == Script::Breaks && sends_words {
            events.truncate(2);
            events.push(ServiceHeard::Lost);
        }
        events
    }
}

// What a start finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    // A question that was never sent, or came back.
    Question,
    RunningTurn,
    // Neither: the turn had ended before its process did.
    Nothing,
}

// A start of the app: a turn its last process left is taken up, and else the question that waits is sent.
fn start_app(script: Script, life: &Life) -> (Found, Option<TurnOver>) {
    let phone = Phone::new(&life.folder);
    let left = phone.act(9000, RecoverTurn);
    let has_draft = phone.held().draft.is_some();
    let (found, subject) = match left.mark().message() {
        Some(message) => (Found::RunningTurn, TurnSubject::Left(message.clone())),
        None if has_draft => (Found::Question, TurnSubject::Draft(Chat::New)),
        None => return (Found::Nothing, None),
    };

    let mut product = phone.turn(Box::new(life.clone()), subject);
    let profile = Arc::new(phone.coach.profile(SeatKind::Bound).unwrap());
    let mut now = 0;
    let mut turn = match found {
        Found::RunningTurn => Turn::recovered(profile, SeatKind::Bound, ports(), now),
        Found::Question | Found::Nothing => Turn::new(profile, SeatKind::Bound, ports(), now),
    };

    let mut stream: Option<(u64, vec::IntoIter<ServiceHeard>)> = None;
    loop {
        life.passes("the turn is asked what to do");
        let heard = match turn.next(now) {
            Next::Over(over) => {
                assert_eq!(product.take_faults(), []);
                return (found, Some(over.clone()));
            }
            Next::Elsewhere => unreachable!("every ability runs here"),
            Next::Step(_) => {
                turn.step(&mut product, now);
                continue;
            }
            Next::Wait { until } => {
                now = until;
                Heard::Clock
            }
            Next::Ask { number, ask, .. } => {
                let taken = phone.seeded("note", product.message().unwrap().as_str(), 1);
                if script == Script::Writes && phone.held().note(&taken).is_none() {
                    phone.note(9000, &taken);
                }

                let mut events = match stream.take().filter(|(of, _)| *of == number) {
                    Some((_, events)) => events,
                    None => script.heard(life, ask).into_iter(),
                };
                life.passes("the service has answered");
                let heard = events.next().unwrap();
                stream = Some((number, events));
                Heard::Service { number, heard }
            }
        };
        turn.hear(heard, now);
    }
}

// Starts the app in a process of its own, which is killed at a moment. None where it ended before it.
fn kill(folder: &Folder, script: Script, moment: u64) -> Option<String> {
    let started = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "kills::a_life_that_is_killed",
            "--ignored",
            "--nocapture",
        ])
        .env("GYM_COACH_FOLDER", folder.path())
        .env("GYM_COACH_SCRIPT", format!("{script:?}"))
        .env("GYM_COACH_KILLED_AT", moment.to_string())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&started.stdout).into_owned();
    let killed = said.lines().find_map(|line| line.split_once("killed as "));

    assert_eq!(killed.is_none(), started.status.success(), "{said}");
    killed.map(|(_, moment)| moment.to_owned())
}

#[test]
#[ignore = "it is killed: the tests below run it, in a process of its own"]
fn a_life_that_is_killed() {
    let said = |name: &str| env::var(name).unwrap();
    let named = |script: &Script| format!("{script:?}") == said("GYM_COACH_SCRIPT");
    let script = Script::ALL.into_iter().find(named).unwrap();
    let killed_at = said("GYM_COACH_KILLED_AT").parse().unwrap();

    start_app(
        script,
        &Life::new(Path::new(&said("GYM_COACH_FOLDER")), Some(killed_at)),
    );
}

// What holds whenever a process died, once the next one has run.
fn check(held: &HeldPhone, at: &str) {
    assert_eq!(held.questions("Big task?"), 1, "{at}");
    assert_eq!(held.marks, 0, "{at}");
    assert!(!held.told().contains("running"), "{at}");

    // What stands is what the calls tell of, each once, and the receipt tells of the same.
    let made = held.made();
    let mut kinds: Vec<&str> = made.iter().filter_map(|made| made.split(' ').next()).collect();
    kinds.dedup();
    assert_eq!(kinds.len(), made.len(), "{at}");
    assert_eq!(held.told_made(), made, "{at}");
    if held.answer().is_some() {
        assert_eq!(held.receipt(), Some(made), "{at}");
    }

    // What the person wrote before the first call of the turn stands under the id that call would have given.
    if !held.calls().is_empty() {
        assert_eq!(held.calls()[0], "save_note: refused", "{at}");
        let own = held.notes.iter().filter(|note| note.title().as_str() == "My own note");
        let own: Vec<&str> = own.map(Note::body).collect();
        assert_eq!(own, ["My own words"], "{at}");
    }
}

// Kills one life at each of its moments, and says how the next start left the turn, each way once as they follow, with how many writes stand.
fn ends_after_each_kill(script: Script) -> (u64, Vec<String>) {
    let seeded = Folder::new(&format!("{script:?}"));
    let phone = Phone::new(seeded.path());
    phone.make();
    phone.ask("Big task?");
    drop(phone);

    let mut ends: Vec<String> = Vec::new();
    for moment in 0.. {
        let folder = seeded.copy(&format!("{script:?}_{moment}"));
        let Some(killed) = kill(&folder, script, moment) else {
            return (moment, ends);
        };

        let life = Life::new(folder.path(), None);
        let before = life.ledger().len();
        let (found, over) = start_app(script, &life);
        let held = Phone::new(folder.path()).held();
        let at = format!("{script:?}, killed at {moment}, as {killed}");
        check(&held, &at);
        if found == Found::RunningTurn {
            let asked = &life.ledger()[before..];
            assert!(
                asked.iter().all(|line| line.starts_with("GET ")),
                "{at}: {asked:?}"
            );
            assert!(!matches!(over, Some(TurnOver::Withdrawn { .. })), "{at}");
        }

        let (found_again, _) = start_app(script, &life);
        assert_eq!(found_again == Found::Question, held.draft.is_some(), "{at}");
        assert_ne!(found_again, Found::RunningTurn, "{at}");

        let end = format!("{found:?}: {}, {} made", held.told(), held.made().len());
        if ends.last() != Some(&end) {
            ends.push(end);
        }
    }
    unreachable!("a life ends")
}

#[test]
fn a_write_stands_once_wherever_its_turn_is_killed() {
    let (moments, ends) = ends_after_each_kill(Script::Writes);

    assert_eq!(moments, 65);
    assert_eq!(
        ends,
        [
            r#"Question: completed "One Two three", 3 made"#,
            r#"RunningTurn: interrupted "", 0 made"#,
            r#"RunningTurn: interrupted "One ", 0 made"#,
            r#"RunningTurn: interrupted "One ", 1 made"#,
            r#"RunningTurn: interrupted "One ", 2 made"#,
            r#"RunningTurn: interrupted "One ", 3 made"#,
            r#"RunningTurn: completed "One Two three", 3 made"#,
            r#"Nothing: completed "One Two three", 3 made"#,
        ]
    );
}

#[test]
fn an_answer_that_was_taken_is_read_to_its_end_after_a_kill() {
    let (moments, ends) = ends_after_each_kill(Script::Breaks);

    assert_eq!(moments, 35);
    assert_eq!(
        ends,
        [
            r#"Question: completed "Two three", 0 made"#,
            r#"RunningTurn: interrupted "", 0 made"#,
            r#"RunningTurn: completed "Two three", 0 made"#,
            r#"Nothing: completed "Two three", 0 made"#,
        ]
    );
}

#[test]
fn a_question_that_was_refused_is_never_lost_on_its_way_back() {
    let (moments, ends) = ends_after_each_kill(Script::Refused);

    assert_eq!(moments, 16);
    assert_eq!(
        ends,
        [
            "Question: draft, 0 made",
            r#"RunningTurn: interrupted "", 0 made"#,
            "Question: draft, 0 made",
        ]
    );
}
