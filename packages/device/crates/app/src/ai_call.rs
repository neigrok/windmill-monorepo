use std::sync::{Arc, Mutex, PoisonError};

use device_account::ai_answers::AiFeature;
use device_account::phone_file::PhoneFile;
use device_ai::asking::{Asked, Asking, NoAnswer};
use device_ai::consent::{AiConsent, TurnedOn};
use device_ai::doors::DoorFault;
use device_ai::ids::CallId;
use device_ai::passes::{PassDesk, PassNumber, PassSeat, PassUse};
use device_ai::refusals::CallFailure;
use device_ai::service::{AnswerEnd, Ask, ServiceHeard};
use device_ai::wire::answer::{Awaited, CallAnswer};
use device_ai::wire::request::{CallRequest, Method};
use device_ai::words::Words;
use device_kit::clock::PhoneClock;
use sync_core::id::AccountId;
use sync_replica_sqlite::entropy::{Entropy, SystemEntropy};

use crate::device::Device;
use crate::door::Door;
use crate::report::{CallName, Cause, Report};
use crate::turn::Turn;

// Whether the person who asks has the feature turned on, read from the phone's file each time. Where that does not say, or somebody else is signed in by now, it is off.
pub struct PhoneConsent {
    phone: Arc<Door<PhoneFile>>,
    seat: PassSeat,
    feature: AiFeature,
}

impl PhoneConsent {
    pub fn is_seated(&self) -> bool {
        let (account, _) = self.phone.ask(CallName::new("ai.seat"), PhoneFile::ai_account);

        account.is_some_and(|account| self.is_of(account.as_ref()))
    }

    fn is_of(&self, account: Option<&AccountId>) -> bool {
        match &self.seat {
            PassSeat::Account(own) => account == Some(own),
            PassSeat::Installation => account.is_none(),
        }
    }
}

impl AiConsent for PhoneConsent {
    fn is_turned_on(&self) -> bool {
        let (is_on, _) = self.phone.ask(CallName::new("ai.consent"), |phone| {
            let is_on = phone.ai_copy()?.answers().is_on(self.feature);
            Ok(is_on && self.is_of(phone.ai_account()?.as_ref()))
        });

        is_on.unwrap_or(false)
    }
}

// How a call ended.
#[derive(Clone, Debug, PartialEq)]
pub enum CallOver {
    Answered(AnswerEnd),
    Failed(CallFailure),
    NoAnswer(NoAnswer),
    // The feature is off, and nothing of the call has left.
    TurnedOff,
}

// What a request to the service is made of, but for its pass.
#[derive(Clone, PartialEq, Eq)]
pub struct SentCall {
    method: Method,
    path: String,
    content_type: &'static str,
    body: Vec<u8>,
}

impl SentCall {
    fn new(request: &CallRequest<'_>) -> SentCall {
        let body = request.body();

        SentCall {
            method: request.method(),
            path: request.path().to_owned(),
            content_type: body.map_or("", |body| body.content_type()),
            body: body.map_or(Vec::new(), |body| body.bytes().to_vec()),
        }
    }

    pub fn method(&self) -> Method {
        self.method
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn content_type(&self) -> &'static str {
        self.content_type
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }
}

// The one thing to do now for a call.
#[derive(Clone, PartialEq)]
pub enum CallNext {
    // A pass is found, and `expired` is the one that the service would not take any more.
    NeedsPass { expired: Option<PassNumber> },
    Sends(SentCall),
    Waits,
    Over(CallOver),
}

struct Standing {
    asking: Asking,
    // The pass that the last request went under.
    pass: Option<PassNumber>,
    awaited: Option<Awaited>,
    answer: Option<CallAnswer>,
    over: Option<CallOver>,
}

// One question to the AI service and its answer, from the first pass to the last event, as a phone carries it: it is told what to do now and says what came of that. What was sent once stays asked for, and an event that comes again is dropped by `Asking`.
pub struct AiCall {
    usage: PassUse,
    label: Box<str>,
    clock: PhoneClock,
    consent: PhoneConsent,
    passes: Arc<Mutex<PassDesk>>,
    standing: Mutex<Standing>,
}

