use std::mem;

use crate::consent::TurnedOn;
use crate::ids::CallId;
use crate::refusals::{CallFailure, CallRefusal, PassRefusal, Weight};
use crate::service::{AnswerEnd, Ask, LeavingWords, Picture, Said, ServiceEvent, ServiceHeard};
use crate::uploading::{Uploaded, Uploading};
use crate::words::Words;

// How sure it is that the service took a call on, which is then paid for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Admission {
    // Every answer so far proves that it did not.
    None,
    Possible,
    Admitted,
}

// Why a call has no answer and is asked for no more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    Offline,
    PassRefused(PassRefusal),
    Refused(CallRefusal),
    TimedOut,
    Unreadable,
}

impl NoAnswer {
    // Whether it happened on the way to the service and may be over soon.
    fn is_temporary(self) -> bool {
        match self {
            NoAnswer::Offline => true,
            NoAnswer::PassRefused(refusal) => refusal.is_temporary(),
            NoAnswer::Refused(_) | NoAnswer::TimedOut | NoAnswer::Unreadable => false,
        }
    }
}

#[derive(Debug)]
enum Phase {
    NeedsPass { is_renewed: bool },
    // The words leave if the person lets them.
    AboutToLeave,
    Sent,
    // The service has let go of the pictures, so they go once more.
    SendingPictures(Uploading),
    Waiting { until: u64 },
}

// What a call is asked for with. An answer that is only read has no words left to send.
#[derive(Debug)]
enum Errand {
    Words { body: Words, pictures: Vec<Picture> },
    Reading,
}

// A refusal that may pass, and until when it is waited out.
#[derive(Clone, Copy, Debug)]
struct Waited {
    refusal: CallRefusal,
    until: u64,
}

// One call to the text door under one id, from the first sending to its last event: when to ask again and when no more. Moments are milliseconds of a clock that goes on while the phone sleeps.
#[derive(Debug)]
pub struct Asking {
    call: CallId,
    errand: Errand,
    phase: Phase,
    admission: Admission,
    give_up_at: u64,
    // Until when a refusal that passes is waited out. None until the words have left.
    refusals_until: Option<u64>,
    waited: Option<Waited>,
    last_event: Option<u64>,
    waits: u32,
    has_renewed_pass: bool,
    has_sent_pictures_again: bool,
    has_lost_an_answer: bool,
    is_asking_again: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Listening,
    // Something else is to be asked or waited for now.
    Anew,
    // What a person wrote leaves once `leave` is given their word.
    Leaving,
    Text(Words),
    Ended(AnswerEnd),
    Failed(CallFailure),
    GaveUp(NoAnswer),
}

impl Asking {
    // The longest a call can run and its answer be kept.
    pub const ASK_AGAIN_FOR_MS: u64 = 1_200_000;
    pub const REFUSAL_RETRY_MS: u64 = 30_000;

    pub fn new(call: CallId, body: Words, pictures: &[Picture], now: u64) -> Asking {
        let pictures = pictures.to_vec();
        Asking::with_errand(call, Errand::Words { body, pictures }, now)
    }

    // The answer of a call that an earlier process made. It holds none of the words, so it sends none.
    pub fn reading(call: CallId, now: u64) -> Asking {
        Asking {
            admission: Admission::Admitted,
            has_lost_an_answer: true,
            is_asking_again: true,
            ..Asking::with_errand(call, Errand::Reading, now)
        }
    }

    fn with_errand(call: CallId, errand: Errand, now: u64) -> Asking {
        Asking {
            call,
            errand,
            phase: Phase::NeedsPass { is_renewed: false },
            admission: Admission::None,
            give_up_at: now.saturating_add(Asking::ASK_AGAIN_FOR_MS),
            refusals_until: None,
            waited: None,
            last_event: None,
            waits: 0,
            has_renewed_pass: false,
            has_sent_pictures_again: false,
            has_lost_an_answer: false,
            is_asking_again: false,
        }
    }

    pub fn call(&self) -> &CallId {
        &self.call
    }

    pub fn admission(&self) -> Admission {
        self.admission
    }

    // Whether an answer was lost or put off, and none has begun to arrive since.
    pub fn is_asking_again(&self) -> bool {
        self.is_asking_again
    }

    // Whether an answer was lost on its way, and none has begun to arrive since. A refusal that is waited out is no such loss.
    pub fn is_reconnecting(&self) -> bool {
        self.is_asking_again && self.waited.is_none()
    }

