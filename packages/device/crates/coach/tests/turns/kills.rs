use std::cell::Cell;
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::{env, process};

use device_ai::ids::CallId;
use device_ai::refusals::CallRefusal;
use device_ai::service::{AnswerEnd, Ask, Said, ServiceEvent, ServiceHeard, Stop};
use device_ai::words::{WordedJson, Words};
use device_coach::end::TurnOver;
use device_coach::profile::Profile;
use device_coach::told::SeatKind;
use device_coach::turn::{Heard, Next, Turn};
use sync_core::json::Json;

use crate::kept::{Held, KeptProduct};
use crate::phone::Phone;

// One process of the app, from its start to its end or to the so-many-th moment at which it is killed.
pub struct Life {
    folder: PathBuf,
    killed_at: Option<usize>,
    moments: Cell<usize>,
}

impl Life {
    fn new(folder: &Path, killed_at: Option<usize>) -> Life {
        Life {
            folder: folder.to_owned(),
            killed_at,
            moments: Cell::new(0),
        }
    }

    pub fn passes(&self, moment: &str) {
        if self.killed_at == Some(self.moments.get()) {
            println!("killed as {moment}");
            process::abort();
        }
        self.moments.set(self.moments.get() + 1);
    }

    // What the world outside the app saw, which outlives it.
    pub fn wrote(&self, line: &str) {
        let ledger = self.folder.join("ledger");
        let mut ledger = OpenOptions::new().create(true).append(true).open(ledger).unwrap();
        writeln!(ledger, "{line}").unwrap();
    }

    fn ledger(&self) -> Vec<String> {
        let ledger = fs::read_to_string(self.folder.join("ledger")).unwrap_or_default();
        ledger.lines().map(str::to_owned).collect()
    }
}

// What the service does with each call, by its first letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Script {
    // Two abilities in the first round, and the answer in the second.
    TwoRounds,
    // The answer breaks after its first words, and is there when it is asked for again.
    Breaks,
    // The first answer is lost before anything of it arrives, and the words are sent again.
    LostAtFirst,
    // Nothing was taken.
    Refused,
}

impl Script {
    const ALL: [Script; 4] = [
        Script::TwoRounds,
        Script::Breaks,
        Script::LostAtFirst,
        Script::Refused,
    ];

    fn answer(self, call: &str) -> Vec<Said> {
        let text = |text: &str| Said::Text(Words::new(text.to_owned()));
        let ended = |stop: Stop, message: &str| {
            let message = Json::parse(message.as_bytes()).unwrap();
            Said::Ended(AnswerEnd::new(stop, WordedJson::new(message)))
        };
        let calls = r#"{"role":"assistant","parts":[{"toolCall":{"id":"first","name":"write","input":{}}},{"toolCall":{"id":"second","name":"write","input":{}}}]}"#;

        if self == Script::TwoRounds && call.starts_with('A') {
            let calls = ended(Stop::ToolCalls, calls);
            return vec![Said::Started, text("One "), calls];
        }
        let end = ended(Stop::Completed, r#"{"role":"assistant","parts":[]}"#);
        vec![Said::Started, text("Two "), text("three"), end]
    }

    // What is heard of one ask, event by event. A call is taken on once, by its id, and answered from that again and again.
    fn heard(self, life: &Life, ask: Ask<'_>) -> Vec<ServiceHeard> {
        let (call, after, sends_words) = match ask {
            Ask::Pass { .. } => return vec![ServiceHeard::PassReady],
            Ask::Picture(_) => unreachable!("the question has no picture"),
            Ask::Words(leaving) => (leaving.call(), None, true),
            Ask::Answer { call, after } => (call, after, false),
        };
        let taken = format!("taken {}", call.as_str());
        let is_taken = life.ledger().contains(&taken);
        life.wrote(&format!(
            "{} {}",
            if sends_words { "PUT" } else { "GET" },
            call.as_str()
        ));

        if self == Script::Refused && sends_words {
            return vec![ServiceHeard::Refused(CallRefusal::SubjectExhausted)];
        }
        if !is_taken && !sends_words {
            return vec![ServiceHeard::Refused(CallRefusal::CallUnknown)];
        }
        if !is_taken {
            life.wrote(&taken);
        }
        if self == Script::LostAtFirst && !is_taken {
            return vec![ServiceHeard::Lost];
        }

        let events = self.answer(call.as_str()).into_iter().zip(1..);
        let events = events
            .filter(|(_, id)| after.is_none_or(|after| *id > after))
            .map(|(said, id)| ServiceHeard::Event(ServiceEvent::new(id, said)));
        let mut events: Vec<ServiceHeard> = events.collect();
        if self == Script::Breaks && sends_words {
            events.truncate(2);
            events.push(ServiceHeard::Lost);
        }
        events
    }
}

fn profile() -> Arc<Profile> {
    let profile = r#"{
        "name": "test.coach", "version": 1, "label": "test", "system": ["Be useful."], "model": "small", "effort": "low",
        "output": { "maxTokens": 100, "minTokens": null },
        "limits": { "modelCalls": 3, "abilityCalls": 4, "writes": 4 },
        "firstContent": { "historyPrefix": "", "contextPrefix": "", "questionPrefix": "", "emptyQuestion": "Look." },
        "tools": [{ "name": "write", "description": "write", "input": {}, "countsAsWrite": true }],
        "groups": [], "refusals": {}
    }"#;
    Arc::new(Profile::new(&Json::parse(profile.as_bytes()).unwrap()).unwrap())
}

