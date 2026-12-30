use sync_core::json::{Json, ObjectBuilder};

// What the host last reported of who is before the engine. So far one word, said at the start: whether anybody is. A process the system started with no person before it, a job that sends what is left, says nobody.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Presence {
    present: bool,
}

impl Presence {
    pub fn new(present: bool) -> Self {
        Self { present }
    }

    // Whether anybody is before the engine.
    pub fn present(&self) -> bool {
        self.present
    }

    pub fn to_json(&self) -> Json {
        ObjectBuilder::new().bool("present", self.present).object()
    }

    // The part its form holds, where this build wrote it.
    pub(crate) fn decode(presence: &Json) -> Option<Self> {
        let [(name, present)] = presence.as_object()?.members() else {
            return None;
        };
        if &**name != "present" {
            return None;
        }

        match present {
            Json::Bool(present) => Some(Self::new(*present)),
            Json::Null | Json::Number(_) | Json::String(_) | Json::Array(_) | Json::Object(_) => {
                None
            }
        }
    }
}