impl AiCall {
    pub fn usage(&self) -> &PassUse {
        &self.usage
    }

    // Whether whoever asked is still the one the phone is used by.
    pub fn is_seated(&self) -> bool {
        self.consent.is_seated()
    }

    // What to do now, and for how many milliseconds at most before the call is woken.
    pub fn next(&self) -> (CallNext, u64) {
        let now = self.clock.now().mono();
        let mut standing = self.standing.lock().unwrap_or_else(PoisonError::into_inner);
        self.let_leave(&mut standing, now);
        if let Some(over) = &standing.over {
            return (CallNext::Over(over.clone()), 0);
        }

        let left = standing.asking.until().saturating_sub(now);
        let request = match standing.asking.ask() {
            None => return (CallNext::Waits, left),
            Some(Ask::Pass { is_renewed }) => {
                let expired = standing.pass.filter(|_| is_renewed);
                return (CallNext::NeedsPass { expired }, left);
            }
            Some(Ask::Words(words)) => CallRequest::words(words, &self.label),
            Some(Ask::Picture(picture)) => CallRequest::picture(picture),
            Some(Ask::Answer { call, after }) => CallRequest::answer(call, after),
        };
        let sent = SentCall::new(&request);
        standing.awaited = Some(request.awaited().clone());
        standing.answer = None;
        (CallNext::Sends(sent), left)
    }

    // The pass that was found, or why there is none.
    pub fn hear_pass(&self, found: Result<PassNumber, DoorFault>) -> Turn {
        let mut standing = self.standing.lock().unwrap_or_else(PoisonError::into_inner);
        let heard = match found {
            Ok(number) => {
                standing.pass = Some(number);
                ServiceHeard::PassReady
            }
            Err(DoorFault::Refused(refusal)) => ServiceHeard::PassRefused(refusal),
            Err(DoorFault::Lost) => ServiceHeard::Lost,
        };

        self.hear(&mut standing, vec![heard]).1
    }

    // An answer has begun, by its status and the kind of its body.
    pub fn begin_answer(&self, status: u16, content_type: &str) {
        let mut standing = self.standing.lock().unwrap_or_else(PoisonError::into_inner);

        let answer = standing.awaited.as_ref();
        standing.answer = answer.map(|awaited| CallAnswer::new(awaited, status, content_type));
    }

    // The next bytes of the answer: the words they bring, and whether nothing more of this answer is listened to.
    pub fn hear_bytes(&self, bytes: &[u8]) -> (Words, bool, Turn) {
        let mut standing = self.standing.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(answer) = &mut standing.answer else {
            return (Words::default(), true, Turn::default());
        };

        let heard = answer.hear(bytes);
        let is_over = answer.is_over();
        let (words, turn) = self.hear(&mut standing, heard);
        (words, is_over || standing.over.is_some(), turn)
    }

    // The answer has ended or broken off, or none has begun.
    pub fn end_answer(&self) -> Turn {
        let mut standing = self.standing.lock().unwrap_or_else(PoisonError::into_inner);
        let heard = match &mut standing.answer {
            Some(answer) => answer.end(),
            None => Some(ServiceHeard::Lost),
        };

        self.hear(&mut standing, heard.into_iter().collect()).1
    }

    // The time that `next` gave is up.
    pub fn wake(&self) -> Turn {
        let now = self.clock.now().mono();
        let mut standing = self.standing.lock().unwrap_or_else(PoisonError::into_inner);
        if standing.over.is_some() {
            return Turn::default();
        }

        let asked = standing.asking.wake(now);
        self.asked(&mut standing, asked).1
    }