    // Whether the words were ever sent, or there are none to send.
    pub fn has_left(&self) -> bool {
        match self.errand {
            Errand::Words { .. } => self.refusals_until.is_some(),
            Errand::Reading => true,
        }
    }

    // None while it waits, for its time or for the person's word.
    pub fn ask(&self) -> Option<Ask<'_>> {
        match &self.phase {
            Phase::NeedsPass { is_renewed } => Some(Ask::Pass {
                is_renewed: *is_renewed,
            }),
            Phase::Sent => Some(match (&self.errand, self.last_event) {
                (Errand::Words { body, .. }, None) => {
                    Ask::Words(LeavingWords::new(&self.call, body))
                }
                (Errand::Words { .. }, Some(_)) | (Errand::Reading, _) => Ask::Answer {
                    call: &self.call,
                    after: self.last_event,
                },
            }),
            Phase::SendingPictures(uploading) => uploading.ask(),
            Phase::AboutToLeave | Phase::Waiting { .. } => None,
        }
    }

    // When it is to be told the time, if it hears nothing before.
    pub fn until(&self) -> u64 {
        match self.phase {
            Phase::Waiting { until } => until,
            Phase::NeedsPass { .. }
            | Phase::AboutToLeave
            | Phase::Sent
            | Phase::SendingPictures(_) => self.give_up_at,
        }
    }

    pub fn is_about_to_leave(&self) -> bool {
        match &self.phase {
            Phase::AboutToLeave => true,
            Phase::SendingPictures(uploading) => uploading.is_about_to_leave(),
            Phase::NeedsPass { .. } | Phase::Sent | Phase::Waiting { .. } => false,
        }
    }

    pub fn is_only_read(&self) -> bool {
        match self.errand {
            Errand::Words { .. } => false,
            Errand::Reading => true,
        }
    }

    // The clocks of the round start with its first sending, whatever became of it.
    pub fn leave(&mut self, turned_on: TurnedOn, now: u64) {
        match &mut self.phase {
            Phase::AboutToLeave => {
                if self.refusals_until.is_none() {
                    self.refusals_until = Some(now.saturating_add(Asking::REFUSAL_RETRY_MS));
                    self.give_up_at = now.saturating_add(Asking::ASK_AGAIN_FOR_MS);
                }
                self.phase = Phase::Sent;
            }
            Phase::SendingPictures(uploading) => uploading.leave(turned_on),
            Phase::NeedsPass { .. } | Phase::Sent | Phase::Waiting { .. } => {}
        }
    }

    // The person lets no word leave any more. What an earlier sending may have brought is still read, and false says that there is nothing to read.
    pub fn read_only(&mut self) -> bool {
        if self.admission == Admission::None {
            return false;
        }

        self.errand = Errand::Reading;
        self.has_lost_an_answer = true;
        self.phase = Phase::Sent;
        true
    }

    // The clock alone moves it only at `until`. A timer may be late by any time.
    pub fn wake(&mut self, now: u64) -> Asked {
        if now >= self.give_up_at {
            return self.time_out();
        }

        match self.phase {
            Phase::Waiting { until } if now >= until => {}
            Phase::Waiting { .. }
            | Phase::NeedsPass { .. }
            | Phase::AboutToLeave
            | Phase::Sent
            | Phase::SendingPictures(_) => return Asked::Listening,
        }
        if let Some(refusal) = self.outwaited(now) {
            return Asked::GaveUp(NoAnswer::Refused(refusal));
        }

        self.waits += 1;
        self.phase = Phase::NeedsPass { is_renewed: false };
        Asked::Anew
    }

    pub fn hear(&mut self, heard: ServiceHeard, now: u64) -> Asked {
        if now >= self.give_up_at {
            return self.time_out();
        }

        match &mut self.phase {
            Phase::NeedsPass { .. } => match heard {
                ServiceHeard::PassReady => self.send(now),
                ServiceHeard::PassRefused(refusal) => {
                    self.held_up(NoAnswer::PassRefused(refusal), now)
                }
                ServiceHeard::Lost => self.held_up(NoAnswer::Offline, now),
                ServiceHeard::PictureKept
                | ServiceHeard::Event(_)
                | ServiceHeard::Refused(_)
                | ServiceHeard::Unreadable => Asked::Listening,
            },
            Phase::Sent => match heard {
                ServiceHeard::Event(event) => self.arrived(event),
                ServiceHeard::Refused(refusal) => self.refused(refusal, now),
                ServiceHeard::Lost => {
                    self.admission = self.admission.max(Admission::Possible);
                    self.lost(now)
                }
                ServiceHeard::Unreadable => {
                    self.admission = self.admission.max(Admission::Possible);
                    Asked::GaveUp(NoAnswer::Unreadable)
                }
                ServiceHeard::PassReady
                | ServiceHeard::PassRefused(_)
                | ServiceHeard::PictureKept => Asked::Listening,
            },
            Phase::SendingPictures(uploading) => match uploading.hear(heard) {
                Uploaded::Listening => Asked::Listening,
                Uploaded::Anew => Asked::Anew,
                Uploaded::Leaving => Asked::Leaving,
                Uploaded::AllKept => {
                    self.has_sent_pictures_again = true;
                    self.phase = Phase::NeedsPass { is_renewed: false };
                    Asked::Anew
                }
                Uploaded::GaveUp(why) => self.held_up(why, now),
            },
            Phase::AboutToLeave | Phase::Waiting { .. } => Asked::Listening,
        }
    }

    fn time_out(&mut self) -> Asked {
        if matches!(self.phase, Phase::Sent) {
            self.admission = self.admission.max(Admission::Possible);
        }
        Asked::GaveUp(NoAnswer::TimedOut)
    }

    fn send(&mut self, now: u64) -> Asked {
        if let Some(refusal) = self.outwaited(now) {
            return Asked::GaveUp(NoAnswer::Refused(refusal));
        }

        match (&self.errand, self.last_event) {
            (Errand::Words { .. }, None) => {
                self.phase = Phase::AboutToLeave;
                Asked::Leaving
            }
            (Errand::Words { .. }, Some(_)) | (Errand::Reading, _) => {
                self.phase = Phase::Sent;
                Asked::Anew
            }
        }
    }

    fn arrived(&mut self, event: ServiceEvent) -> Asked {
        self.is_asking_again = false;
        let (id, said) = event.into_parts();
        if self.last_event.is_some_and(|last| id <= last) {
            return Asked::Listening;
        }

        self.last_event = Some(id);
        self.admission = Admission::Admitted;
        match said {
            Said::Started | Said::Calling => Asked::Listening,
            Said::Text(words) => Asked::Text(words),
            Said::Ended(end) => Asked::Ended(end),
            Said::Failed(failure) => Asked::Failed(failure),
        }
    }

    fn refused(&mut self, refusal: CallRefusal, now: u64) -> Asked {
        if refusal == CallRefusal::PassExpired && !mem::replace(&mut self.has_renewed_pass, true) {
            self.phase = Phase::NeedsPass { is_renewed: true };
            return Asked::Anew;
        }

        let sent_pictures = match (&self.errand, self.last_event) {
            (Errand::Words { pictures, .. }, None) => Some(pictures),
            (Errand::Words { .. }, Some(_)) | (Errand::Reading, _) => None,
        };
        if let Some(pictures) = sent_pictures
            && refusal == CallRefusal::PictureGone
            && !self.has_sent_pictures_again
            && !pictures.is_empty()
        {
            self.phase = Phase::SendingPictures(Uploading::new(pictures));
            return Asked::Anew;
        }

        let (may_be_admitted, outlasts_a_loss) = match refusal.weight() {
            Weight::Passes {
                may_be_admitted,
                outlasts_a_loss,
            } => (may_be_admitted, outlasts_a_loss),
            Weight::Stands | Weight::Defect => return Asked::GaveUp(NoAnswer::Refused(refusal)),
        };
        let until = match (sent_pictures, self.refusals_until) {
            _ if self.has_lost_an_answer && outlasts_a_loss => Some(self.give_up_at),
            (Some(_), Some(until)) => Some(until.min(self.give_up_at)),
            (Some(_), None) | (None, _) => None,
        };
        if may_be_admitted {
            self.admission = self.admission.max(Admission::Possible);
        }

        match until {
            Some(until) if now < until => {
                self.waited = Some(Waited { refusal, until });
                self.wait(until, now)
            }
            Some(_) | None => Asked::GaveUp(NoAnswer::Refused(refusal)),
        }
    }

    // The words could not even be sent. That ends the asking unless an earlier sending may have been taken.
    fn held_up(&mut self, why: NoAnswer, now: u64) -> Asked {
        if !why.is_temporary() {
            return Asked::GaveUp(why);
        }
        if let Some(refusal) = self.outwaited(now) {
            return Asked::GaveUp(NoAnswer::Refused(refusal));
        }

        match self.admission {
            Admission::None => Asked::GaveUp(why),
            Admission::Possible | Admission::Admitted => self.lost(now),
        }
    }

    fn lost(&mut self, now: u64) -> Asked {
        self.has_lost_an_answer = true;
        self.waited = None;
        self.wait(self.give_up_at, now)
    }

    // The refusal that has been waited out for as long as one is.
    fn outwaited(&self, now: u64) -> Option<CallRefusal> {
        let waited = self.waited.filter(|waited| now >= waited.until)?;
        Some(waited.refusal)
    }

    // One, two, four and eight seconds, and then eight each time.
    fn wait(&mut self, until: u64, now: u64) -> Asked {
        let pause = 1000 << self.waits.min(3);

        self.is_asking_again = true;
        self.phase = Phase::Waiting {
            until: until.min(now.saturating_add(pause)),
        };
        Asked::Anew
    }
}

