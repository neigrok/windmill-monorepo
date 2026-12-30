use std::fmt;

use sync_core::json::Json;

use crate::ids::CallId;
use crate::live::{LiveCode, LiveMessage};
use crate::wire::allowance::Allowance;
use crate::wire::shapes::{Amount, whole_object};
use crate::words::Words;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reading {
    // The first message says whether the service listens.
    First,
    Rest,
    Over,
}

// One session of the door to live words, as its messages are read. After its last, or one that nobody can read, nothing more is heard.
pub struct LiveReader {
    call: CallId,
    reading: Reading,
    allowance: Option<Allowance>,
}

impl LiveReader {
    pub const SUBPROTOCOL: &'static str = "wm-live.v1";
    // What was said until now is to be settled.
    pub const COMMIT: &'static str = r#"{"type":"commit"}"#;
    pub const END: &'static str = r#"{"type":"end"}"#;

    pub fn new(call: CallId) -> LiveReader {
        LiveReader {
            call,
            reading: Reading::First,
            allowance: None,
        }
    }

    // Where the door of a call stands. The label tells the service what the caller is doing, for its own figures.
    pub fn path(call: &CallId, label: &str) -> String {
        format!("/v1/calls/{}/transcription?label={label}", call.as_str())
    }

    // None where the message breaks the wire's rules.
    pub fn hear(&mut self, text: &str) -> Option<LiveMessage> {
        let message = Json::parse(text.as_bytes()).ok();
        let message = message.and_then(|message| self.read(&message));

        self.reading = match &message {
            Some(LiveMessage::Started | LiveMessage::Text { .. } | LiveMessage::Turn { .. }) => {
                Reading::Rest
            }
            Some(LiveMessage::Ended { .. } | LiveMessage::Failed { .. }) | None => Reading::Over,
        };
        message
    }

    pub fn has_started(&self) -> bool {
        self.reading == Reading::Rest
    }

    // What the service said is left, where its last message told it.
    pub fn allowance(&self) -> Option<Allowance> {
        self.allowance
    }

    fn read(&mut self, message: &Json) -> Option<LiveMessage> {
        let kind = message.get("type")?.as_str()?;

        match (self.reading, kind) {
            (Reading::Over, _) => None,
            (Reading::First | Reading::Rest, "started") => {
                let started = whole_object(message, &["type", "callId", "remainingSeconds"])?;
                started.get("remainingSeconds")?.as_number()?.safe_count()?;
                let is_this = started.get("callId")?.as_str()? == self.call.as_str();

                is_this.then_some(LiveMessage::Started)
            }
            (Reading::First, "failed") => {
                let last = LastMessage::new(message)?;
                let is_nothing = last.words.as_str().is_empty() && last.costs_nothing;

                self.allowance = last.allowance;
                is_nothing.then(|| last.message())
            }
            (Reading::First, _) => None,
            (Reading::Rest, "text") => {
                let text = whole_object(message, &["type", "turn", "delta"])?;

                Some(LiveMessage::Text {
                    turn: LiveReader::turn(message)?,
                    more: Words::new(text.get("delta")?.as_str()?.to_owned()),
                })
            }
            (Reading::Rest, "turn") => {
                let turn = whole_object(message, &["type", "turn", "text"])?;

                Some(LiveMessage::Turn {
                    turn: LiveReader::turn(message)?,
                    words: Words::new(turn.get("text")?.as_str()?.to_owned()),
                })
            }
            (Reading::Rest, _) => {
                let last = LastMessage::new(message)?;

                self.allowance = last.allowance;
                Some(last.message())
            }
        }
    }

    // The service counts the turns of a session from one.
    fn turn(message: &Json) -> Option<u64> {
        message.get("turn")?.as_number()?.safe_count().filter(|turn| *turn > 0)
    }
}

// Its messages may be of an answer.
impl fmt::Debug for LiveReader {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "LiveReader({:?})", self.reading)
    }
}

// The one that ends a session: all it heard, and what that cost.
pub(crate) struct LastMessage {
    has_failed: bool,
    code: Option<LiveCode>,
    words: Words,
    costs_nothing: bool,
    allowance: Option<Allowance>,
}

impl LastMessage {
    const LONGEST_CODE: usize = 64;