    // Nothing a person wrote leaves without their answer, asked for here and now. Before anything has left not even a pass is asked for without it.
    fn let_leave(&self, standing: &mut Standing, now: u64) {
        let is_leaving = standing.asking.is_about_to_leave();
        if standing.over.is_some() || (!is_leaving && standing.asking.has_left()) {
            return;
        }

        match TurnedOn::asked(&self.consent) {
            Some(turned_on) if is_leaving => standing.asking.leave(turned_on, now),
            Some(_) => {}
            // What was sent before may have an answer, and reading that sends nothing.
            None => {
                if !standing.asking.read_only() {
                    standing.over = Some(CallOver::TurnedOff);
                }
            }
        }
    }

    fn hear(&self, standing: &mut Standing, heard: Vec<ServiceHeard>) -> (Words, Turn) {
        let now = self.clock.now().mono();
        let mut words = Words::default();
        let mut turn = Turn::default();

        for heard in heard {
            if standing.over.is_some() {
                break;
            }
            let asked = standing.asking.hear(heard, now);
            let (more, told) = self.asked(standing, asked);
            words.push(&more);
            turn = turn.followed_by(told);
        }
        (words, turn)
    }

    // What the call came to, with a report where we asked wrongly or the service broke its own rules.
    fn asked(&self, standing: &mut Standing, asked: Asked) -> (Words, Turn) {
        let (over, fault) = match asked {
            Asked::Listening | Asked::Anew | Asked::Leaving => {
                return (Words::default(), Turn::default());
            }
            Asked::Text(words) => return (words, Turn::default()),
            Asked::Ended(end) => (CallOver::Answered(end), None),
            Asked::Failed(failure) => {
                let fault = failure.is_defect().then(|| failure.code());
                (CallOver::Failed(failure), fault)
            }
            Asked::GaveUp(why) => {
                let fault = match why {
                    NoAnswer::Refused(refusal) => refusal.is_defect().then(|| refusal.code()),
                    NoAnswer::Unreadable => Some("invalid-answer"),
                    // Whoever looked for the pass has reported its refusal.
                    NoAnswer::Offline | NoAnswer::PassRefused(_) | NoAnswer::TimedOut => None,
                };
                if matches!(why, NoAnswer::Refused(refusal) if refusal.is_spent()) {
                    self.passes.lock().unwrap_or_else(PoisonError::into_inner).forget();
                }
                (CallOver::NoAnswer(why), fault)
            }
        };

        standing.over = Some(over);
        let turn = fault.map_or(Turn::default(), |code| {
            Turn::default().with_report(Report::new(CallName::new("ai.call"), Cause::word(code)))
        });
        (Words::default(), turn)
    }
}