#[cfg(test)]
mod tests {
    use sync_core::json::ObjectBuilder;

    use super::*;
    use crate::consent::AiConsent;
    use crate::service::Stop;
    use crate::words::WordedJson;

    struct On;

    impl AiConsent for On {
        fn is_turned_on(&self) -> bool {
            true
        }
    }

    fn text(id: u64, words: &str) -> ServiceHeard {
        ServiceHeard::Event(ServiceEvent::new(
            id,
            Said::Text(Words::new(words.to_owned())),
        ))
    }

    fn words(asked: Asked) -> Option<String> {
        match asked {
            Asked::Text(words) => Some(words.as_str().to_owned()),
            Asked::Listening
            | Asked::Anew
            | Asked::Leaving
            | Asked::Ended(_)
            | Asked::Failed(_)
            | Asked::GaveUp(_) => None,
        }
    }

    #[test]
    fn an_answer_is_fetched_again_from_its_loss_to_the_next_event_and_not_while_a_refusal_is_waited_out()
     {
        let asking = || {
            let mut asking = Asking::new(CallId::drawn(1), Words::new("{}".to_owned()), &[], 0);
            asking.hear(ServiceHeard::PassReady, 0);
            asking.leave(TurnedOn::asked(&On).unwrap(), 0);
            asking
        };

        let mut lost = asking();
        assert!(!lost.is_reconnecting());
        lost.hear(ServiceHeard::Lost, 0);
        assert!(lost.is_reconnecting());
        lost.wake(1_000);
        lost.hear(ServiceHeard::PassReady, 1_000);
        lost.leave(TurnedOn::asked(&On).unwrap(), 1_000);
        assert!(lost.is_reconnecting());
        lost.hear(text(1, "Big "), 1_000);
        assert!(!lost.is_reconnecting());

        let mut refused = asking();
        refused.hear(ServiceHeard::Refused(CallRefusal::Busy), 0);
        assert!(refused.is_asking_again());
        assert!(!refused.is_reconnecting());
        assert!(Asking::reading(CallId::drawn(1), 0).is_reconnecting());
    }

