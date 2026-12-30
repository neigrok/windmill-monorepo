use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use device_ai::ids::CallId;
use device_ai::live::{LiveCode, LiveMessage, LiveResult};
use device_ai::words::Words;
use device_journal::talk::passage::Utf16Range;
use device_journal::talk::pause_rule::Energy;
use device_journal::talk::recovery::{RecoveryCause, RecoveryEnd};
use device_journal::talk::step::{SentFrame, TakeInput, TakeOrder, TakePhase, TalkPhase};
use device_journal::talk::take::{EndCause, TakeEnd};
use device_kit::day::EpochMillis;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

// One of the shared stories: what a phone holds, what happens to it step by step, and what each step gives.
pub struct Story {
    name: String,
    json: Json,
}

// What happens at a step. Three things happen to the phone and not to a take.
pub enum Happening {
    Input(TakeInput),
    // The clock is so many seconds ahead of UTC from here on.
    Zone(i32),
    // Another hand wrote the page.
    Changed(Json),
    // The last step's saves were not all taken, and this is what the store holds.
    Unsaved { page: Json, mark: Json },
}

impl Happening {
    // How many are captured, a tenth of a second each.
    pub fn frames(&self) -> u64 {
        if let Happening::Input(TakeInput::Frames(energies)) = self {
            return energies.len() as u64;
        }
        0
    }

    pub fn is_press(&self) -> bool {
        matches!(self, Happening::Input(TakeInput::Press | TakeInput::Listen))
    }
}

pub struct StoryStep {
    pub at: EpochMillis,
    pub happening: Happening,
    pub out: Json,
}

impl StoryStep {
    // After the last of its frames.
    pub fn ends_at(&self) -> EpochMillis {
        self.at.plus_millis(100 * self.happening.frames() as i64)
    }
}