    pub fn new(message: &Json) -> Option<LastMessage> {
        let has_failed = message.get("type")?.as_str()? == "failed";
        let code = message.get("code")?;
        let code = match *code == Json::Null {
            true => None,
            false => Some(LastMessage::code(code.as_str()?)?),
        };

        let is_told_whole = match has_failed {
            true => {
                whole_object(
                    message,
                    &["type", "code", "text", "seconds", "charged", "allowance"],
                )?;
                code.is_some()
            }
            false => {
                let names = [
                    "type",
                    "stop",
                    "code",
                    "text",
                    "seconds",
                    "charged",
                    "allowance",
                ];
                whole_object(message, &names)?;
                let is_ended = message.get("type")?.as_str()? == "ended";
                let is_stop = match message.get("stop")?.as_str()? {
                    "completed" => code.is_none(),
                    "cut" => code.is_some(),
                    _ => false,
                };
                is_ended && is_stop
            }
        };

        let seconds = message.get("seconds")?.as_number()?.safe_count()?;
        let charged = message.get("charged")?;
        let is_free = *charged == Json::Null || Amount::parse(charged)?.is_nothing();
        is_told_whole.then_some(LastMessage {
            has_failed,
            code,
            words: Words::new(message.get("text")?.as_str()?.to_owned()),
            costs_nothing: seconds == 0 && is_free,
            allowance: Allowance::told(message)?,
        })
    }

    pub fn into_words(self) -> Words {
        self.words
    }

    // Small letters, with one line between two of its words. One that this build has no name for still ends the session.
    fn code(code: &str) -> Option<LiveCode> {
        let is_word =
            |word: &str| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase());
        let is_code = code.len() <= LastMessage::LONGEST_CODE && code.split('_').all(is_word);

