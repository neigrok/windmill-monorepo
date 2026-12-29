use sync_core::json::Json;

use crate::refusals::PassRefusal;

// One request to a door of the backend's that lets the phone to the AI service. All of them are posted. The credentials it goes with are not in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoorRequest {
    path: &'static str,
    body: String,
}

impl DoorRequest {
    pub(crate) fn new(path: &'static str, body: String) -> DoorRequest {
        DoorRequest { path, body }
    }

    pub fn path(&self) -> &'static str {
        self.path
    }

    pub fn body(&self) -> &str {
        &self.body
    }
}

// Why a door did not do what was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorFault {
    // No answer, or one that something on the way gave in the door's place.
    Lost,
    Refused(PassRefusal),
}

// What a door answered: its status and its whole body.
#[derive(Clone, Copy)]
pub struct DoorAnswer<'a> {
    status: u16,
    body: &'a [u8],
}

impl<'a> DoorAnswer<'a> {
    pub fn new(status: u16, body: &'a [u8]) -> DoorAnswer<'a> {
        DoorAnswer { status, body }
    }

    // The body of an answer that did what was asked.
    pub(crate) fn done(self, status: u16) -> Result<Json, DoorFault> {
        if self.status == status {
            return Json::parse(self.body).map_err(|_| DoorFault::Refused(PassRefusal::Unreadable));
        }

        match self.status {
            200..=299 => Err(DoorFault::Refused(PassRefusal::Unreadable)),
            404 => Err(DoorFault::Refused(PassRefusal::NotFound)),
            _ => Err(self.fault()),
        }
    }

    // The code of a refusal, whatever it says.
    pub(crate) fn code(self) -> Option<Box<str>> {
        let refused = Json::parse(self.body).ok()?;

        Some(refused.get("code")?.as_str()?.into())
    }

    pub(crate) fn status(self) -> u16 {
        self.status
    }

    // A code counts with its own status alone. A failure without one is of whatever stands in front of the door.
    fn fault(self) -> DoorFault {
        let refusal = self.code().and_then(|code| PassRefusal::at_door(&code));

        match refusal {
            Some(refusal) if refusal.status() == Some(self.status) => DoorFault::Refused(refusal),
            Some(_) | None if self.status >= 500 => DoorFault::Refused(PassRefusal::Proxy),
            Some(_) | None => DoorFault::Lost,
        }
    }
}