impl Device {
    // A question whose body is made. The label tells the service what it is for. None where the phone has no randomness to name the call by.
    pub fn begin_ai_call(
        &self,
        usage: PassUse,
        feature: AiFeature,
        label: &str,
        body: Words,
    ) -> (Option<AiCall>, Turn) {
        let drawn = SystemEntropy.draw(16).and_then(|drawn| drawn.try_into().ok());
        let Some(bits) = drawn.map(u128::from_be_bytes) else {
            let told = Report::new(CallName::new("ai.begin_call"), Cause::word("ai.no_entropy"));
            return (None, Turn::default().with_report(told));
        };

        let now = self.clock.now().mono();
        let call = AiCall {
            label: label.into(),
            clock: self.clock.clone(),
            consent: PhoneConsent {
                phone: Arc::clone(&self.phone),
                seat: usage.seat().clone(),
                feature,
            },
            passes: Arc::clone(&self.passes),
            standing: Mutex::new(Standing {
                asking: Asking::new(CallId::drawn(bits), body, &[], now),
                pass: None,
                awaited: None,
                answer: None,
                over: None,
            }),
            usage,
        };
        (Some(call), Turn::default())
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::Duration;
    use std::{env, fs, process, thread};

    use device_ai::doors::DoorAnswer;
    use device_ai::refusals::CallRefusal;
    use device_ai::service::Stop;
    use device_kit::store::DataPlace;
    use sync_replica::instance::presence::Presence;

    use super::*;
    use crate::ai_passes::PassStep;
    use crate::device::DeviceStart;

    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Folder {
            let folder = env::temp_dir().join(format!("device_ai_call_{test}_{}", process::id()));
            fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }

        fn device(&self) -> Device {
            let zones = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", zones);
            Device::new(&DataPlace::new(&self.0, &self.0), &start)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn coach(seat: PassSeat) -> PassUse {
        PassUse::new(seat, "gym-coach", 1)
    }

    fn begun(device: &Device, seat: PassSeat) -> AiCall {
        let body = Words::new(r#"{"question":"Big task"}"#.to_owned());
        device.begin_ai_call(coach(seat), AiFeature::Coach, "gym-coach", body).0.unwrap()
    }

    fn sent(call: &AiCall) -> SentCall {
        match call.next().0 {
            CallNext::Sends(sent) => sent,
            CallNext::NeedsPass { .. } | CallNext::Waits | CallNext::Over(_) => {
                unreachable!("nothing is sent")
            }
        }
    }

    // The path without the id of the call, which is drawn.
    fn asked(sent: &SentCall) -> String {
        sent.path().split('/').skip(4).collect::<Vec<_>>().join("/")
    }

    fn refuse(call: &AiCall, status: u16, code: &str) -> Turn {
        call.begin_answer(status, "application/json");
        call.hear_bytes(format!(r#"{{"code":"{code}","allowance":null}}"#).as_bytes());
        call.end_answer()
    }

    fn is_over(call: &AiCall, over: CallOver) -> bool {
        call.next().0 == CallNext::Over(over)
    }

    #[test]
    fn nothing_is_asked_for_while_the_feature_is_off_or_somebody_else_uses_the_phone() {
        let folder = Folder::new("consent");
        let device = folder.device();
        let off = begun(&device, PassSeat::Installation);
        assert!(is_over(&off, CallOver::TurnedOff));

        device.answer_ai(AiFeature::Coach, true);
        let own = begun(&device, PassSeat::Installation);
        assert!(own.is_seated());
        assert!(own.next().0 == CallNext::NeedsPass { expired: None });

        let john = AccountId::new("John Doe").unwrap();
        let of_john = begun(&device, PassSeat::Account(john));
        assert!(!of_john.is_seated());
        assert!(is_over(&of_john, CallOver::TurnedOff));

        own.hear_pass(Ok(PassNumber::new(1)));
        device.answer_ai(AiFeature::Coach, false);
        assert!(is_over(&own, CallOver::TurnedOff));
    }

    #[test]
    fn a_file_that_does_not_open_answers_no() {
        let folder = Folder::new("unread");
        folder.device().answer_ai(AiFeature::Coach, true);
        let mut files = vec![folder.0.clone()];
        while let Some(path) = files.pop() {
            if path.is_dir() {
                files.extend(fs::read_dir(&path).unwrap().map(|entry| entry.unwrap().path()));
            } else if path.file_name().unwrap().to_str().unwrap().starts_with("phone.db") {
                fs::write(&path, "Original entity ".repeat(100)).unwrap();
            }
        }

        let call = begun(&folder.device(), PassSeat::Installation);
        assert!(!call.is_seated());
        assert!(is_over(&call, CallOver::TurnedOff));
    }

    #[test]
    fn a_pass_that_is_taken_no_more_is_named_once_and_an_answer_that_broke_off_is_read_though_coach_is_off()
     {
        let folder = Folder::new("goes_on");
        let device = folder.device();
        device.answer_ai(AiFeature::Coach, true);
        let call = begun(&device, PassSeat::Installation);

        call.next();
        call.hear_pass(Ok(PassNumber::new(1)));
        let first = sent(&call);
        assert_eq!(
            (first.method(), &*asked(&first)),
            (Method::Put, "text?label=gym-coach")
        );
        refuse(&call, 401, "pass_expired");
        let expired = Some(PassNumber::new(1));
        assert!(call.next().0 == CallNext::NeedsPass { expired });

        call.hear_pass(Ok(PassNumber::new(2)));
        sent(&call);
        call.begin_answer(200, "text/event-stream");
        let (words, _, _) = call.hear_bytes(b"id: 2\nevent: text\ndata: {\"delta\":\"Big \"}\n\n");
        assert_eq!(words.as_str(), "Big ");
        call.end_answer();
        device.answer_ai(AiFeature::Coach, false);

        // The second time no connection comes about at all.
        for pause in [1_000, 2_000] {
            let (next, left) = call.next();
            assert!(next == CallNext::Waits && left <= pause);
            thread::sleep(Duration::from_millis(left + 1));
            call.wake();
            assert!(call.next().0 == CallNext::NeedsPass { expired: None });
            call.hear_pass(Ok(PassNumber::new(2)));

            let again = sent(&call);
            assert_eq!(
                (again.method(), &*asked(&again)),
                (Method::Get, "result?after=2")
            );
            assert_eq!(again.body(), b"");
            if pause == 1_000 {
                call.end_answer();
            }
        }

        let (words, is_over_now, _) =
            call.hear_bytes(b"id: 3\nevent: text\ndata: {\"delta\":\"task\"}\n\n");
        assert_eq!((words.as_str(), is_over_now), ("", true));
        call.begin_answer(200, "text/event-stream");
        let message =
            r#"{"role":"assistant","parts":[{"text":"Big task"}],"carry":"wm-carry.v1.one"}"#;
        let end = format!(
            "id: 3\nevent: ended\ndata: {{\"stop\":\"completed\",\"message\":{message},\"charged\":\"0.01\",\"allowance\":null}}\n\n"
        );
        assert!(call.hear_bytes(end.as_bytes()).1);
        match call.next().0 {
            CallNext::Over(CallOver::Answered(end)) => assert_eq!(end.stop(), Stop::Completed),
            CallNext::Over(_)
            | CallNext::NeedsPass { .. }
            | CallNext::Sends(_)
            | CallNext::Waits => unreachable!("the answer is whole"),
        }
    }

    #[test]
    fn an_allowance_that_is_used_up_lets_its_pass_go_and_only_a_request_of_ours_that_is_wrong_is_reported()
     {
        let folder = Folder::new("spent");
        let device = folder.device();
        device.answer_ai(AiFeature::Coach, true);
        let usage = coach(PassSeat::Installation);
        let (PassStep::NeedsPass(asked), _) = device.next_pass_step(usage.clone(), true, None)
        else {
            unreachable!("no pass is held")
        };
        let signed = DoorAnswer::new(200, br#"{"expiresIn":300000,"pass":"one"}"#);
        let pass = device.hear_pass(&asked, Some(signed)).0.unwrap();
        let refused = |status: u16, code: &str| {
            let call = begun(&device, PassSeat::Installation);
            call.next();
            call.hear_pass(Ok(pass.number()));
            sent(&call);
            let causes = refuse(&call, status, code);
            let causes =
                causes.reports().iter().map(|report| report.cause().clone()).collect::<Vec<_>>();
            (call, causes)
        };

        let (wrong, told) = refused(400, "invalid_request");
        assert_eq!(told, [Cause::word("invalid_request")]);
        assert!(is_over(
            &wrong,
            CallOver::NoAnswer(NoAnswer::Refused(CallRefusal::InvalidRequest))
        ));
        let (step, _) = device.next_pass_step(usage.clone(), true, None);
        assert_eq!(step, PassStep::Serves(pass.clone()));

        let (spent, told) = refused(429, "subject_exhausted");
        assert_eq!(told, []);
        assert!(is_over(
            &spent,
            CallOver::NoAnswer(NoAnswer::Refused(CallRefusal::SubjectExhausted))
        ));
        let (step, _) = device.next_pass_step(usage, true, None);
        assert!(matches!(step, PassStep::NeedsPass(_)));
    }
}