        is_code.then(|| LiveCode::new(code).unwrap_or(LiveCode::Unnamed))
    }

    fn message(self) -> LiveMessage {
        match self.code {
            Some(code) if self.has_failed => LiveMessage::Failed {
                code,
                words: self.words,
            },
            code => LiveMessage::Ended {
                code,
                words: self.words,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use sync_core::jcs::Canonical;

    use super::*;

    fn wire() -> Json {
        let wire = include_str!("../../../../../api-contract/ai/wire/fixtures.json");
        Json::parse(wire.as_bytes()).unwrap()
    }

    fn call() -> CallId {
        CallId::new("abcdefghijklmnopqrstuv").unwrap()
    }

    // A session whose first message was heard.
    fn open() -> LiveReader {
        let mut reader = LiveReader::new(call());
        let started =
            r#"{"callId":"abcdefghijklmnopqrstuv","remainingSeconds":60,"type":"started"}"#;
        assert_eq!(reader.hear(started), Some(LiveMessage::Started));

        reader
    }

    fn told(message: Option<LiveMessage>) -> String {
        match message {
            None => "unreadable".to_owned(),
            Some(LiveMessage::Started) => "started".to_owned(),
            Some(LiveMessage::Text { turn, more }) => format!("text {turn} {}", more.as_str()),
            Some(LiveMessage::Turn { turn, words }) => format!("turn {turn} {}", words.as_str()),
            Some(LiveMessage::Ended { code, words }) => {
                format!("ended {:?} {}", code.map(LiveCode::code), words.as_str())
            }
            Some(LiveMessage::Failed { code, words }) => {
                format!("failed {} {}", code.code(), words.as_str())
            }
        }
    }

    #[test]
    fn a_session_of_the_shared_wire_is_heard_from_its_start_to_its_last_message() {
        let wire = wire();
        let mut reader = LiveReader::new(call());

        let messages = wire.get("liveEvents").unwrap().as_array().unwrap().iter();
        let heard: Vec<(String, bool)> = messages
            .map(|message| {
                let text = Canonical::new(message).into_string();
                (told(reader.hear(&text)), reader.has_started())
            })
            .collect();

        assert_eq!(
            heard,
            [
                ("started".to_owned(), true),
                ("text 1 Hello".to_owned(), true),
                ("turn 1 Hello".to_owned(), true),
                ("ended None Hello".to_owned(), false),
                // Nobody listens any more.
                ("unreadable".to_owned(), false),
            ]
        );
        assert!(reader.allowance().unwrap().writes_down_speech());
    }

    #[test]
    fn every_last_message_of_the_shared_wire_ends_an_open_session() {
        let wire = wire();
        let endings = wire.get("liveTerminals").unwrap().as_object().unwrap().members().iter();

        for (name, message) in endings {
            let mut reader = open();
            let heard = told(reader.hear(&Canonical::new(message).into_string()));

            let kind = message.get("type").unwrap().as_str().unwrap();
            let code = message.get("code").unwrap().as_str();
            let words = message.get("text").unwrap().as_str().unwrap();
            let expected = match kind {
                "failed" => format!("failed {} {words}", code.unwrap()),
                _ => format!("ended {code:?} {words}"),
            };
            assert_eq!((heard, reader.has_started()), (expected, false), "{name}");
        }
    }

    #[test]
    fn a_door_that_takes_nobody_says_so_first_with_no_words_and_no_cost() {
        let wire = wire();

        for refusals in ["liveFirstFailures", "liveDispatchFailures"] {
            for (name, message) in wire.get(refusals).unwrap().as_object().unwrap().members() {
                let mut reader = LiveReader::new(call());
                let heard = told(reader.hear(&Canonical::new(message).into_string()));
                assert_eq!(heard, format!("failed {name} "), "{refusals}");
            }
        }

        let first = |message: &str| told(LiveReader::new(call()).hear(message));
        let failed = |text: &str, seconds: u64, charged: &str| {
            format!(
                r#"{{"allowance":null,"charged":"{charged}","code":"busy","seconds":{seconds},"text":"{text}","type":"failed"}}"#
            )
        };
        assert_eq!(first(&failed("", 0, "0")), "failed busy ");
        assert_eq!(first(&failed("Big task", 0, "0")), "unreadable");
        assert_eq!(first(&failed("", 1, "0")), "unreadable");
        assert_eq!(first(&failed("", 0, "0.01")), "unreadable");
        assert_eq!(
            first(r#"{"delta":"Big task","turn":1,"type":"text"}"#),
            "unreadable"
        );
    }

    #[test]
    fn a_message_that_breaks_the_wire_s_rules_is_none_and_the_last_of_its_session() {
        let ended = |code: &str, stop: &str| {
            format!(
                r#"{{"allowance":null,"charged":null,"code":{code},"seconds":1,"stop":"{stop}","text":"Big task","type":"ended"}}"#
            )
        };
        let broken = [
            "Big task".to_owned(),
            "{}".to_owned(),
            r#"{"type":"more"}"#.to_owned(),
            r#"{"callId":"another-call-of-somebody","remainingSeconds":60,"type":"started"}"#
                .to_owned(),
            r#"{"delta":"Big task","turn":0,"type":"text"}"#.to_owned(),
            r#"{"delta":"Big task","more":1,"turn":1,"type":"text"}"#.to_owned(),
            r#"{"text":7,"turn":1,"type":"turn"}"#.to_owned(),
            ended(r#""idle""#, "completed"),
            ended("null", "cut"),
            ended("null", "failed"),
            ended(r#""Idle""#, "cut"),
            ended(r#""idle_""#, "cut"),
            ended(&format!(r#""{}""#, "a".repeat(65)), "cut"),
        ];

        for message in broken {
            let mut reader = open();
            assert_eq!(told(reader.hear(&message)), "unreadable", "{message}");

            let turn = r#"{"text":"Big task","turn":1,"type":"turn"}"#;
            assert_eq!(told(reader.hear(turn)), "unreadable", "after {message}");
        }
    }

    #[test]
    fn a_code_that_this_build_does_not_know_ends_the_session_as_one_without_a_name() {
        let mut reader = open();
        let ended = r#"{"allowance":null,"charged":null,"code":"big_task","seconds":1,"stop":"cut","text":"Big task","type":"ended"}"#;

        let heard = told(reader.hear(ended));
        assert_eq!(heard, r#"ended Some("other") Big task"#);
    }

    #[test]
    fn what_is_sent_is_written_as_in_the_shared_wire() {
        let wire = wire();
        let frames = wire.get("liveFrames").unwrap().as_array().unwrap().iter();
        let frames: Vec<String> = frames.map(|frame| Canonical::new(frame).into_string()).collect();

        // Talk gives the service no words to listen for.
        assert_eq!(frames[1..], [LiveReader::COMMIT, LiveReader::END]);
        assert_eq!(
            LiveReader::path(&call(), "talk"),
            "/v1/calls/abcdefghijklmnopqrstuv/transcription?label=talk"
        );
        assert_eq!(format!("{:?}", open()), "LiveReader(Rest)");
    }
}
