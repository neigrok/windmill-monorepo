use std::collections::VecDeque;

use crate::asking::NoAnswer;
use crate::consent::TurnedOn;
use crate::refusals::CallRefusal;
use crate::service::{Ask, LeavingPicture, Picture, ServiceHeard};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    NeedsPass { is_renewed: bool },
    // The pass is there, and the next picture leaves if the person lets it.
    AboutToLeave,
    Sent,
}

// Pictures on their way to the service, one after another. Nothing is tried a second time but under a new pass, so a question waits for no lost connection.
#[derive(Debug)]
pub struct Uploading {
    left: VecDeque<Picture>,
    phase: Phase,
    has_renewed_pass: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Uploaded {
    Listening,
    // Something else is to be asked now.
    Anew,
    // The next picture leaves once `leave` is given the person's word.
    Leaving,
    AllKept,
    GaveUp(NoAnswer),
}

impl Uploading {
    pub fn new(pictures: &[Picture]) -> Uploading {
        Uploading {
            left: pictures.iter().cloned().collect(),
            phase: Phase::NeedsPass { is_renewed: false },
            has_renewed_pass: false,
        }
    }

    // None while the person's word is waited for.
    pub fn ask(&self) -> Option<Ask<'_>> {
        match self.phase {
            Phase::NeedsPass { is_renewed } => Some(Ask::Pass { is_renewed }),
            Phase::AboutToLeave => None,
            Phase::Sent => self.left.front().map(LeavingPicture::new).map(Ask::Picture),
        }
    }

    pub fn is_about_to_leave(&self) -> bool {
        self.phase == Phase::AboutToLeave
    }

    pub fn leave(&mut self, _: TurnedOn) {
        match self.phase {
            Phase::AboutToLeave => self.phase = Phase::Sent,
            Phase::NeedsPass { .. } | Phase::Sent => {}
        }
    }

    pub fn hear(&mut self, heard: ServiceHeard) -> Uploaded {
        match (self.phase, heard) {
            (Phase::NeedsPass { .. }, ServiceHeard::PassReady) => {
                self.phase = Phase::AboutToLeave;
                Uploaded::Leaving
            }
            (Phase::NeedsPass { .. }, ServiceHeard::PassRefused(refusal)) => {
                Uploaded::GaveUp(NoAnswer::PassRefused(refusal))
            }
            (Phase::NeedsPass { .. } | Phase::Sent, ServiceHeard::Lost) => {
                Uploaded::GaveUp(NoAnswer::Offline)
            }
            (Phase::Sent, ServiceHeard::PictureKept) => {
                self.left.pop_front();
                self.has_renewed_pass = false;
                self.phase = Phase::NeedsPass { is_renewed: false };
                match self.left.is_empty() {
                    true => Uploaded::AllKept,
                    false => Uploaded::Anew,
                }
            }
            (Phase::Sent, ServiceHeard::Refused(CallRefusal::PassExpired))
                if !self.has_renewed_pass =>
            {
                self.has_renewed_pass = true;
                self.phase = Phase::NeedsPass { is_renewed: true };
                Uploaded::Anew
            }
            (Phase::Sent, ServiceHeard::Refused(refusal)) => {
                Uploaded::GaveUp(NoAnswer::Refused(refusal))
            }
            (Phase::Sent, ServiceHeard::Unreadable) => Uploaded::GaveUp(NoAnswer::Unreadable),
            (
                Phase::NeedsPass { .. },
                ServiceHeard::PictureKept
                | ServiceHeard::Event(_)
                | ServiceHeard::Refused(_)
                | ServiceHeard::Unreadable,
            )
            | (
                Phase::Sent,
                ServiceHeard::PassReady | ServiceHeard::PassRefused(_) | ServiceHeard::Event(_),
            )
            | (
                Phase::AboutToLeave,
                ServiceHeard::PassReady
                | ServiceHeard::PassRefused(_)
                | ServiceHeard::PictureKept
                | ServiceHeard::Event(_)
                | ServiceHeard::Refused(_)
                | ServiceHeard::Lost
                | ServiceHeard::Unreadable,
            ) => Uploaded::Listening,
        }
    }
}
