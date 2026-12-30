use crate::refusals::{CallRefusal, PassRefusal};
use crate::words::Words;

// Why a live call ended before it was asked to, or never began. Only these words of the service's are kept, so none is a person's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveCode {
    Refused(CallRefusal),
    ProviderFailed,
    // It reached the longest a live call may be.
    SessionLimit,
    // Nobody was heard for too long.
    Idle,
    // The service took the phone for gone.
    WentAway,
    Restarting,
    // The phone's own words. No door was reached.
    Offline,
    NoPass(PassRefusal),
    // The door answered what nobody can read.
    Unreadable,
    // The service's, by a word that this build does not know.
    Unnamed,
}

impl LiveCode {
    // The code of a live call as the service writes it, or the phone where it reached no door.
    pub fn new(code: &str) -> Option<LiveCode> {
        let own = [
            LiveCode::ProviderFailed,
            LiveCode::SessionLimit,
            LiveCode::Idle,
            LiveCode::WentAway,
            LiveCode::Restarting,
            LiveCode::Offline,
        ];

        let refused = CallRefusal::new(code).map(LiveCode::Refused);
        refused.or_else(|| own.into_iter().find(|own| own.code() == code))
    }

    pub fn code(self) -> &'static str {
        match self {
            LiveCode::Refused(refusal) => refusal.code(),
            LiveCode::ProviderFailed => "provider_failed",
            LiveCode::SessionLimit => "session_limit",
            LiveCode::Idle => "idle",
            LiveCode::WentAway => "went_away",
            LiveCode::Restarting => "restarting",
            LiveCode::Offline => "offline",
            LiveCode::NoPass(refusal) => refusal.code(),
            LiveCode::Unreadable => "invalid-answer",
            LiveCode::Unnamed => "other",
        }
    }
}

// What the service says while it listens. A turn's words come in pieces and then once whole, and the last message holds the whole call's.
#[derive(Clone, Debug, PartialEq)]
pub enum LiveMessage {
    Started,
    Text {
        turn: u64,
        more: Words,
    },
    Turn {
        turn: u64,
        words: Words,
    },
    Ended {
        code: Option<LiveCode>,
        words: Words,
    },
    Failed {
        code: LiveCode,
        words: Words,
    },
}

// What asking for the words of a live call that was cut off is answered with.
#[derive(Clone, Debug, PartialEq)]
pub enum LiveResult {
    Words(Words),
    // The service has not closed the call yet.
    Open,
    // It keeps the words no longer.
    Gone,
    Unknown,
    Unread,
}

#[cfg(test)]
mod tests {
    use sync_core::json::Json;

    use super::*;

    #[test]
    fn every_way_a_live_call_ends_in_the_shared_wire_has_a_name_here() {
        let wire = include_str!("../../../../api-contract/ai/wire/fixtures.json");
        let wire = Json::parse(wire.as_bytes()).unwrap();

        let endings = ["liveTerminals", "liveFirstFailures", "liveDispatchFailures"];
        for ending in endings {
            for (name, message) in wire.get(ending).unwrap().as_object().unwrap().members() {
                let code = message.get("code").unwrap().as_str();
                let named = code.map(|code| LiveCode::new(code).map(LiveCode::code));
                assert_eq!(named, code.map(Some), "{ending}: {name}");
            }
        }

        assert_eq!(LiveCode::new("offline"), Some(LiveCode::Offline));
        assert_eq!(LiveCode::new("ok"), None);
    }
}