// A start of the app: a turn its last process left is taken up, and else the question that waits is sent.
fn start_app(script: Script, life: &Life) -> Option<TurnOver> {
    let mut product = KeptProduct::new(&life.folder, life);
    let calls = ["A", "B", "C"].map(|letter| CallId::new(&letter.repeat(22)).unwrap());
    let ports = Phone::new(true).ports(calls.to_vec());
    let held = product.held();
    let mut now = 0;
    let mut turn = match Found::new(&held) {
        Found::RunningTurn => Turn::recovered(profile(), SeatKind::Anon, ports, now),
        Found::Question => Turn::new(profile(), SeatKind::Anon, ports, now),
        Found::Nothing => return None,
    };

    let mut stream: Option<(u64, std::vec::IntoIter<ServiceHeard>)> = None;
    loop {
        life.passes("the turn is asked what to do");
        let heard = match turn.next(now) {
            Next::Over(over) => return Some(over.clone()),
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

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let folder = env::temp_dir().join(format!("device_coach_{name}_{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    fn copy(&self, name: &str) -> Folder {
        let copy = Folder::new(name);
        for file in fs::read_dir(&self.0).unwrap() {
            let file = file.unwrap();
            fs::copy(file.path(), copy.0.join(file.file_name())).unwrap();
        }
        copy
    }

    // Starts the app in a process of its own, which is killed at a moment. None where it ended before it.
    fn kill(&self, script: Script, moment: usize) -> Option<String> {
        let started = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "kills::a_life_that_is_killed",
                "--ignored",
                "--nocapture",
            ])
            .env("DEVICE_COACH_FOLDER", &self.0)
            .env("DEVICE_COACH_SCRIPT", format!("{script:?}"))
            .env("DEVICE_COACH_KILLED_AT", moment.to_string())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&started.stdout).into_owned();
        let killed = said.lines().find_map(|line| line.split_once("killed as "));

        assert_eq!(killed.is_none(), started.status.success(), "{said}");
        killed.map(|(_, moment)| moment.to_owned())
    }

    // The next start, which nobody kills, and what is held after it.
    fn start(&self, script: Script) -> Restart {
        let life = Life::new(&self.0, None);
        let before = life.ledger().len();
        let found = Found::new(&KeptProduct::new(&self.0, &life).held());
        let over = start_app(script, &life);

        let held = KeptProduct::new(&self.0, &life).held();
        let ledger = life.ledger();
        assert_eq!(start_app(script, &life).is_some(), held.has_draft());
        Restart {
            found,
            over,
            held,
            asked: ledger[before..].to_vec(),
            ledger,
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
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

impl Found {
    fn new(held: &Held) -> Found {
        match (held.has_mark(), held.has_draft()) {
            (true, _) => Found::RunningTurn,
            (false, true) => Found::Question,
            (false, false) => Found::Nothing,
        }
    }
}

struct Restart {
    found: Found,
    over: Option<TurnOver>,
    held: Held,
    // What the app asked and ran since the restart, and in all.
    asked: Vec<String>,
    ledger: Vec<String>,
}

impl Restart {
    // What holds whenever a process died.
    fn check(&self, at: &str) {
        assert_eq!(self.held.questions(), 1, "{at}");
        assert!(!self.held.has_mark(), "{at}");
        assert!(!self.held.told().contains("running"), "{at}");

        let runs: Vec<&String> =
            self.ledger.iter().filter(|line| line.starts_with("run ")).collect();
        let distinct: BTreeSet<&&String> = runs.iter().collect();
        assert_eq!(runs.len(), distinct.len(), "{at}: {runs:?}");
        for effect in &self.held.effects {
            assert!(self.ledger.contains(&format!("run {effect}")), "{at}");
        }

        if self.found == Found::RunningTurn {
            let is_a_read = |line: &String| line.starts_with("GET ");
            assert!(self.asked.iter().all(is_a_read), "{at}: {:?}", self.asked);
            assert!(
                !matches!(self.over, Some(TurnOver::Withdrawn { .. })),
                "{at}"
            );
        }
    }
}

#[test]
#[ignore = "it is killed: the tests below run it, in a process of its own"]
fn a_life_that_is_killed() {
    let said = |name: &str| env::var(name).unwrap();
    let named = |script: &Script| format!("{script:?}") == said("DEVICE_COACH_SCRIPT");
    let script = Script::ALL.into_iter().find(named).unwrap();
    let killed_at = said("DEVICE_COACH_KILLED_AT").parse().unwrap();

    let life = Life::new(Path::new(&said("DEVICE_COACH_FOLDER")), Some(killed_at));
    start_app(script, &life);
}

// Kills one life at each of its moments, and says how the next start left the turn, each way once as they follow.
fn ends_after_each_kill(script: Script) -> (usize, Vec<String>) {
    let seeded = Folder::new(&format!("{script:?}"));
    KeptProduct::new(&seeded.0, &Life::new(&seeded.0, None)).seed();

    let mut ends: Vec<String> = Vec::new();
    for moment in 0.. {
        let folder = seeded.copy(&format!("{script:?}_{moment}"));
        let Some(killed) = folder.kill(script, moment) else {
            return (moment, ends);
        };

        let restart = folder.start(script);
        restart.check(&format!("{script:?}, killed at {moment}, as {killed}"));
        let end = format!("{:?}: {}", restart.found, restart.held.told());
        if ends.last() != Some(&end) {
            ends.push(end);
        }
    }
    unreachable!("a life ends")
}

#[test]
fn a_turn_is_taken_up_again_where_the_process_that_took_it_up_died() {
    let script = Script::TwoRounds;
    let seeded = Folder::new("twice");
    KeptProduct::new(&seeded.0, &Life::new(&seeded.0, None)).seed();
    // The answer of the second round is on its way.
    let (left, _) = (0..)
        .map(|moment| (seeded.copy("left"), moment))
        .find(|(left, moment)| {
            left.kill(script, *moment);
            KeptProduct::new(&left.0, &Life::new(&left.0, None)).held().told()
                == "running \"One Two \""
        })
        .unwrap();

    let mut moments = 0;
    loop {
        let folder = left.copy(&format!("twice_{moments}"));
        let Some(killed) = folder.kill(script, moments) else {
            break;
        };

        let restart = folder.start(script);
        restart.check(&format!("taken up, and killed at {moments}, as {killed}"));
        assert_eq!(restart.held.told(), "completed \"One Two three\"");
        assert_eq!(restart.held.effects.len(), 2);
        moments += 1;
    }
    assert_eq!(moments, 18);
}

#[test]
fn a_turn_of_two_rounds_is_taken_up_wherever_its_process_died() {
    let (moments, ends) = ends_after_each_kill(Script::TwoRounds);

    assert_eq!(moments, 43);
    assert_eq!(
        ends,
        [
            r#"Question: completed "One Two three""#,
            r#"RunningTurn: interrupted """#,
            r#"RunningTurn: interrupted "One ""#,
            r#"RunningTurn: completed "One Two three""#,
            r#"Nothing: completed "One Two three""#,
        ]
    );
}

#[test]
fn a_turn_whose_answer_broke_is_taken_up_wherever_its_process_died() {
    let (moments, ends) = ends_after_each_kill(Script::Breaks);

    assert_eq!(moments, 26);
    assert_eq!(
        ends,
        [
            r#"Question: completed "Two three""#,
            r#"RunningTurn: interrupted """#,
            r#"RunningTurn: completed "Two three""#,
            r#"Nothing: completed "Two three""#,
        ]
    );
}

#[test]
fn a_turn_whose_words_are_sent_again_is_taken_up_wherever_its_process_died() {
    let (moments, ends) = ends_after_each_kill(Script::LostAtFirst);

    assert_eq!(moments, 26);
    assert_eq!(
        ends,
        [
            r#"Question: completed "Two three""#,
            r#"RunningTurn: interrupted """#,
            r#"RunningTurn: completed "Two three""#,
            r#"Nothing: completed "Two three""#,
        ]
    );
}

#[test]
fn a_question_that_was_refused_is_never_lost_on_its_way_back() {
    let (moments, ends) = ends_after_each_kill(Script::Refused);

    assert_eq!(moments, 11);
    assert_eq!(
        ends,
        [
            r#"Question: draft"#,
            r#"RunningTurn: interrupted """#,
            r#"Question: draft"#,
        ]
    );
}
