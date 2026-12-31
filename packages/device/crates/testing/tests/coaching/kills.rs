use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::{env, process};

use device_ai::ids::CallId;
use device_ai::passes::{PassDesk, PassNumber, PassSeat};
use device_ai::refusals::CallRefusal;
use device_ai::wire::request::Method;
use device_app::coach_turn::{CoachAsk, CoachTurn, TurnNext};
use device_app::service_line::SentCall;
use device_coach::end::TurnOver;
use device_coach::profile::Profile;
use sync_core::json::Json;

use crate::kept::{Held, KeptProduct};
use crate::phone::Phone;
use crate::wire::{self, PlayedClock, Reply};

// One process of the app, from its start to its end or to the so-many-th moment at which it is killed.
pub struct Life {
    folder: PathBuf,
    killed_at: Option<usize>,
    moments: AtomicUsize,
}

impl Life {
    pub fn new(folder: &Path, killed_at: Option<usize>) -> Arc<Life> {
        Arc::new(Life {
            folder: folder.to_owned(),
            killed_at,
            moments: AtomicUsize::new(0),
        })
    }

    pub fn passes(&self, moment: &str) {
        if self.killed_at == Some(self.moments.fetch_add(1, Ordering::SeqCst)) {
            println!("killed as {moment}");
            process::abort();
        }
    }

    // What the world outside the app saw, which outlives it.
    pub fn wrote(&self, line: &str) {
        let ledger = self.folder.join("ledger");
        let mut ledger = OpenOptions::new().create(true).append(true).open(ledger).unwrap();
        writeln!(ledger, "{line}").unwrap();
    }

    pub fn ledger(&self) -> Vec<String> {
        let ledger = fs::read_to_string(self.folder.join("ledger")).unwrap_or_default();
        ledger.lines().map(str::to_owned).collect()
    }
}