impl Story {
    // The pauses and the saves are held beside the rules they are of, and nothing else may be there.
    pub fn all() -> Vec<Story> {
        let talk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../api-contract/journal/talk");
        let files = |folder: &Path| -> BTreeSet<PathBuf> {
            let files = fs::read_dir(folder).unwrap().map(|file| file.unwrap().path());
            files.filter(|path| path.extension() == Some(OsStr::new("json"))).collect()
        };
        let beside = ["pauses.json", "saves.json"].map(|name| talk.join(name));
        assert_eq!(files(&talk), BTreeSet::from(beside));

        let stories = files(&talk.join("takes")).into_iter().map(|path| {
            let json = Json::parse(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(Story::text(&json, "format"), "journal-take/v1");
            Story {
                name: Story::text(&json, "name"),
                json,
            }
        });
        stories.collect()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn given(&self, member: &str) -> &Json {
        self.json.get("given").unwrap().get(member).unwrap()
    }

    pub fn offset_seconds(&self) -> i32 {
        Story::integer(self.given("offsetSeconds")) as i32
    }

    pub fn calls(&self) -> Vec<CallId> {
        let calls = self.given("callIds").as_array().unwrap().iter();
        calls.map(|call| CallId::new(call.as_str().unwrap()).unwrap()).collect()
    }

    pub fn end(&self) -> &Json {
        self.json.get("end").unwrap()
    }

    pub fn recovered(&self) -> &Json {
        self.json.get("recovered").unwrap()
    }

    pub fn steps(&self) -> Vec<StoryStep> {
        let steps = self.json.get("steps").unwrap().as_array().unwrap().iter();
        let steps = steps.map(|step| StoryStep {
            at: EpochMillis::new(Story::integer(step.get("at").unwrap())),
            happening: Story::happening(step.get("in").unwrap()),
            out: step.get("out").unwrap().clone(),
        });
        steps.collect()
    }

    fn happening(json: &Json) -> Happening {
        let [(name, value)] = json.as_object().unwrap().members() else {
            panic!("one thing happens a step");
        };
        let call = || CallId::new(&Story::text(value, "callId")).unwrap();

        Happening::Input(match &**name {
            "press" => TakeInput::Press,
            "listen" => TakeInput::Listen,
            "checked" => TakeInput::Checked {
                may_begin: value.as_bool().unwrap(),
            },
            "end" => TakeInput::End,
            "undo" => TakeInput::Undo,
            "frames" => TakeInput::Frames(Story::energies(value)),
            "background" => TakeInput::LeftFront,
            "microphoneTaken" => TakeInput::MicrophoneTaken,
            "captureFailed" => TakeInput::CaptureFailed,
            "heard" => TakeInput::Heard {
                call: call(),
                message: Story::message(value.get("message").unwrap()),
            },
            "lost" => TakeInput::Lost(call()),
            "unopened" => TakeInput::Unopened {
                call: call(),
                code: Story::code(value).unwrap(),
            },
            "unreadable" => TakeInput::Unreadable(call()),
            "result" => TakeInput::Result {
                call: call(),
                result: Story::result(value),
            },
            "recover" => TakeInput::Recover,
            "clock" => TakeInput::Wake,
            "zone" => return Happening::Zone(Story::integer(value) as i32),
            "changed" => return Happening::Changed(value.clone()),
            "unsaved" => {
                return Happening::Unsaved {
                    page: value.get("page").unwrap().clone(),
                    mark: value.get("mark").unwrap().clone(),
                };
            }
            other => panic!("nothing that happens is called {other}"),
        })
    }

    // Each a value, or a value and how often it comes in a row.
    fn energies(list: &Json) -> Vec<Energy> {
        let runs = list.as_array().unwrap().iter().map(|item| match item.as_array() {
            Some([value, count]) => (value, Story::integer(count) as usize),
            Some(run) => panic!("a run is a value and its count, not {} items", run.len()),
            None => (item, 1),
        });

        runs.flat_map(|(value, count)| vec![Energy::new(Story::integer(value) as u64); count])
            .collect()
    }

    fn message(json: &Json) -> LiveMessage {
        let words = |member: &str| Words::new(Story::text(json, member));
        let turn = || Story::integer(json.get("turn").unwrap()) as u64;

        match Story::text(json, "type").as_str() {
            "started" => LiveMessage::Started,
            "text" => LiveMessage::Text {
                turn: turn(),
                more: words("delta"),
            },
            "turn" => LiveMessage::Turn {
                turn: turn(),
                words: words("text"),
            },
            "ended" => LiveMessage::Ended {
                code: Story::code(json),
                words: words("text"),
            },
            "failed" => LiveMessage::Failed {
                code: Story::code(json).unwrap(),
                words: words("text"),
            },
            other => panic!("no message is a {other}"),
        }
    }

    fn result(json: &Json) -> LiveResult {
        if let Some(message) = json.get("message") {
            return LiveResult::Words(Words::new(Story::text(message, "text")));
        }

        match json.get("code").and_then(Json::as_str) {
            Some("conflict") => LiveResult::Open,
            Some("result_gone") => LiveResult::Gone,
            Some("call_unknown") => LiveResult::Unknown,
            Some(other) => panic!("no result is refused as {other}"),
            None => LiveResult::Unread,
        }
    }

    // None where the story names none. One the phone has no name for fails the test.
    fn code(json: &Json) -> Option<LiveCode> {
        json.get("code")?.as_str().map(|code| LiveCode::new(code).unwrap())
    }

    fn text(json: &Json, member: &str) -> String {
        json.get(member).unwrap().as_str().unwrap().to_owned()
    }

    fn integer(json: &Json) -> i64 {
        json.as_number().unwrap().safe_integer().unwrap()
    }
}

// What the rules answer, in the stories' own words.
pub struct Told;

impl Told {
    pub fn integer(value: i64) -> Json {
        Json::Number(Number::integer(value))
    }

    fn pair(first: u64, last: u64) -> Json {
        let pair = [first, last].map(|value| Json::Number(Number::count(value)));
        Json::Array(Box::new(pair))
    }

    pub fn range(range: Utf16Range) -> Json {
        Told::pair(range.start() as u64, range.end() as u64)
    }

    pub fn phase(phase: TalkPhase) -> &'static str {
        match phase {
            TalkPhase::Take(TakePhase::Connecting) => "connecting",
            TalkPhase::Take(TakePhase::Listening) => "listening",
            TalkPhase::Take(TakePhase::Bridging) => "bridging",
            TalkPhase::Take(TakePhase::Ending) => "ending",
            TalkPhase::Take(TakePhase::Ended) => "ended",
            TalkPhase::Recovering => "recovering",
            TalkPhase::Recovered => "recovered",
        }
    }

    pub fn order(order: &TakeOrder) -> Json {
        let (name, value) = match order {
            TakeOrder::OpenMicrophone => ("microphone", "open"),
            TakeOrder::CloseMicrophone => ("microphone", "closed"),
            TakeOrder::CloseDoor(call) => ("close", call.as_str()),
            TakeOrder::OpenDoor(call) => ("open", call.as_str()),
            TakeOrder::ReadResult(call) => ("read", call.as_str()),
        };

        ObjectBuilder::new().str(name, value).object()
    }

    pub fn sent(frame: &SentFrame) -> Json {
        let sent = match frame {
            SentFrame::Audio { first, last } => {
                ObjectBuilder::new().json("audio", Told::pair(*first, *last))
            }
            SentFrame::Commit => ObjectBuilder::new().str("type", "commit"),
            SentFrame::End => ObjectBuilder::new().str("type", "end"),
        };

        sent.object()
    }

    pub fn end(end: Option<TakeEnd>) -> Json {
        let Some(end) = end else {
            return Json::Null;
        };
        let cause = match end.cause() {
            EndCause::Person => "person",
            EndCause::Limit => "limit",
            EndCause::DayEnd => "dayEnd",
            EndCause::LeftFront => "background",
            EndCause::Microphone => "microphone",
            EndCause::Capture => "capture",
            EndCause::PageFull => "pageFull",
            EndCause::Refused => "refused",
            EndCause::Service => "service",
            EndCause::Bridge => "bridge",
            EndCause::Defect => "defect",
        };

        ObjectBuilder::new()
            .str("cause", cause)
            .str_or_null("code", end.code().map(LiveCode::code))
            .bool("heard", end.is_heard())
            .count("turns", end.turns() as u64)
            .count("commits", end.commits() as u64)
            .count("bridges", end.bridges() as u64)
            .object()
    }

    pub fn recovered(end: Option<RecoveryEnd>) -> Json {
        let Some(end) = end else {
            return Json::Null;
        };
        let cause = match end.cause() {
            RecoveryCause::Recovered => "recovered",
            RecoveryCause::Dropped => "dropped",
            RecoveryCause::Press => "press",
            RecoveryCause::Undo => "undo",
        };

        ObjectBuilder::new().str("cause", cause).count("answered", end.answered() as u64).object()
    }
}
