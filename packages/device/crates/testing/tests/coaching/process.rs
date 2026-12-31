use std::iter;
use std::path::Path;

use device_account::ai_answers::AiFeature;
use device_account::event_queue::EventSource;
use device_app::coach_turn::{CoachTurn, TurnNext};
use device_app::device::{Device, DeviceStart};
use device_app::service_line::SentCall;
use device_app::turn::Turn;
use device_kit::store::DataPlace;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::instance::presence::Presence;

use crate::desk::go_on;
use crate::kills::Folder;
use crate::wire::Reply;

// One process of the app, whose person has no account and has turned Coach on.
pub struct Process(pub Device);

impl Process {
    pub fn new(folder: &Folder) -> Process {
        let place = DataPlace::new(&folder.0, &folder.0);
        let zones = Path::new("/usr/share/zoneinfo");
        let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", zones);
        let device = Device::new(&place, &start);
        device.answer_ai(AiFeature::Coach, true);

        Process(device)
    }

    // What goes to our own figures, but for how long it took and the build.
    pub fn figures(&self, turn: &CoachTurn) -> Vec<String> {
        let source = EventSource::new("1.0.0", "1", "1", "test");
        assert_eq!(self.0.record_turn(turn, &source), Turn::default());

        let batch = self.0.next_events().0.unwrap();
        let body = Json::parse(batch.body().as_bytes()).unwrap();
        let events = body.get("events").unwrap().as_array().unwrap().iter();
        events
            .map(|event| {
                let name = event.get("name").unwrap().as_str().unwrap();
                let properties = event.get("props").unwrap().as_object().unwrap();
                let told = properties.members().iter();
                let left_out = ["build", "duration_ms", "environment", "release", "version"];
                let told = told.filter(|(name, _)| !left_out.contains(&&**name));
                let told =
                    told.map(|(name, value)| format!("{name} {}", Canonical::new(value).as_str()));
                format!("{name}: {}", told.collect::<Vec<String>>().join(", "))
            })
            .collect()
    }
}

pub fn sent(turn: &CoachTurn) -> SentCall {
    match go_on(turn) {
        TurnNext::Sends(sent) => sent,
        TurnNext::Steps
        | TurnNext::NeedsPass { .. }
        | TurnNext::Asks(_)
        | TurnNext::Waits
        | TurnNext::Over(_) => {
            unreachable!("the service is asked")
        }
    }
}

pub fn call(sent: &SentCall) -> &str {
    sent.path().split('/').nth(3).unwrap()
}

// The events of one answer: its words, piece by piece, and then the parts of the whole message.
pub fn answer(sent: &SentCall, words: &[&str], stop: &str, parts: &str) -> Vec<Vec<u8>> {
    let call = call(sent);
    let started = format!(r#"{{"callId":"{call}","served":"medium","maxTokens":2000}}"#);
    let ended = format!(
        r#"{{"stop":"{stop}","message":{{"role":"assistant","parts":[{parts}],"carry":"opaque"}},"charged":"0","allowance":null}}"#
    );
    let words = words.iter().map(|words| ("text", format!(r#"{{"delta":"{words}"}}"#)));
    let events = iter::once(("started", started)).chain(words).chain([("ended", ended)]);

    let numbered = events.zip(1..);
    numbered
        .map(|((name, data), id)| Reply::event(id, name, &Json::parse(data.as_bytes()).unwrap()))
        .collect()
}