// What the service does with each call, by its first letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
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

    fn answer(self, call: &str, is_first: bool) -> Vec<Vec<u8>> {
        let json = |data: String| Json::parse(data.as_bytes()).unwrap();
        let started = json(format!(
            r#"{{"callId":"{call}","served":"small","maxTokens":100}}"#
        ));
        let text = |text: &str| json(format!(r#"{{"delta":"{text}"}}"#));
        let ended = |stop: &str, parts: &str| {
            json(format!(
                r#"{{"stop":"{stop}","message":{{"role":"assistant","parts":[{parts}],"carry":"opaque"}},"charged":"0","allowance":null}}"#
            ))
        };
        let calls = r#"{"toolCall":{"id":"first","name":"write","input":{}}},{"toolCall":{"id":"second","name":"write","input":{}}}"#;

        let events = if self == Script::TwoRounds && is_first {
            vec![
                ("started", started),
                ("text", text("One ")),
                ("ended", ended("tool_calls", calls)),
            ]
        } else {
            vec![
                ("started", started),
                ("text", text("Two ")),
                ("text", text("three")),
                ("ended", ended("completed", r#"{"text":"Two three"}"#)),
            ]
        };
        let numbered = events.into_iter().zip(1..);
        numbered.map(|((name, data), id)| Reply::event(id, name, &data)).collect()
    }

    // What is answered to one request. A call is taken on once, by its id, and answered from that again and again.
    pub fn reply(self, life: &Life, sent: &SentCall) -> Reply {
        let mut path = sent.path().split('/').skip(3);
        let call = path.next().unwrap();
        let after = path.next().unwrap().split_once("?after=");
        let after: usize = after.map_or(0, |(_, after)| after.parse().unwrap());
        let (method, sends_words) = match sent.method() {
            Method::Put => ("PUT", true),
            Method::Get => ("GET", false),
        };
        let taken = format!("taken {call}");
        let is_taken = life.ledger().contains(&taken);
        life.wrote(&format!("{method} {call}"));

        if self == Script::Refused && sends_words {
            return Reply::Refused(CallRefusal::SubjectExhausted);
        }
        if !is_taken && !sends_words {
            return Reply::Refused(CallRefusal::CallUnknown);
        }
        if !is_taken {
            life.wrote(&taken);
        }
        if self == Script::LostAtFirst && !is_taken {
            return Reply::Nothing;
        }

        let is_first = life.ledger().iter().find(|line| line.starts_with("taken ")) == Some(&taken);
        let mut events = self.answer(call, is_first).split_off(after);
        if self == Script::Breaks && sends_words {
            events.truncate(2);
        }
        Reply::Events(events)
    }
}

pub fn profile() -> Arc<Profile> {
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
fn start_app(script: Script, life: &Arc<Life>) -> Option<TurnOver> {
    let product = KeptProduct::new(&life.folder, life);
    let begin = match Found::new(&product.held()) {
        Found::RunningTurn => CoachTurn::taking_up,
        Found::Question => CoachTurn::new,
        Found::Nothing => return None,
    };
    let calls = ["A", "B", "C"].map(|letter| CallId::new(&letter.repeat(22)).unwrap());
    let clock = PlayedClock::new(1_000);
    let passes = Arc::new(Mutex::new(PassDesk::new()));
    let ask = CoachAsk::new(Box::new(product), profile(), PassSeat::Installation);
    let turn = begin(
        ask,
        Phone::new(true).ports(calls.to_vec()),
        passes,
        Box::new(clock.clone()),
    );

    loop {
        life.passes("the turn is asked what to do");
        let (next, left) = turn.next();
        match next {
            TurnNext::Over(over) => return Some(over),
            TurnNext::Steps => {
                turn.step();
            }
            TurnNext::Asks(_) => unreachable!("none of its abilities asks a service"),
            TurnNext::Waits => {
                clock.goes_on(left);
                turn.wake();
            }
            TurnNext::NeedsPass { .. } => {
                life.passes("a pass is found");
                turn.hear_pass(Ok(PassNumber::new(1)));
            }
            TurnNext::Sends(sent) => {
                let reply = script.reply(life, &sent);
                life.passes("the service has taken the request");
                hear_reply(&turn, reply, || life.passes("a part of the answer came"));
            }
        }
    }
}

// Reads a reply to the end of what is listened to.
pub fn hear_reply(turn: &CoachTurn, reply: Reply, mut each: impl FnMut()) {
    for bytes in reply.begin(turn) {
        let (is_over, _) = wire::hear(turn, &bytes);
        each();
        if is_over {
            return;
        }
    }
    turn.end_answer();
}

pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        let folder = env::temp_dir().join(format!("coaching_{name}_{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    fn copy(&self, name: &str) -> Folder {
        let copy = Folder::new(name);
        let copied = Command::new("cp").arg("-R").arg(self.0.join(".")).arg(&copy.0).status();
        assert!(copied.unwrap().success());
        copy
    }

    // Another phone's folder, with all that Android copies of this one: the stores, and nothing beside them.
    pub fn copied(&self, name: &str) -> Folder {
        let other = Folder::new(name);
        let stores = self.0.join("stores");
        let copied = Command::new("cp").arg("-R").arg(stores).arg(&other.0).status();
        assert!(copied.unwrap().success());
        other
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
            .env("COACHING_FOLDER", &self.0)
            .env("COACHING_SCRIPT", format!("{script:?}"))
            .env("COACHING_KILLED_AT", moment.to_string())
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
            let (swept, asked): (Vec<&String>, Vec<&String>) =
                self.asked.iter().partition(|line| *line == "sweep");
            assert_eq!(swept.len(), 1, "{at}");
            assert!(
                asked.iter().all(|line| line.starts_with("GET ")),
                "{at}: {asked:?}"
            );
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
    let named = |script: &Script| format!("{script:?}") == said("COACHING_SCRIPT");
    let script = Script::ALL.into_iter().find(named).unwrap();
    let killed_at = said("COACHING_KILLED_AT").parse().unwrap();

    let life = Life::new(Path::new(&said("COACHING_FOLDER")), Some(killed_at));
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
    let left = (0..)
        .map_while(|moment| {
            let left = seeded.copy("left");
            left.kill(script, moment).map(|_| left)
        })
        .find(|left| {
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
    assert_eq!(moments, 15);
}

#[test]
fn a_turn_of_two_rounds_is_taken_up_wherever_its_process_died() {
    let (moments, ends) = ends_after_each_kill(Script::TwoRounds);

    assert_eq!(moments, 37);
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

    assert_eq!(moments, 22);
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

    assert_eq!(moments, 22);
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

    assert_eq!(moments, 12);
    assert_eq!(
        ends,
        [
            r#"Question: draft"#,
            r#"RunningTurn: interrupted """#,
            r#"Question: draft"#,
        ]
    );
}