    #[test]
    fn an_event_that_comes_again_or_late_after_an_answer_is_asked_for_again_is_dropped() {
        let call = CallId::drawn(1);
        let mut asking = Asking::new(call.clone(), Words::new("{}".to_owned()), &[], 0);
        asking.hear(ServiceHeard::PassReady, 0);
        asking.leave(TurnedOn::asked(&On).unwrap(), 0);
        let started = ServiceHeard::Event(ServiceEvent::new(1, Said::Started));
        asking.hear(started.clone(), 0);
        assert_eq!(
            words(asking.hear(text(2, "Big "), 0)).as_deref(),
            Some("Big ")
        );

        asking.hear(ServiceHeard::Lost, 0);
        asking.wake(1_000);
        asking.hear(ServiceHeard::PassReady, 1_000);
        let expected = Ask::Answer {
            call: &call,
            after: Some(2),
        };
        assert_eq!(asking.ask(), Some(expected));

        let again = [
            started,
            text(2, "Big "),
            text(3, "task"),
            text(3, "task"),
            text(1, "late"),
            text(4, "."),
        ];
        let heard = again.map(|heard| words(asking.hear(heard, 1_000)).unwrap_or_default());
        assert_eq!(heard, ["", "", "task", "", "", "."]);

        let end = AnswerEnd::new(
            Stop::Completed,
            WordedJson::new(ObjectBuilder::new().object()),
        );
        let ended = |id: u64| ServiceHeard::Event(ServiceEvent::new(id, Said::Ended(end.clone())));
        assert_eq!(asking.hear(ended(4), 1_000), Asked::Listening);
        assert_eq!(asking.hear(ended(5), 1_000), Asked::Ended(end.clone()));
    }
}
