use std::mem;

use device_ai::doors::DoorFault;
use device_ai::ids::CallId;
use device_ai::live::{LiveCode, LiveMessage, LiveResult};
use device_ai::passes::PassNumber;
use device_ai::refusals::CallRefusal;
use device_ai::wire::allowance::Allowance;
use device_ai::wire::live::LiveReader;
use device_ai::wire::request::CallRequest;
use device_ai::wire::whole_answer::{AnswerFault, WholeAnswer};
use device_journal::talk::clock::TakeClock;
use device_journal::talk::pause_rule::Energy;
use device_journal::talk::sound::HeldSound;
use device_journal::talk::step::{
    SentFrame, StepMoment, TakeInput, TakeOrder, TakePhase, TakeStep, TalkPhase,
};
use device_journal::talk::take::EndCause;
use device_journal::talk::takes::Takes;
use device_kit::day::EpochMillis;
use product_journal::day::Day;
use sync_core::id::AccountId;
use sync_replica::clock::ClockReading;

use crate::report::CallName;
use crate::talk::answer::{EndedTake, TalkAnswer, TalkFeel};
use crate::talk::answers::{AllowanceAnswer, CheckRefusal};
use crate::talk::check::{CheckTold, TalkCheck};
use crate::talk::door::LiveDoor;
use crate::talk::errands::Errands;
use crate::talk::figures::{TalkFigures, Touch};
use crate::talk::orders::{
    LineLoss, Listening, MicrophoneStop, RequestNumber, TalkHeard, TalkOrder, TalkShown, TalkTold,
};
use crate::talk::phone::{PageRead, TalkPhone};
use crate::talk::refusal::TalkRefusal;

// The words of a call that was cut off, which are on their way.
#[derive(Debug)]
struct AwaitedWords {
    number: RequestNumber,
    call: CallId,
    // The service let the pass of the first try expire.
    has_new_pass: bool,
}

// Talk on this phone: a press and its check, the take that comes of it, its live door, and the recovery of one that was cut off. Everything that happens is one call, which is carried out whole: the journal's rules take their step, its saves are made, and what is left to do goes out as orders.
#[derive(Debug, Default)]
pub struct TalkDesk {
    takes: Takes,
    // Where the phone was as it was heard last.
    zone: String,
    check: Option<TalkCheck>,
    // Whose take or recovery it is.
    account: Option<AccountId>,
    // Of a take while it runs.
    clock: Option<TakeClock>,
    door: Option<LiveDoor>,
    // What cost the last door its connection, until the next one opens.
    bridged_by: Option<&'static str>,
    // The sessions that said here that they listen.
    started: Vec<CallId>,
    awaited: Vec<AwaitedWords>,
    // Of the calls whose words were gone when they were asked for first.
    gone_once: Vec<CallId>,
    sound: HeldSound,
    // As it was read last, for a step whose own read fails.
    page: Option<PageRead>,
    wakes_at: Option<u64>,
    // What the service said is left, with its last message.
    allowance: Option<Allowance>,
    // Why the last press came to no take, where the check or the door said so.
    refusal: Option<TalkRefusal>,
    // Read only where this ended the take.
    stop: Option<MicrophoneStop>,
    // Until it is told.
    feel: Option<TalkFeel>,
    // The day that the room was opened on last.
    today: Option<Day>,
    shown: TalkShown,
    figures: TalkFigures,
    errands: Errands,
}

impl TalkDesk {
    const CHECKING: CallName = CallName::new("talk.check");
    const OPENING: CallName = CallName::new("talk.open");
    const SENDING: CallName = CallName::new("talk.send");
    const RECOVERING: CallName = CallName::new("talk.recover");

    // One where nothing is under way, after another that may have left anything. No answer to the other is heard here.
    pub fn after(other: TalkDesk) -> TalkDesk {
        TalkDesk {
            errands: Errands::after(&other.errands),
            figures: other.figures,
            ..TalkDesk::default()
        }
    }

    pub fn figures(&mut self) -> &mut TalkFigures {
        &mut self.figures
    }

    pub fn hear(&mut self, heard: TalkHeard<'_>, zone: &str, phone: &dyn TalkPhone) -> TalkTold {
        zone.clone_into(&mut self.zone);

        match heard {
            TalkHeard::Pressed {
                is_microphone_allowed,
            } => self.press(is_microphone_allowed, phone),
            TalkHeard::Held => self.figures.hold(Touch::Hold),
            TalkHeard::Locked => {
                self.figures.hold(Touch::Lock);
                self.feel = Some(TalkFeel::Locked);
            }
            TalkHeard::Ended => self.end(phone),
            TalkHeard::LeftFront => self.leave_front(phone),
            TalkHeard::MicrophoneAnswered { is_allowed } => {
                self.hear_permission(is_allowed, phone);
            }
            TalkHeard::MicrophoneStopped(stop) => self.stop_microphone(stop, phone),
            TalkHeard::Frame(sound) => self.capture(sound, phone),
            TalkHeard::NoPass { number, fault } => self.hear_no_pass(number, fault, phone),
            TalkHeard::Read {
                number,
                pass,
                answer,
            } => self.hear_read(number, pass, answer, phone),
            TalkHeard::PlanRead { number, answer } => {
                if let Some(check) = &mut self.check {
                    check.hear_plan(number, answer);
                }
                self.go_on_checking(phone);
            }
            TalkHeard::Unopened {
                number,
                pass,
                status,
            } => self.hear_unopened(number, pass, status, phone),
            TalkHeard::Said { number, text } => self.hear_said(number, text, phone),
            TalkHeard::Sent(number) => {
                if let Some(door) = self.door.as_mut().filter(|door| door.number() == number) {
                    door.hear_sent();
                }
            }
            TalkHeard::Lost { number, loss } => {
                if self.door.as_ref().is_some_and(|door| door.number() == number) {
                    self.lose_door(loss, phone);
                }
            }
            TalkHeard::RoomOpened => self.open_room(phone),
            TalkHeard::Dismissed => self.shown.answer = None,
            TalkHeard::Woke => self.wake(phone),
        }

        self.tell(phone.now().mono())
    }

    // What is to be done now, and when something is due next.
    pub fn tell(&mut self, now: u64) -> TalkTold {
        if let Some(leaves) = self.door.as_mut().and_then(|door| door.next(now)) {
            self.errands.order(leaves);
        }

        let check = self.check.as_ref().and_then(|check| check.wakes_at(now));
        let door = self.door.as_ref().and_then(LiveDoor::given_up_at);
        let wakes_at = [check, door, self.wakes_at].into_iter().flatten().min();

        self.shown.is_checking = self.check.is_some();
        TalkTold {
            orders: self.errands.take(),
            wakes_after: wakes_at.map(|at| at.saturating_sub(now)),
            shown: self.shown.clone(),
            feel: self.feel.take(),
            is_under_way: self.is_running() || self.is_recovering(),
            has_events: self.figures.has_events(),
        }
    }

    fn is_running(&self) -> bool {
        self.takes.take().is_some_and(|take| !take.has_ended())
    }

    fn is_recovering(&self) -> bool {
        self.takes.recovery().is_some_and(|recovery| recovery.is_reading())
    }

    // A press while another is looked into shares its answer, and one while a take still runs is none.
    fn press(&mut self, is_microphone_allowed: bool, phone: &dyn TalkPhone) {
        if self.check.is_some() || self.is_running() {
            return;
        }

        let now = phone.now().mono();
        self.figures.press(now);
        self.refusal = None;
        self.shown.answer = None;
        // A pass says what its person had as it was signed, and they may have bought Windmill One since.
        phone.forget_pass();

        let Some(account) = phone.signed_in().served_account().cloned() else {
            return self.refuse(CheckRefusal::new(TalkRefusal::SignedOut), phone);
        };
        if !phone.is_connected() {
            return self.refuse(CheckRefusal::new(TalkRefusal::Offline), phone);
        }

        let opens_quick =
            is_microphone_allowed && phone.is_turned_on(&account) && phone.was_let_in(&account);
        if opens_quick && !self.listen(&account, phone) {
            return;
        }
        if !opens_quick {
            self.feel = Some(TalkFeel::Pressed);
        }
        self.check = Some(TalkCheck::new(account, now, is_microphone_allowed));
        self.go_on_checking(phone);
    }

    // Whoever Talk took last listens from the touch on, and what they say waits here for the check. False where no take came of it.
    fn listen(&mut self, account: &AccountId, phone: &dyn TalkPhone) -> bool {
        self.account = Some(account.clone());
        self.figures.listen_at_once();
        if !self.step(TakeInput::Listen, phone) {
            self.refuse(CheckRefusal::new(TalkRefusal::Busy), phone);
        }

        self.is_running()
    }

    fn go_on_checking(&mut self, phone: &dyn TalkPhone) {
        if let Some(check) = &mut self.check {
            let told = check.go_on(&mut self.errands, phone);
            self.heed_check(told, phone);
        }
    }

    fn hear_permission(&mut self, is_allowed: bool, phone: &dyn TalkPhone) {
        if let Some(check) = &self.check {
            let told = check.hear_permission(is_allowed, phone);
            self.heed_check(told, phone);
        }
    }

    fn heed_check(&mut self, told: CheckTold, phone: &dyn TalkPhone) {
        match told {
            CheckTold::Waits => {}
            CheckTold::Passed => self.begin(phone),
            CheckTold::Refused(refusal) => self.refuse(refusal, phone),
        }
    }

    // Lets the check go, with whatever it still waits for.
    fn drop_check(&mut self) {
        if let Some(check) = self.check.take() {
            check.let_go(&mut self.errands);
        }
    }

    // A take that listens already drops what it heard.
    fn refuse(&mut self, refusal: CheckRefusal, phone: &dyn TalkPhone) {
        self.drop_check();
        if refusal.is_reported {
            phone.report(TalkDesk::CHECKING, refusal.code.unwrap_or("plan_unread"));
        }

        self.figures.refuse(refusal.why, refusal.code, "before");
        self.refusal = Some(refusal.why);
        self.answer(TalkAnswer::to_refusal(refusal.why));
        if self.is_running() {
            self.step(TakeInput::Checked { may_begin: false }, phone);
        }
    }

    fn answer(&mut self, refused: TalkAnswer) {
        self.shown.answer = Some(refused);
        self.feel = (!refused.is_question()).then_some(TalkFeel::Refused);
    }

    fn begin(&mut self, phone: &dyn TalkPhone) {
        self.account = self.check.take().map(|check| check.account().clone());
        if self.is_running() {
            self.step(TakeInput::Checked { may_begin: true }, phone);
            return;
        }

        if !self.step(TakeInput::Press, phone) {
            self.refuse(CheckRefusal::new(TalkRefusal::Busy), phone);
        }
    }

    fn end(&mut self, phone: &dyn TalkPhone) {
        if self.shown.phase == Some(TalkPhase::Take(TakePhase::Ending)) {
            return;
        }

        if self.is_running() {
            self.feel = Some(TalkFeel::PersonEnded);
            self.step(TakeInput::End, phone);
            return;
        }

        if self.check.is_some() {
            self.feel = Some(TalkFeel::PersonEnded);
            self.drop_check();
            self.figures.cancel();
        }
    }

    // What was heard and has not left the phone stays here, and nothing is heard after it.
    fn leave_front(&mut self, phone: &dyn TalkPhone) {
        self.drop_check();
        if let Some(door) = &mut self.door {
            door.take_back();
        }

        if self.is_running() {
            self.step(TakeInput::LeftFront, phone);
        }
    }

    fn stop_microphone(&mut self, stop: MicrophoneStop, phone: &dyn TalkPhone) {
        if !self.is_running() {
            return;
        }

        self.stop = Some(stop);
        let input = match stop {
            MicrophoneStop::Taken | MicrophoneStop::Gone => TakeInput::MicrophoneTaken,
            MicrophoneStop::Failed => TakeInput::CaptureFailed,
        };
        self.step(input, phone);
    }

    // Sound in 16 bits a sample, the lower byte first, as the service hears it.
    fn capture(&mut self, sound: Vec<u8>, phone: &dyn TalkPhone) {
        let take = self.takes.take().filter(|take| take.is_microphone_open());
        let Some(number) = take.map(|take| take.captured() + 1) else {
            return;
        };

        let (samples, _) = sound.as_chunks::<2>();
        let samples: Vec<i16> = samples.iter().copied().map(i16::from_le_bytes).collect();
        self.sound.hold(number, sound);
        let energy = Energy::measured(&samples);
        if let Some(listening) = &mut self.shown.listening {
            listening.hear(energy);
        }
        self.step(TakeInput::Frames(vec![energy]), phone);
    }

    fn awaits_allowance(&self, number: RequestNumber) -> bool {
        self.check.as_ref().is_some_and(|check| check.awaits_allowance(number))
    }

    fn hear_no_pass(&mut self, number: RequestNumber, fault: DoorFault, phone: &dyn TalkPhone) {
        if self.awaits_allowance(number) {
            return self.hear_allowance(AllowanceAnswer::without_pass(fault), None, phone);
        }
        if let Some(words) = self.take_awaited(number) {
            return self.hear_result(words.call, LiveResult::Unread, phone);
        }

        let code = match fault {
            DoorFault::Refused(refusal) => LiveCode::NoPass(refusal),
            DoorFault::Lost => LiveCode::Offline,
        };
        if let Some(door) = self.door.take_if(|door| door.number() == number) {
            let call = door.call().clone();
            self.step(TakeInput::Unopened { call, code }, phone);
        }
    }

    fn take_awaited(&mut self, number: RequestNumber) -> Option<AwaitedWords> {
        let place = self.awaited.iter().position(|words| words.number == number)?;

        Some(self.awaited.remove(place))
    }

    // An allowance, or the words of a call that was cut off. A pass that has expired is renewed once.
    fn hear_read(
        &mut self,
        number: RequestNumber,
        pass: PassNumber,
        answer: Option<(u16, &[u8])>,
        phone: &dyn TalkPhone,
    ) {
        let whole = answer.map(|(status, body)| WholeAnswer::new(status, body));
        if self.awaits_allowance(number) {
            let told = whole.map_or(Err(AnswerFault::Lost), WholeAnswer::allowance);
            let answer = told.map_or_else(AllowanceAnswer::Failed, AllowanceAnswer::Told);
            return self.hear_allowance(answer, Some(pass), phone);
        }
        let Some(words) = self.take_awaited(number) else {
            return;
        };

        let result = match whole.map_or(Err(AnswerFault::Lost), WholeAnswer::live_result) {
            Ok(result) => result,
            Err(AnswerFault::Refused(CallRefusal::PassExpired)) if !words.has_new_pass => {
                return self.read_words(words.call, Some(pass));
            }
            Err(fault) => {
                let unread = CheckRefusal::unread(AllowanceAnswer::Failed(fault));
                let defect = unread.filter(|refusal| refusal.is_reported);
                if let Some(code) = defect.and_then(|refusal| refusal.code) {
                    phone.report(TalkDesk::RECOVERING, code);
                }
                LiveResult::Unread
            }
        };
        self.hear_result(words.call, result, phone);
    }

    fn hear_allowance(
        &mut self,
        answer: AllowanceAnswer,
        pass: Option<PassNumber>,
        phone: &dyn TalkPhone,
    ) {
        if let Some(check) = &mut self.check {
            check.hear_allowance(answer, pass, &mut self.errands);
        }

        self.go_on_checking(phone);
    }

    // Words that are gone, or of a call that nobody knows, are a defect where the call was heard here to listen. Gone ones are asked for twice.
    fn hear_result(&mut self, call: CallId, result: LiveResult, phone: &dyn TalkPhone) {
        let missing = match result {
            LiveResult::Unknown => Some("call_unknown"),
            LiveResult::Gone if self.gone_once.contains(&call) => Some("result_gone"),
            LiveResult::Gone => {
                self.gone_once.push(call.clone());
                None
            }
            LiveResult::Words(_) | LiveResult::Open | LiveResult::Unread => None,
        };
        if let Some(code) = missing {
            if self.is_recovering() {
                self.figures.miss_words();
            }
            if self.started.contains(&call) {
                self.started.retain(|started| *started != call);
                phone.report(TalkDesk::RECOVERING, code);
            }
        }

        self.step(TakeInput::Result { call, result }, phone);
    }

    // The service answered the way to its live door with a status alone, or with nothing.
    fn hear_unopened(
        &mut self,
        number: RequestNumber,
        pass: PassNumber,
        status: Option<u16>,
        phone: &dyn TalkPhone,
    ) {
        let Some(mut door) = self.door.take_if(|door| door.number() == number) else {
            return;
        };
        if status == Some(401)
            && !door.has_new_pass()
            && let Some(account) = &self.account
        {
            let again = self.errands.open_door(account, door.call(), Some(pass));
            door.ask_again(again);
            self.door = Some(door);
            return;
        }

        let code = match status {
            None => LiveCode::Offline,
            Some(400) => LiveCode::Refused(CallRefusal::InvalidRequest),
            Some(429 | 500..=599) => LiveCode::Refused(CallRefusal::Busy),
            Some(_) => LiveCode::Unreadable,
        };
        match status {
            None => {}
            Some(0..=401) => phone.report(TalkDesk::OPENING, code.code()),
            Some(status) => {
                let took = phone.now().mono().saturating_sub(door.asked_at());
                self.figures.miss_door(status, took);
            }
        }
        let call = door.call().clone();
        self.step(TakeInput::Unopened { call, code }, phone);
    }

    fn hear_said(&mut self, number: RequestNumber, text: &str, phone: &dyn TalkPhone) {
        let Some(door) = self.door.as_mut().filter(|door| door.number() == number) else {
            return;
        };
        let call = door.call().clone();
        let message = door.reader.hear(text);
        let is_over = !door.reader.has_started();
        self.allowance = door.reader.allowance().or(self.allowance);
        if is_over {
            self.close_door();
        }

        let input = match message {
            Some(message) => {
                match &message {
                    LiveMessage::Started => self.started.push(call.clone()),
                    LiveMessage::Failed { code, .. } => self.bridged_by = Some(code.code()),
                    LiveMessage::Text { .. }
                    | LiveMessage::Turn { .. }
                    | LiveMessage::Ended { .. } => {}
                }
                TakeInput::Heard { call, message }
            }
            None => {
                phone.report(TalkDesk::OPENING, LiveCode::Unreadable.code());
                TakeInput::Unreadable(call)
            }
        };
        self.step(input, phone);
    }

    // A connection that goes together with the phone's own network is told apart, since nobody else is to blame.
    fn lose_door(&mut self, loss: LineLoss, phone: &dyn TalkPhone) {
        let cause = match loss {
            LineLoss::Closed => "closed",
            LineLoss::Unanswered => "ping",
            LineLoss::Broken => "transport",
        };

        match phone.is_connected() {
            true => self.give_up_door(cause, phone),
            false => self.give_up_door("offline", phone),
        }
    }

    fn give_up_door(&mut self, cause: &'static str, phone: &dyn TalkPhone) {
        let Some(door) = self.door.take() else {
            return;
        };

        self.errands.let_go(door.number());
        self.bridged_by = Some(cause);
        self.step(TakeInput::Lost(door.call().clone()), phone);
    }

    fn close_door(&mut self) {
        if let Some(door) = self.door.take() {
            self.errands.let_go(door.number());
        }
    }

    fn read_today(&self, phone: &dyn TalkPhone) -> Option<PageRead> {
        let at = i64::try_from(phone.now().wall()).unwrap_or(i64::MAX);

        phone.read_page(EpochMillis::new(at), &self.zone)
    }

    // An answer goes with the day that the room stood on, unless it says that the day is over.
    fn open_room(&mut self, phone: &dyn TalkPhone) {
        let Some(page) = self.read_today(phone) else {
            return;
        };

        let today = page.held.shown().page().day();
        let has_changed = self.today.replace(today).is_some_and(|day| day != today);
        if has_changed && !self.shown.answer.is_some_and(TalkAnswer::says_day_ended) {
            self.shown.answer = None;
        }

        self.recover(&page, phone);
    }

    // A take that was cut off, by an end of the app or by a connection that never came back, gets the words that its service still holds.
    fn recover(&mut self, page: &PageRead, phone: &dyn TalkPhone) {
        if self.check.is_some() || self.is_running() || self.is_recovering() {
            return;
        }
        let Some(mark) = page.held.shown().mark() else {
            return;
        };

        let signed_in = phone.signed_in();
        let Some(account) = signed_in.account() else {
            return;
        };
        if phone.awaits_pages().is_some() {
            return self.figures.wait_to_recover("scope");
        }
        if signed_in.served_account().is_none() {
            return self.figures.wait_to_recover("session");
        }

        self.account = Some(account.clone());
        self.figures.begin_recovery(mark.sessions().len());
        self.step(TakeInput::Recover, phone);
    }

    // Whatever is due by now, and a phone whose clock or zone was set.
    fn wake(&mut self, phone: &dyn TalkPhone) {
        let given_up_at = self.door.as_ref().and_then(LiveDoor::given_up_at);
        if given_up_at.is_some_and(|at| at <= phone.now().mono()) {
            self.give_up_door("backlog", phone);
        }
        self.go_on_checking(phone);

        if self.is_running() || self.is_recovering() {
            self.step(TakeInput::Wake, phone);
        }
    }

    // By the take's own clock while it runs, and by the phone's else.
    fn read_clock(&mut self, now: &ClockReading) -> EpochMillis {
        match &mut self.clock {
            Some(clock) => clock.read(now),
            None => TakeClock::new(now).read(now),
        }
    }

    // One step of the journal's rules, carried out whole. False where it was not taken, since the page could not be read.
    fn step(&mut self, input: TakeInput, phone: &dyn TalkPhone) -> bool {
        let now = phone.now();
        let was_recovering = self.is_recovering();
        let at = self.read_clock(&now);
        let read = phone.read_page(at, &self.zone);
        if read.is_none() {
            self.figures.miss_page();
        }
        let input = match read.is_none() {
            true => TalkDesk::without_page(input),
            false => input,
        };

        // A press goes by the page as it is now. Where nobody can read it, everything stays as it was.
        let is_press = matches!(input, TakeInput::Press | TakeInput::Listen);
        let known = self.page.take_if(|_| !is_press);
        let Some(page) = read.or(known) else {
            return false;
        };
        if is_press {
            self.clock = Some(TakeClock::new(&now));
            self.bridged_by = None;
            self.allowance = None;
        }
        // A recovery that reads on beside a press still asks for the calls of the take before.
        if is_press && !was_recovering {
            self.started.clear();
            self.gone_once.clear();
        }

        let moment = StepMoment::new(at, page.offset_seconds);
        let held = page.held.shown().clone();
        let step = self.takes.step(input, moment, held, &mut *phone.calls());
        let has_saved = self.save(&step, &page, was_recovering, phone);
        self.page = Some(page);
        self.send(step.sent(), phone);
        self.carry_out(step.orders(), at, now.mono());

        self.wakes_at = step.wake_at().map(|wake_at| {
            let left = u64::try_from(wake_at.millis() - at.millis()).unwrap_or_default();
            now.mono() + left
        });
        self.shown.phase = step.phase();
        self.shown.page = step.page().cloned();
        if !has_saved {
            self.step(TakeInput::Unsaved, phone);
        }

        self.settle(was_recovering, now.mono(), phone);
        true
    }

    // Words that came for a page that nobody could read are written nowhere, and asked for again.
    fn without_page(input: TakeInput) -> TakeInput {
        let TakeInput::Result { call, .. } = input else {
            return input;
        };

        TakeInput::Result {
            call,
            result: LiveResult::Unread,
        }
    }

    // In their order, until one is not taken. False where one was not.
    fn save(
        &mut self,
        step: &TakeStep,
        page: &PageRead,
        is_recovering: bool,
        phone: &dyn TalkPhone,
    ) -> bool {
        for save in step.saves() {
            if !phone.save(page.held.binding().cloned(), save.clone()) {
                return false;
            }
            if is_recovering && save.typed().is_some() {
                self.figures.write_recovered();
            }
        }
        true
    }

    fn send(&mut self, sent: &[SentFrame], phone: &dyn TalkPhone) {
        let Some(door) = &mut self.door else {
            return;
        };

        for frame in sent {
            match frame {
                SentFrame::Audio { first, last } => {
                    let sounds = self.sound.take(*first, *last);
                    if (sounds.len() as u64) < last - first + 1 {
                        phone.report(TalkDesk::SENDING, "sound_missing");
                    }
                    for sound in sounds {
                        door.send_sound(sound);
                    }
                }
                SentFrame::Commit => door.send_word(LiveReader::COMMIT),
                SentFrame::End => door.send_word(LiveReader::END),
            }
        }
    }

    fn carry_out(&mut self, orders: &[TakeOrder], at: EpochMillis, now: u64) {
        for order in orders {
            match order {
                TakeOrder::OpenMicrophone => {
                    self.errands.order(TalkOrder::OpenMicrophone);
                    self.feel = Some(TalkFeel::MicrophoneOpened);
                    self.shown.listening = self.takes.take().map(|take| {
                        let left = take.ends_by().millis() - at.millis();
                        Listening::new(now, now + u64::try_from(left).unwrap_or_default())
                    });
                }
                TakeOrder::CloseMicrophone => {
                    self.errands.order(TalkOrder::CloseMicrophone);
                    self.shown.listening = None;
                    if let Some(take) = self.takes.take() {
                        self.figures.close_microphone(take.pressed_at(), at);
                    }
                }
                TakeOrder::CloseDoor(_) => self.close_door(),
                TakeOrder::OpenDoor(call) => {
                    if let Some(cause) = self.bridged_by.take() {
                        self.figures.bridge(cause);
                    }

                    if let Some(account) = &self.account {
                        let number = self.errands.open_door(account, call, None);
                        self.door = Some(LiveDoor::new(number, call.clone(), now));
                    }
                }
                TakeOrder::ReadResult(call) => self.read_words(call.clone(), None),
            }
        }
    }

    // What a step ended is let go of and told. A take that ended with its mark standing is recovered at once.
    fn settle(&mut self, was_recovering: bool, now: u64, phone: &dyn TalkPhone) {
        if was_recovering && !self.is_recovering() {
            self.tell_recovery();
        }

        // The clock is there until its take was seen to end, once.
        let Some(take) = self.takes.take().filter(|_| self.clock.is_some()) else {
            return;
        };
        if take.has_started() {
            self.figures.start(now);
        }
        if self.is_running() {
            return;
        }

        self.clock = None;
        self.sound.let_go();
        self.tell_end(phone);
        if !self.is_recovering() {
            self.let_words_go();
        }
        if let Some(page) = self.read_today(phone) {
            self.recover(&page, phone);
        }
    }

    // Why it ended, where a person is told that: the code it ended with, or that nobody answered in time. A check that refused it has said so already.
    fn tell_end(&mut self, phone: &dyn TalkPhone) {
        let unanswered = self.check.as_ref().and_then(|check| check.refusal_so_far(phone));
        self.drop_check();
        let Some(take) = self.takes.take() else {
            return;
        };
        let Some(end) = take.ended() else {
            return;
        };

        self.figures.end(end, self.stop);
        if self.refusal.is_some() {
            return;
        }

        let told = end.code().and_then(|code| TalkRefusal::at_end(code, self.allowance));
        if end.cause() == EndCause::Refused {
            let unnamed = match end.code() {
                Some(_) => TalkRefusal::Defect,
                None => unanswered.unwrap_or(TalkRefusal::Busy),
            };
            let phase = if take.has_sessions() {
                "during"
            } else {
                "before"
            };

            let why = told.unwrap_or(unnamed);
            self.figures.refuse(why, end.code().map(LiveCode::code), phase);
            self.answer(TalkAnswer::to_refusal(why));
        } else {
            let ended = EndedTake {
                cause: end.cause(),
                code: end.code(),
                refusal: told,
                stop: self.stop,
                has_started: take.has_started(),
                has_added: take.has_started() && self.takes.offers_undo(),
            };
            self.shown.answer = ended.answer();
            self.feel = ended.feel().or(self.feel);
        }
        if let Some(account) = &self.account
            && told.is_some_and(TalkRefusal::is_unpaid)
        {
            phone.keep_let_in(account, false);
        }
    }

    // Nobody waits any more for the words that were asked for last.
    fn let_words_go(&mut self) {
        for unanswered in self.awaited.drain(..) {
            self.errands.let_go(unanswered.number);
        }
    }

    fn tell_recovery(&mut self) {
        self.let_words_go();

        if let Some(end) = self.takes.recovery().and_then(|recovery| recovery.ended()) {
            self.figures.end_recovery(end.cause(), end.answered());
        }
    }

    fn read_words(&mut self, call: CallId, expired: Option<PassNumber>) {
        let Some(account) = &self.account else {
            return;
        };

        let request = CallRequest::answer(&call, None);
        let number = self.errands.read(account, request.path(), expired);
        self.awaited.push(AwaitedWords {
            number,
            call,
            has_new_pass: expired.is_some(),
        });
    }

    // The phone is about to be another person's. What was said until now is theirs and saved, and everything is let go of. A mark that stands is found when they come back.
    pub fn change_seat(&mut self, phone: &dyn TalkPhone) {
        if self.is_recovering() {
            let answered = self.takes.recovery().map_or(0, |recovery| recovery.answered());
            self.figures.end_recovery_with_seat(answered);
        }

        if self.is_running() {
            let at = self.read_clock(&phone.now());
            let known = self.page.take();
            if let Some(page) = phone.read_page(at, &self.zone).or(known) {
                let moment = StepMoment::new(at, page.offset_seconds);
                let held = page.held.shown().clone();
                let step = self.takes.step(TakeInput::End, moment, held, &mut *phone.calls());
                self.save(&step, &page, false, phone);
            }
            self.figures.end_with_seat();
        }

        let left = mem::take(self);
        *self = TalkDesk::after(left);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use device_account::event_queue::{Event, EventValue};
    use device_account::person::Person;
    use device_account::phone_stores::SignedIn;
    use device_ai::ids::CallIds;
    use device_journal::talk::pause_rule::Loudness;
    use device_journal::talk::spoken_save::{HeldPage, SpokenSave};
    use device_kit::acts::Held;
    use device_kit::syncing::awaits::Awaits;
    use product_journal::page::Page;
    use sync_core::jcs::Canonical;
    use sync_core::json::Json;
    use sync_replica::model::replica_meta::Binding;

    use super::*;
    use crate::talk::answer::TalkSentence;
    use crate::talk::answers::PlanAnswer;

    struct CountedCallIds(u128);

    impl CallIds for CountedCallIds {
        fn mint(&mut self) -> Option<CallId> {
            Some(CallId::drawn(self.0))
        }
    }

    // A phone with one page, whose person has Windmill One and turned Talk on.
    struct PlayedPhone {
        now: Cell<u64>,
        signed_in: RefCell<SignedIn>,
        is_connected: Cell<bool>,
        is_turned_on: Cell<bool>,
        let_in: Cell<bool>,
        awaits_pages: Cell<Option<Awaits>>,
        has_page: Cell<bool>,
        takes_saves: Cell<bool>,
        page: RefCell<HeldPage>,
        // What another hand writes just before the next save, which is not taken then.
        written_over: RefCell<Option<HeldPage>>,
        calls: Cell<u128>,
        reports: RefCell<Vec<String>>,
        // What else was asked of it, as a story tells it.
        done: RefCell<Vec<&'static str>>,
    }

    impl PlayedPhone {
        fn new(text: &str) -> PlayedPhone {
            let day = Day::new("2027-01-15").unwrap();
            let page = match text {
                "" => Page::empty(day),
                text => Page::empty(day).with_body(text.to_owned()).unwrap(),
            };

            PlayedPhone {
                now: Cell::new(1_000),
                signed_in: RefCell::new(SignedIn::Account(PlayedPhone::john())),
                is_connected: Cell::new(true),
                is_turned_on: Cell::new(true),
                let_in: Cell::new(false),
                awaits_pages: Cell::new(None),
                has_page: Cell::new(true),
                takes_saves: Cell::new(true),
                page: RefCell::new(HeldPage::new(page, None, false)),
                written_over: RefCell::default(),
                calls: Cell::new(0),
                reports: RefCell::default(),
                done: RefCell::default(),
            }
        }

        fn john() -> Person {
            let account = AccountId::new("first-account").unwrap();
            Person::new(account, "John Doe", "john.doe@example.com")
        }

        fn text(&self) -> String {
            self.page.borrow().text().to_owned()
        }

        fn has_mark(&self) -> bool {
            self.page.borrow().mark().is_some()
        }
    }

    impl TalkPhone for PlayedPhone {
        fn now(&self) -> ClockReading {
            ClockReading::new(1_800_000_000_000 + self.now.get(), self.now.get(), "first")
        }

        fn calls(&self) -> Box<dyn CallIds> {
            self.calls.set(self.calls.get() + 1);
            Box::new(CountedCallIds(self.calls.get()))
        }

        fn is_connected(&self) -> bool {
            self.is_connected.get()
        }

        fn signed_in(&self) -> SignedIn {
            self.signed_in.borrow().clone()
        }

        fn is_turned_on(&self, _: &AccountId) -> bool {
            self.is_turned_on.get()
        }

        fn was_let_in(&self, _: &AccountId) -> bool {
            self.let_in.get()
        }

        fn keep_let_in(&self, _: &AccountId, is_let_in: bool) {
            let done = if is_let_in { "lets in" } else { "shuts out" };
            self.done.borrow_mut().push(done);
            self.let_in.set(is_let_in);
        }

        fn awaits_pages(&self) -> Option<Awaits> {
            self.awaits_pages.get()
        }

        fn read_page(&self, _: EpochMillis, _: &str) -> Option<PageRead> {
            self.has_page.get().then(|| PageRead {
                held: Held::new(None, self.page.borrow().clone()),
                offset_seconds: 0,
            })
        }

        fn save(&self, _: Option<Binding>, save: SpokenSave) -> bool {
            if let Some(other) = self.written_over.take() {
                self.page.replace(other);
                return false;
            }
            if self.takes_saves.get() {
                let saved = self.page.borrow().after(&save);
                self.page.replace(saved);
            }
            self.takes_saves.get()
        }

        fn forget_pass(&self) {
            self.done.borrow_mut().push("forgets the pass");
        }

        fn report(&self, _: CallName, word: &'static str) {
            self.reports.borrow_mut().push(word.to_owned());
        }
    }

    // How a take is stopped.
    enum Way {
        Heard(TalkHeard<'static>),
        // The phone goes to somebody else.
        Seat,
        // The phone goes on with an empty desk.
        Panic,
    }

    // Talk on a played phone, whose keeper has nothing done that a test does not say.
    struct Play {
        desk: TalkDesk,
        phone: PlayedPhone,
        // Everything it was told to do, as it is printed.
        orders: Vec<String>,
        // A line for each thing that was heard, with all that came of it.
        story: Vec<String>,
        sounds: Vec<u8>,
        shown: TalkShown,
        wakes_after: Option<u64>,
        feels: Vec<TalkFeel>,
        events: Vec<Event>,
        door: RequestNumber,
        call: Option<String>,
    }

    impl Play {
        const LOUD: i16 = 1_000;

        fn new(text: &str) -> Play {
            Play {
                desk: TalkDesk::default(),
                phone: PlayedPhone::new(text),
                orders: Vec::new(),
                story: Vec::new(),
                sounds: Vec::new(),
                shown: TalkShown::default(),
                wakes_after: None,
                feels: Vec::new(),
                events: Vec::new(),
                door: RequestNumber::new(0),
                call: None,
            }
        }

        // What there is to do now, as it is printed.
        fn hear(&mut self, heard: TalkHeard<'_>) -> Vec<String> {
            let name = Play::name(&heard);
            let page = self.phone.page.borrow().clone();
            let told_before = self.phone.reports.borrow().len();
            let told = self.desk.hear(heard, "Etc/UTC", &self.phone);

            let reports = self.phone.reports.borrow();
            let reports = reports[told_before..].iter().map(|word| format!("reports {word}"));
            let wakes = told.wakes_after.map(|after| format!("wakes in {after}"));
            let came_of_it = [
                told.orders.iter().map(Play::order).collect(),
                self.phone.done.take().into_iter().map(str::to_owned).collect(),
                self.changes(&told, &page),
                reports.collect(),
                wakes.into_iter().collect(),
            ];
            self.story.push(format!("{name}: {}", came_of_it.concat().join(", ")));

            let events = self.desk.figures().take_events();
            self.story.extend(events.iter().map(Play::event));
            self.events.extend(events);
            self.shown = told.shown;
            self.wakes_after = told.wakes_after;
            self.feels.extend(told.feel);

            for order in &told.orders {
                match order {
                    TalkOrder::OpenDoor(request) => {
                        self.door = request.number();
                        self.call = request.path().split('/').nth(3).map(str::to_owned);
                    }
                    TalkOrder::SendSound { sound, .. } => self.sounds.push(sound[0]),
                    TalkOrder::AskMicrophone
                    | TalkOrder::OpenMicrophone
                    | TalkOrder::CloseMicrophone
                    | TalkOrder::ReadPlan { .. }
                    | TalkOrder::Read(_)
                    | TalkOrder::SendWord { .. }
                    | TalkOrder::LetGo(_)
                    | TalkOrder::LetGoOfAll => {}
                }
            }
            let printed: Vec<String> =
                told.orders.iter().map(|order| format!("{order:?}")).collect();
            self.orders.extend(printed.clone());
            printed
        }

        fn name(heard: &TalkHeard<'_>) -> String {
            let number = |number: &RequestNumber| number.value();

            match heard {
                TalkHeard::Pressed { .. } => "pressed".to_owned(),
                TalkHeard::Held => "held".to_owned(),
                TalkHeard::Locked => "locked".to_owned(),
                TalkHeard::Ended => "ended".to_owned(),
                TalkHeard::LeftFront => "left".to_owned(),
                TalkHeard::MicrophoneAnswered { is_allowed } => format!("allowed {is_allowed}"),
                TalkHeard::MicrophoneStopped(stop) => format!("microphone {stop:?}"),
                TalkHeard::Frame(sound) => format!("sound {}", sound[0]),
                TalkHeard::NoPass { number: of, .. } => format!("no pass {}", number(of)),
                TalkHeard::Read { number: of, .. } => format!("read {}", number(of)),
                TalkHeard::PlanRead { number: of, answer } => {
                    format!("plan {} {answer:?}", number(of))
                }
                TalkHeard::Unopened {
                    number: of, status, ..
                } => format!("unopened {} {status:?}", number(of)),
                TalkHeard::Said { number: of, .. } => format!("said {}", number(of)),
                TalkHeard::Sent(of) => format!("sent {}", number(of)),
                TalkHeard::Lost { number: of, loss } => format!("lost {} {loss:?}", number(of)),
                TalkHeard::RoomOpened => "room opened".to_owned(),
                TalkHeard::Dismissed => "dismissed".to_owned(),
                TalkHeard::Woke => "woke".to_owned(),
            }
        }

        // With the pass that a request is not to go under again.
        fn order(order: &TalkOrder) -> String {
            let expired = match order {
                TalkOrder::Read(request) | TalkOrder::OpenDoor(request) => request.expired(),
                TalkOrder::AskMicrophone
                | TalkOrder::OpenMicrophone
                | TalkOrder::CloseMicrophone
                | TalkOrder::ReadPlan { .. }
                | TalkOrder::SendSound { .. }
                | TalkOrder::SendWord { .. }
                | TalkOrder::LetGo(_)
                | TalkOrder::LetGoOfAll => None,
            };
            let not_under = expired.map(|pass| format!(" not under {}", pass.value()));

            format!("{order:?}{}", not_under.unwrap_or_default())
        }

        // An event by its name, and each of its properties by its name and value.
        fn event(event: &Event) -> String {
            let printed = format!("{event:?}");
            let shape = ["", "Event", "name", "properties", "Label", "Number"];
            let words = printed
                .split(|letter: char| !letter.is_ascii_alphanumeric() && !"_-+.".contains(letter));

            words.filter(|word| !shape.contains(word)).collect::<Vec<_>>().join(" ")
        }

        // What a hand feels, and whatever a screen shows or the page holds otherwise than before.
        fn changes(&self, told: &TalkTold, page: &HeldPage) -> Vec<String> {
            let feels = told.feel.map(|feel| format!("feels {feel:?}"));

            let (before, now) = (&self.shown, &told.shown);
            let checks = match (before.is_checking, now.is_checking) {
                (false, true) => Some("checks".to_owned()),
                (true, false) => Some("checks no more".to_owned()),
                (false, false) | (true, true) => None,
            };
            let phase = now.phase.filter(|_| now.phase != before.phase);
            let phase = phase.map(|phase| match phase {
                TalkPhase::Take(phase) => format!("shows {phase:?}"),
                TalkPhase::Recovering | TalkPhase::Recovered => format!("shows {phase:?}"),
            });
            let says = (now.answer != before.answer).then(|| match now.answer {
                Some(TalkAnswer::Says { sentence, is_lit }) if is_lit => {
                    format!("says {sentence:?} over lit words")
                }
                Some(TalkAnswer::Says { sentence, .. }) => format!("says {sentence:?}"),
                Some(answer) => format!("says {answer:?}"),
                None => "says nothing".to_owned(),
            });

            let held = self.phone.page.borrow();
            let writes = (held.text() != page.text()).then(|| format!("writes {:?}", held.text()));
            let marks = match (page.mark().is_some(), held.mark().is_some()) {
                (false, true) => Some("marks the page".to_owned()),
                (true, false) => Some("clears the mark".to_owned()),
                (false, false) | (true, true) => None,
            };
            [feels, checks, phase, says, writes, marks].into_iter().flatten().collect()
        }

        fn wait(&mut self, millis: u64) -> Vec<String> {
            self.phone.now.set(self.phone.now.get() + millis);
            self.hear(TalkHeard::Woke)
        }

        fn wire(member: &str, name: &str) -> String {
            let wire = include_str!("../../../../../api-contract/ai/wire/fixtures.json");
            let wire = Json::parse(wire.as_bytes()).unwrap();
            let told = wire.get(member).unwrap().get(name).unwrap();
            Canonical::new(told).into_string()
        }

        fn refused(code: &str) -> String {
            format!(r#"{{"allowance":null,"code":"{code}"}}"#)
        }

        fn press(&mut self) -> Vec<String> {
            self.hear(TalkHeard::Pressed {
                is_microphone_allowed: true,
            })
        }

        // Of the two reads that a press asked for, by their numbers.
        fn let_in(&mut self, plan: u64, allowance: u64) -> Vec<String> {
            let body = Play::wire("allowances", "one_owner");
            self.hear(TalkHeard::Read {
                number: RequestNumber::new(allowance),
                pass: PassNumber::new(1),
                answer: Some((200, body.as_bytes())),
            });

            self.hear(TalkHeard::PlanRead {
                number: RequestNumber::new(plan),
                answer: PlanAnswer::WindmillOne,
            })
        }

        fn say(&mut self, text: &str) -> Vec<String> {
            let number = self.door;
            self.hear(TalkHeard::Said { number, text })
        }

        fn start(&mut self) -> Vec<String> {
            let call = self.call.clone().unwrap();
            self.say(&format!(
                r#"{{"type":"started","callId":"{call}","remainingSeconds":600}}"#
            ))
        }

        // A tenth of a second in which somebody speaks, whose first byte tells it from the others.
        fn speak(&mut self, mark: u8) -> Vec<String> {
            self.phone.now.set(self.phone.now.get() + 100);
            let mut sound = Play::LOUD.to_le_bytes().repeat(Energy::FRAME_SAMPLES);
            sound[0] = mark;
            self.hear(TalkHeard::Frame(sound))
        }

        // The next tenth of a second, in which nobody speaks. It comes at once, as from a microphone that is read late.
        fn is_silent(&mut self) -> Vec<String> {
            self.hear(TalkHeard::Frame(vec![0; 2 * Energy::FRAME_SAMPLES]))
        }

        fn loses(&mut self, number: u64, loss: LineLoss) -> Vec<String> {
            let number = RequestNumber::new(number);
            self.hear(TalkHeard::Lost { number, loss })
        }

        fn sent(&mut self) -> Vec<String> {
            self.hear(TalkHeard::Sent(self.door))
        }

        fn stop(&mut self, way: Way) -> Vec<String> {
            match way {
                Way::Heard(heard) => return self.hear(heard),
                Way::Seat => self.desk.change_seat(&self.phone),
                Way::Panic => self.desk = TalkDesk::after(mem::take(&mut self.desk)),
            }

            self.hear(TalkHeard::Woke)
        }

        fn listening(text: &str) -> Play {
            let mut play = Play::new(text);
            play.press();
            play.let_in(1, 2);
            play.start();
            play
        }

        fn events(&mut self) -> Vec<Event> {
            mem::take(&mut self.events)
        }

        fn story(&mut self) -> Vec<String> {
            mem::take(&mut self.story)
        }

        fn answers_plan(&mut self, number: u64, answer: PlanAnswer) -> Vec<String> {
            let number = RequestNumber::new(number);
            self.hear(TalkHeard::PlanRead { number, answer })
        }

        // By the request's number, under the pass of the same number.
        fn answers(&mut self, number: u64, status: u16, body: &str) -> Vec<String> {
            self.hear(TalkHeard::Read {
                number: RequestNumber::new(number),
                pass: PassNumber::new(number),
                answer: Some((status, body.as_bytes())),
            })
        }
    }

    fn label(name: &'static str, value: &'static str) -> (&'static str, EventValue) {
        (name, EventValue::Label(value))
    }

    fn number(name: &'static str, value: u32) -> (&'static str, EventValue) {
        (name, EventValue::Number(value))
    }

    #[test]
    fn a_person_presses_speaks_and_reads_their_words_on_the_page() {
        let mut play = Play::new("Big task");
        assert_eq!(play.press(), ["ReadPlan(1)", "Read(2)"]);
        assert!(play.shown.is_checking);
        assert_eq!(play.let_in(1, 2), ["OpenDoor(3)"]);
        assert_eq!(play.start(), ["OpenMicrophone"]);

        assert_eq!(play.speak(1), ["SendSound(3, 4800 bytes)"]);
        assert_eq!(play.sent(), Vec::<String>::new());
        play.say(r#"{"type":"text","turn":1,"delta":"Hel"}"#);
        play.say(r#"{"type":"turn","turn":1,"text":"Hello"}"#);
        let shown = play.shown.page.clone().unwrap();
        assert_eq!(shown.text().as_str(), "Big task\n\nHello");
        assert_eq!(play.phone.text(), "Big task\n\nHello");

        let end = ["CloseMicrophone", r#"SendWord(3, {"type":"end"})"#];
        assert_eq!(play.hear(TalkHeard::Ended), end);
        play.sent();
        let over = play.say(&Play::wire("liveTerminals", "completed"));

        assert_eq!(over, ["LetGo(3)"]);
        assert_eq!(play.phone.text(), "Big task\n\nHello");
        assert!(!play.phone.has_mark());
        assert_eq!(play.shown.answer, Some(TalkAnswer::Added));
        assert_eq!(play.phone.reports.take(), Vec::<String>::new());
        assert_eq!(
            play.events(),
            [
                Event::new(
                    "journal_talk_started",
                    vec![label("open", "slow"), label("wait", "0-0.5")]
                ),
                Event::new(
                    "journal_talk_ended",
                    vec![
                        label("pressed", "tap"),
                        label("open", "slow"),
                        label("cause", "person"),
                        number("bridges", 0),
                        number("reads_failed", 0),
                        label("seconds", "0-10"),
                        number("turns", 1),
                        number("commits", 0),
                    ]
                ),
            ]
        );
    }

    #[test]
    fn a_press_whose_pages_do_not_come_says_what_keeps_them() {
        let refused_after = |awaits: Awaits, wait: u64| {
            let mut play = Play::new("");
            play.phone.awaits_pages.set(Some(awaits));
            play.press();
            assert_eq!(play.wait(wait.saturating_sub(1)), Vec::<String>::new());
            assert_eq!(play.shown.is_checking, wait > 0);

            play.wait(wait.min(1));
            assert!(!play.shown.is_checking);
            play.shown.answer
        };

        let refused = [
            refused_after(Awaits::Network, 15_000),
            refused_after(Awaits::Answers, 15_000),
            refused_after(Awaits::Update, 0),
            refused_after(Awaits::SignIn, 0),
        ];
        let expected = [
            TalkRefusal::Offline,
            TalkRefusal::Busy,
            TalkRefusal::UpdateRequired,
            TalkRefusal::SignedOut,
        ];
        assert_eq!(
            refused,
            expected.map(|why| Some(TalkAnswer::to_refusal(why)))
        );
    }

    #[test]
    fn nothing_asks_for_the_microphone_before_every_other_check_has_passed() {
        let microphone = |play: &Play| {
            let orders = play.orders.iter();
            orders.filter(|order| order.ends_with("Microphone")).cloned().collect::<Vec<_>>()
        };
        let press = |play: &mut Play| {
            play.hear(TalkHeard::Pressed {
                is_microphone_allowed: false,
            })
        };

        let mut signed_out = Play::new("");
        signed_out.phone.signed_in.replace(SignedIn::Nobody);
        press(&mut signed_out);
        assert_eq!(
            signed_out.shown.answer,
            Some(TalkAnswer::to_refusal(TalkRefusal::SignedOut))
        );

        let mut offline = Play::new("");
        offline.phone.is_connected.set(false);
        press(&mut offline);
        assert_eq!(
            offline.shown.answer,
            Some(TalkAnswer::to_refusal(TalkRefusal::Offline))
        );

        let mut without_pages = Play::new("");
        without_pages.phone.awaits_pages.set(Some(Awaits::Network));
        press(&mut without_pages);
        assert_eq!(without_pages.wait(14_999), Vec::<String>::new());
        assert!(without_pages.shown.is_checking);
        without_pages.wait(1);
        assert_eq!(
            without_pages.shown.answer,
            Some(TalkAnswer::to_refusal(TalkRefusal::Offline))
        );

        let mut turned_off = Play::new("");
        turned_off.phone.is_turned_on.set(false);
        press(&mut turned_off);
        turned_off.let_in(1, 2);
        assert_eq!(
            turned_off.shown.answer,
            Some(TalkAnswer::to_refusal(TalkRefusal::NotTurnedOn))
        );

        let mut unanswered = Play::new("");
        press(&mut unanswered);
        unanswered.hear(TalkHeard::PlanRead {
            number: RequestNumber::new(1),
            answer: PlanAnswer::WindmillOne,
        });
        assert_eq!(unanswered.wait(9_999), Vec::<String>::new());
        assert_eq!(unanswered.wait(1), ["LetGo(2)"]);
        assert_eq!(
            unanswered.shown.answer,
            Some(TalkAnswer::to_refusal(TalkRefusal::Busy))
        );

        let refused = [signed_out, offline, without_pages, turned_off, unanswered];
        let asked: Vec<String> = refused.iter().flat_map(microphone).collect();
        assert_eq!(asked, Vec::<String>::new());

        let mut allowed = Play::new("");
        press(&mut allowed);
        assert_eq!(microphone(&allowed), Vec::<String>::new());
        assert_eq!(allowed.let_in(1, 2), ["AskMicrophone"]);
        let answered = allowed.hear(TalkHeard::MicrophoneAnswered { is_allowed: true });
        assert_eq!(answered, ["OpenDoor(3)"]);
        assert_eq!(allowed.start(), ["OpenMicrophone"]);

        let mut denied = Play::new("");
        press(&mut denied);
        denied.let_in(1, 2);
        let answered = denied.hear(TalkHeard::MicrophoneAnswered { is_allowed: false });
        assert_eq!(answered, Vec::<String>::new());
        assert_eq!(
            denied.shown.answer,
            Some(TalkAnswer::to_refusal(TalkRefusal::Microphone))
        );
    }

    // INV-3 of journal-talk.md, for a press that has come to no take yet.
    #[test]
    fn a_press_whose_person_leaves_while_it_is_looked_into_comes_to_nothing_whatever_answers_later()
    {
        let mut reading = Play::new("");
        reading.press();
        reading.hear(TalkHeard::LeftFront);
        assert!(!reading.shown.is_checking);
        reading.let_in(1, 2);
        reading.wait(15_000);
        assert_eq!(
            reading.orders,
            ["ReadPlan(1)", "Read(2)", "LetGo(1)", "LetGo(2)"]
        );

        let mut asking = Play::new("");
        asking.hear(TalkHeard::Pressed {
            is_microphone_allowed: false,
        });
        asking.let_in(1, 2);
        asking.hear(TalkHeard::LeftFront);
        assert!(!asking.shown.is_checking);
        asking.hear(TalkHeard::MicrophoneAnswered { is_allowed: true });
        assert_eq!(asking.orders, ["ReadPlan(1)", "Read(2)", "AskMicrophone"]);

        assert_eq!([reading.shown.answer, asking.shown.answer], [None, None]);
    }

    // INV-3 of journal-talk.md. Whoever leaves the app, or the phone, takes back what waits; what they said before another end still goes.
    #[test]
    fn once_a_take_is_stopped_nothing_that_is_heard_leaves_and_the_microphone_is_closed() {
        let ways = [
            Way::Heard(TalkHeard::Ended),
            Way::Heard(TalkHeard::LeftFront),
            Way::Heard(TalkHeard::MicrophoneStopped(MicrophoneStop::Taken)),
            Way::Heard(TalkHeard::MicrophoneStopped(MicrophoneStop::Gone)),
            Way::Heard(TalkHeard::MicrophoneStopped(MicrophoneStop::Failed)),
            Way::Seat,
            Way::Panic,
        ];

        for (place, way) in ways.into_iter().enumerate() {
            let mut play = Play::listening("");
            for mark in 1..=3 {
                play.speak(mark);
            }
            assert_eq!(play.sounds, [1], "{place}");

            let orders = play.stop(way);
            let is_closed = ["CloseMicrophone", "LetGoOfAll"].contains(&&*orders[0]);
            assert!(is_closed, "{place}: {orders:?}");

            let heard_later: Vec<String> = (4..=30)
                .flat_map(|mark| [play.speak(mark), play.sent()])
                .flatten()
                .filter(|order| {
                    !order.starts_with("SendSound(3") && !order.starts_with("SendWord(3")
                })
                .collect();
            let spoken_before: &[u8] = match place {
                1 | 5 | 6 => &[1],
                _ => &[1, 2, 3],
            };
            assert_eq!(play.sounds, spoken_before, "{place}");
            assert_eq!(heard_later, Vec::<String>::new(), "{place}");
        }
    }

    #[test]
    fn a_connection_that_takes_nothing_for_two_seconds_is_bridged_and_what_was_said_goes_on_the_next()
     {
        let mut play = Play::listening("");
        for mark in 1..=20 {
            play.speak(mark);
        }
        assert_eq!(play.sounds, [1]);
        assert_eq!(play.wakes_after, Some(100));

        // One that is slow, and not dead, goes on with the next.
        play.sent();
        assert_eq!(
            (play.sounds.as_slice(), play.wakes_after),
            (&[1, 2][..], Some(2_000))
        );
        for mark in 21..=39 {
            play.speak(mark);
        }
        assert_eq!(play.sounds, [1, 2]);

        let bridged = play.speak(40);
        assert_eq!(bridged, Vec::<String>::new());
        assert_eq!(play.wait(0), ["LetGo(3)", "OpenDoor(4)", "Read(5)"]);
        play.speak(41);
        assert_eq!(play.start(), ["SendSound(4, 4800 bytes)"]);
        for _ in 0..60 {
            play.sent();
        }

        let after_the_bridge = play.sounds.split_off(2);
        assert_eq!(after_the_bridge.last(), Some(&41));
        assert!(after_the_bridge.is_sorted());
        play.hear(TalkHeard::LeftFront);
        let ended = play.wait(15_000);
        assert_eq!(ended, ["LetGo(4)", "LetGo(5)", "Read(6)", "Read(7)"]);
        let told = format!("{:?}", play.events());
        assert!(told.contains(r#"("bridge_1", Label("backlog"))"#), "{told}");
    }

    // Its microphone opens before the check has answered, and the words of the take before still stand on the page.
    #[test]
    fn a_take_that_is_ended_before_it_began_does_not_answer_for_the_one_before() {
        let mut play = Play::listening("");
        play.say(r#"{"type":"turn","turn":1,"text":"Hello"}"#);
        play.hear(TalkHeard::Ended);
        play.say(&Play::wire("liveTerminals", "completed"));
        assert_eq!(play.shown.answer, Some(TalkAnswer::Added));

        let opened = play.press();
        assert_eq!(opened, ["OpenMicrophone", "ReadPlan(4)", "Read(5)"]);
        assert_eq!(play.shown.answer, None);

        play.hear(TalkHeard::Ended);
        assert_eq!(play.shown.answer, None);
        assert_eq!(play.phone.text(), "Hello");
    }

    #[test]
    fn a_hand_feels_what_happens_and_a_screen_shows_how_long_and_how_loud() {
        let mut play = Play::listening("Big task");
        assert_eq!(play.feels, [TalkFeel::Pressed, TalkFeel::MicrophoneOpened]);
        play.speak(1);
        play.speak(1);
        let listening = play.shown.listening.clone().unwrap();
        let loudness = listening.loudness().map(Loudness::hundredths);
        assert_eq!((listening.sounds(), loudness), (2, Some(59)));
        let shown_from = [listening.last_minute_at(), listening.ends_at()];
        assert_eq!(
            shown_from.map(|at| at - listening.since()),
            [540_000, 600_000]
        );

        play.feels.clear();
        play.hear(TalkHeard::Held);
        play.hear(TalkHeard::Locked);
        play.hear(TalkHeard::Ended);
        play.hear(TalkHeard::Ended);
        assert_eq!(play.feels, [TalkFeel::Locked, TalkFeel::PersonEnded]);
        assert_eq!(play.shown.listening, None);

        play.say(&Play::wire("liveTerminals", "completed"));
        assert_eq!(play.shown.answer, Some(TalkAnswer::Added));
        play.hear(TalkHeard::Dismissed);
        assert_eq!(play.shown.answer, None);

        // A press that opens a question instead is not felt, and one that says a sentence is.
        play.feels.clear();
        play.phone.signed_in.replace(SignedIn::Nobody);
        play.press();
        assert_eq!(play.shown.answer, Some(TalkAnswer::AsksToSignIn));
        assert_eq!(play.feels, []);
        play.phone.signed_in.replace(SignedIn::Account(PlayedPhone::john()));
        play.phone.is_connected.set(false);
        play.press();
        let offline = TalkAnswer::to_refusal(TalkRefusal::Offline);
        assert_eq!(play.shown.answer, Some(offline));
        assert_eq!(play.feels, [TalkFeel::Refused]);
    }

    #[test]
    fn an_answer_goes_with_its_day_unless_it_says_that_the_day_is_over() {
        let open_tomorrow = |play: &mut Play| {
            let page = Page::empty(Day::new("2027-01-16").unwrap());
            play.phone.page.replace(HeldPage::new(page, None, false));
            play.hear(TalkHeard::RoomOpened);
        };

        let mut offline = Play::new("Big task");
        offline.phone.is_connected.set(false);
        offline.hear(TalkHeard::RoomOpened);
        offline.press();
        offline.hear(TalkHeard::RoomOpened);
        let needs_connection = TalkAnswer::to_refusal(TalkRefusal::Offline);
        assert_eq!(offline.shown.answer, Some(needs_connection));
        open_tomorrow(&mut offline);
        assert_eq!(offline.shown.answer, None);

        // The day has sixteen hours left as the played clock begins.
        let mut late = Play::new("Big task");
        late.phone.now.set(57_540_000);
        late.hear(TalkHeard::RoomOpened);
        late.press();
        late.let_in(1, 2);
        late.start();
        late.phone.now.set(57_600_000);
        late.hear(TalkHeard::Woke);
        late.say(&Play::wire("liveTerminals", "completed"));
        open_tomorrow(&mut late);
        let day_ended = TalkAnswer::Says {
            sentence: TalkSentence::DayEnds,
            is_lit: false,
        };
        assert_eq!(late.shown.answer, Some(day_ended));
    }

    #[test]
    fn whoever_was_let_in_last_is_heard_from_the_touch_on_and_nothing_leaves_before_the_service_listens()
     {
        let mut play = Play::new("");
        play.phone.let_in.set(true);
        assert_eq!(play.press(), ["OpenMicrophone", "ReadPlan(1)", "Read(2)"]);
        play.speak(1);
        play.speak(2);

        assert_eq!(play.let_in(1, 2), ["OpenDoor(3)"]);
        play.speak(3);
        assert_eq!(play.sounds, Vec::<u8>::new());
        play.start();
        for _ in 0..3 {
            play.sent();
        }
        assert_eq!(play.sounds, [1, 2, 3]);

        // The next check finds no Windmill One any more, so what was heard goes and the press after it waits.
        let mut refused = Play::new("");
        refused.phone.let_in.set(true);
        refused.press();
        refused.speak(1);
        refused.hear(TalkHeard::PlanRead {
            number: RequestNumber::new(1),
            answer: PlanAnswer::NoWindmillOne,
        });
        let body = Play::wire("allowances", "free");
        let answered = refused.hear(TalkHeard::Read {
            number: RequestNumber::new(2),
            pass: PassNumber::new(1),
            answer: Some((200, body.as_bytes())),
        });
        assert_eq!(answered, ["CloseMicrophone"]);
        assert_eq!(
            refused.shown.answer,
            Some(TalkAnswer::to_refusal(TalkRefusal::NoWindmillOne))
        );
        assert_eq!(refused.sounds, Vec::<u8>::new());
        assert_eq!(refused.press(), ["ReadPlan(3)", "Read(4)"]);
        assert_eq!(
            refused.events(),
            [
                Event::new(
                    "journal_talk_refused",
                    vec![
                        label("reason", "noWindmillOne"),
                        label("phase", "before"),
                        label("open", "quick"),
                    ]
                ),
                Event::new(
                    "journal_talk_ended",
                    vec![
                        label("pressed", "tap"),
                        label("open", "quick"),
                        label("cause", "refused"),
                        number("bridges", 0),
                        number("reads_failed", 0),
                        label("seconds", "0-10"),
                        number("turns", 0),
                        number("commits", 0),
                    ]
                ),
            ]
        );
    }

    #[test]
    fn a_pass_that_has_expired_is_renewed_once_at_each_door() {
        let expired = Play::refused("pass_expired");
        let unopened = |play: &mut Play| {
            play.hear(TalkHeard::Unopened {
                number: play.door,
                pass: PassNumber::new(play.door.value()),
                status: Some(401),
            })
        };

        let mut play = Play::new("");
        play.press();
        play.answers(2, 401, &expired);
        play.let_in(1, 3);
        unopened(&mut play);
        unopened(&mut play);
        assert_eq!(
            play.story(),
            [
                "pressed: ReadPlan(1), Read(2), forgets the pass, feels Pressed, checks, wakes in 10000",
                "read 2: Read(3) not under 2, wakes in 10000",
                "read 3: wakes in 10000",
                "plan 1 WindmillOne: OpenDoor(4), lets in, checks no more, shows Connecting, marks the page, wakes in 15000",
                "unopened 4 Some(401): OpenDoor(5) not under 4, wakes in 15000",
                "unopened 5 Some(401): feels Refused, shows Ended, says NotAvailable, clears the mark, reports invalid-answer",
                "journal_talk_ended pressed tap open slow cause refused bridges 0 reads_failed 0 turns 0 commits 0 code invalid-answer",
                "journal_talk_refused reason defect phase during open slow code invalid-answer"
            ]
        );

        let mut twice = Play::new("");
        twice.press();
        twice.answers(2, 401, &expired);
        twice.answers(3, 401, &expired);
        twice.answers_plan(1, PlanAnswer::WindmillOne);
        assert_eq!(
            twice.story(),
            [
                "pressed: ReadPlan(1), Read(2), forgets the pass, feels Pressed, checks, wakes in 10000",
                "read 2: Read(3) not under 2, wakes in 10000",
                "read 3: wakes in 10000",
                "plan 1 WindmillOne: shuts out, feels Refused, checks no more, says NotAvailable, reports pass_expired",
                "journal_talk_refused reason defect phase before open slow code pass_expired"
            ]
        );
    }

    #[test]
    fn a_take_that_was_cut_off_gets_its_words_once_the_pages_are_here_and_its_person_is_in() {
        let mut play = Play::listening("Big task");
        play.speak(1);
        let phone = play.phone;
        let mut again = Play::new("");
        again.phone = phone;

        again.phone.awaits_pages.set(Some(Awaits::Answers));
        assert_eq!(again.hear(TalkHeard::RoomOpened), Vec::<String>::new());
        again.hear(TalkHeard::RoomOpened);
        again.phone.awaits_pages.set(None);
        again.phone.signed_in.replace(SignedIn::Paused(PlayedPhone::john()));
        assert_eq!(again.hear(TalkHeard::RoomOpened), Vec::<String>::new());
        again.phone.signed_in.replace(SignedIn::Account(PlayedPhone::john()));
        assert_eq!(again.hear(TalkHeard::RoomOpened), ["Read(1)"]);

        let words = Play::wire("liveTerminals", "completed");
        again.hear(TalkHeard::Read {
            number: RequestNumber::new(1),
            pass: PassNumber::new(1),
            answer: Some((200, words.as_bytes())),
        });
        assert_eq!(again.phone.text(), "Big task\n\nHello");
        assert!(!again.phone.has_mark());
        assert_eq!(
            again.events(),
            [
                Event::new(
                    "journal_talk_recovery_waiting",
                    vec![label("reason", "scope")]
                ),
                Event::new(
                    "journal_talk_recovery_waiting",
                    vec![label("reason", "session")]
                ),
                Event::new(
                    "journal_talk_recovered",
                    vec![
                        label("cause", "recovered"),
                        number("sessions", 1),
                        number("answered", 1),
                        number("gone", 0),
                        number("written", 1),
                    ]
                ),
            ]
        );
    }

    #[test]
    fn a_press_that_finds_no_page_leaves_a_recovery_reading_to_its_end() {
        let mut play = Play::listening("Big task");
        play.speak(1);
        play.stop(Way::Panic);
        play.events();
        assert_eq!(play.hear(TalkHeard::RoomOpened), ["Read(4)"]);
        play.hear(TalkHeard::Read {
            number: RequestNumber::new(4),
            pass: PassNumber::new(1),
            answer: None,
        });
        assert_eq!(play.wakes_after, Some(5_000));

        play.phone.has_page.set(false);
        play.press();
        let busy = TalkAnswer::to_refusal(TalkRefusal::Busy);
        assert_eq!(play.shown.answer, Some(busy));
        assert_eq!(play.wakes_after, Some(5_000));
        assert_eq!(play.wait(5_000), ["Read(5)"]);
        assert_eq!(play.wakes_after, Some(594_900));

        play.phone.has_page.set(true);
        let words = Play::wire("liveTerminals", "completed");
        play.hear(TalkHeard::Read {
            number: RequestNumber::new(5),
            pass: PassNumber::new(1),
            answer: Some((200, words.as_bytes())),
        });
        assert_eq!(play.phone.text(), "Big task\n\nHello");
        assert_eq!(
            play.events(),
            [
                Event::new(
                    "journal_talk_refused",
                    vec![
                        label("reason", "busy"),
                        label("phase", "before"),
                        label("open", "quick"),
                    ]
                ),
                Event::new(
                    "journal_talk_recovered",
                    vec![
                        label("cause", "recovered"),
                        number("sessions", 1),
                        number("answered", 1),
                        number("gone", 0),
                        number("written", 1),
                    ]
                ),
            ]
        );
    }

    #[test]
    fn a_press_that_finds_no_page_tells_no_second_end_of_the_take_before_it() {
        let mut play = Play::listening("");
        play.say(r#"{"type":"turn","turn":1,"text":"Hello"}"#);
        play.hear(TalkHeard::Ended);
        play.say(&Play::wire("liveTerminals", "completed"));
        play.events();

        play.phone.let_in.set(false);
        play.phone.has_page.set(false);
        play.press();
        play.let_in(4, 5);
        let busy = TalkAnswer::to_refusal(TalkRefusal::Busy);
        assert_eq!(play.shown.answer, Some(busy));
        play.phone.has_page.set(true);
        play.wait(1_000);

        assert_eq!(
            play.events(),
            [Event::new(
                "journal_talk_refused",
                vec![
                    label("reason", "busy"),
                    label("phase", "before"),
                    label("open", "slow"),
                ]
            )]
        );
    }

    #[test]
    fn a_recovery_whose_page_another_hand_wrote_over_is_told_once() {
        let mut play = Play::listening("Big task");
        play.speak(1);
        play.hear(TalkHeard::Lost {
            number: play.door,
            loss: LineLoss::Broken,
        });
        play.start();
        play.stop(Way::Panic);
        play.events();
        assert_eq!(play.hear(TalkHeard::RoomOpened), ["Read(6)", "Read(7)"]);

        let page = Page::empty(Day::new("2027-01-15").unwrap());
        let page = page.with_body("Small task".to_owned()).unwrap();
        play.phone.written_over.replace(Some(HeldPage::new(page, None, false)));
        let words = Play::wire("liveTerminals", "completed");
        play.hear(TalkHeard::Read {
            number: RequestNumber::new(6),
            pass: PassNumber::new(1),
            answer: Some((200, words.as_bytes())),
        });

        assert_eq!(play.phone.text(), "Small task");
        assert_eq!(
            play.events(),
            [Event::new(
                "journal_talk_recovered",
                vec![
                    label("cause", "dropped"),
                    number("sessions", 2),
                    number("answered", 0),
                    number("gone", 0),
                    number("written", 0),
                ]
            )]
        );
    }

    #[test]
    fn whoever_leaves_keeps_what_they_said_and_no_answer_of_theirs_is_heard_by_the_next() {
        let mut play = Play::listening("");
        play.speak(1);
        play.say(r#"{"type":"turn","turn":1,"text":"Big task"}"#);
        play.say(r#"{"type":"text","turn":2,"delta":"Small task"}"#);

        play.desk.change_seat(&play.phone);
        assert_eq!(play.phone.text(), "Big task");
        assert!(play.phone.has_mark());

        let late = play.say(r#"{"type":"turn","turn":2,"text":"Small task"}"#);
        assert_eq!(late, ["LetGoOfAll"]);
        assert_eq!(play.phone.text(), "Big task");
        assert_eq!(play.shown, TalkShown::default());
        let told = format!("{:?}", play.events());
        assert!(told.contains(r#"("cause", Label("seat"))"#), "{told}");
    }

    #[test]
    fn neither_a_sound_nor_a_word_is_in_what_is_printed_reported_or_told() {
        let mut play = Play::new("Original entity");
        play.phone.let_in.set(true);
        play.press();
        play.speak(77);
        play.let_in(1, 2);
        play.start();
        play.speak(78);
        play.say(r#"{"type":"turn","turn":1,"text":"Big task"}"#);
        play.say(r#"{"type":"text","turn":2,"delta":"Small task"}"#);
        play.say(r#"{"type":"Small task"}"#);

        let printed = [
            format!("{:?}", play.desk),
            format!("{:?}", play.shown),
            format!("{:?}", play.orders),
            format!("{:?}", play.phone.reports),
            format!("{:?}", play.events()),
        ]
        .concat();
        let leaks = ["Original", "Big", "Small", "77", "78", "232, 3", "John"];
        let leaked: Vec<&str> = leaks.into_iter().filter(|leak| printed.contains(leak)).collect();
        assert_eq!(leaked, Vec::<&str>::new());
        assert_eq!(play.phone.reports.take(), ["invalid-answer"]);
        assert_eq!(play.phone.text(), "Original entity\n\nBig task Small task");
    }

    #[test]
    fn a_press_is_looked_into_once_and_is_over_where_its_person_goes() {
        let one_owner = Play::wire("allowances", "one_owner");
        let press = |play: &mut Play| {
            play.hear(TalkHeard::Pressed {
                is_microphone_allowed: false,
            })
        };
        let mut play = Play::new("Big task");
        play.phone.let_in.set(true);

        // An answer to another request, or a yes that nobody asked for, changes nothing.
        play.phone.awaits_pages.set(Some(Awaits::Answers));
        press(&mut play);
        press(&mut play);
        play.phone.awaits_pages.set(None);
        play.wait(100);
        play.answers(9, 200, &one_owner);
        play.answers_plan(1, PlanAnswer::WindmillOne);
        play.answers_plan(9, PlanAnswer::NoWindmillOne);
        play.hear(TalkHeard::MicrophoneAnswered { is_allowed: true });
        play.hear(TalkHeard::Ended);
        play.answers(2, 200, &one_owner);
        assert_eq!(
            play.story(),
            [
                "pressed: forgets the pass, feels Pressed, checks, wakes in 100",
                "pressed: wakes in 100",
                "woke: ReadPlan(1), Read(2), wakes in 10000",
                "read 9: wakes in 10000",
                "plan 1 WindmillOne: wakes in 10000",
                "plan 9 NoWindmillOne: wakes in 10000",
                "allowed true: wakes in 10000",
                "ended: LetGo(2), feels PersonEnded, checks no more",
                "journal_talk_cancelled step checking",
                "read 2: "
            ]
        );

        press(&mut play);
        play.hear(TalkHeard::LeftFront);
        assert_eq!(
            play.story(),
            [
                "pressed: ReadPlan(3), Read(4), forgets the pass, feels Pressed, checks, wakes in 10000",
                "left: LetGo(3), LetGo(4), checks no more"
            ]
        );

        // Its account is asked for at every step, and the last is the yes to the microphone. What is told of the press before is not of this one.
        press(&mut play);
        play.phone.signed_in.replace(SignedIn::Nobody);
        play.wait(0);
        play.phone.signed_in.replace(SignedIn::Account(PlayedPhone::john()));
        press(&mut play);
        play.answers_plan(5, PlanAnswer::NoWindmillOne);
        play.let_in(7, 8);
        play.phone.signed_in.replace(SignedIn::Nobody);
        play.hear(TalkHeard::MicrophoneAnswered { is_allowed: true });
        assert_eq!(
            play.story(),
            [
                "pressed: ReadPlan(5), Read(6), forgets the pass, feels Pressed, checks, wakes in 10000",
                "woke: LetGo(5), LetGo(6), checks no more, says AsksToSignIn",
                "journal_talk_refused reason signedOut phase before open slow",
                "pressed: ReadPlan(7), Read(8), forgets the pass, feels Pressed, checks, says nothing, wakes in 10000",
                "plan 5 NoWindmillOne: wakes in 10000",
                "read 8: wakes in 10000",
                "plan 7 WindmillOne: AskMicrophone, lets in",
                "allowed true: checks no more, says AsksToSignIn",
                "journal_talk_refused reason signedOut phase before open slow"
            ]
        );

        play.phone.signed_in.replace(SignedIn::Account(PlayedPhone::john()));
        press(&mut play);
        play.answers(10, 200, &one_owner);
        play.wait(10_000);
        play.phone.awaits_pages.set(Some(Awaits::Answers));
        press(&mut play);
        play.phone.is_connected.set(false);
        play.wait(100);
        assert_eq!(
            play.story(),
            [
                "pressed: ReadPlan(9), Read(10), forgets the pass, feels Pressed, checks, says nothing, wakes in 10000",
                "read 10: wakes in 10000",
                "woke: LetGo(9), shuts out, feels Refused, checks no more, says NeedsConnection",
                "journal_talk_refused reason offline phase before open slow",
                "pressed: forgets the pass, feels Pressed, checks, says nothing, wakes in 100",
                "woke: feels Refused, checks no more, says NeedsConnection",
                "journal_talk_refused reason offline phase before open slow"
            ]
        );
    }

    #[test]
    fn a_quick_take_that_comes_to_nothing_says_why_and_leaves_no_sound_for_the_next() {
        let mut play = Play::new("");
        play.phone.let_in.set(true);
        play.phone.is_turned_on.set(false);
        play.press();
        play.hear(TalkHeard::Ended);
        assert_eq!(
            play.story(),
            [
                "pressed: ReadPlan(1), Read(2), forgets the pass, feels Pressed, checks, wakes in 10000",
                "ended: LetGo(1), LetGo(2), feels PersonEnded, checks no more",
                "journal_talk_cancelled step checking"
            ]
        );

        play.phone.is_turned_on.set(true);
        play.press();
        play.speak(1);
        play.answers_plan(3, PlanAnswer::NoWindmillOne);
        play.answers(4, 200, &Play::wire("allowances", "free"));
        assert_eq!(
            play.story(),
            [
                "pressed: OpenMicrophone, ReadPlan(3), Read(4), forgets the pass, feels MicrophoneOpened, checks, shows Connecting, wakes in 10000",
                "sound 1: wakes in 9900",
                "plan 3 NoWindmillOne: wakes in 9900",
                "read 4: CloseMicrophone, shuts out, feels Refused, checks no more, shows Ended, says PartOfWindmillOne",
                "journal_talk_refused reason noWindmillOne phase before open quick",
                "journal_talk_ended pressed tap open quick cause refused bridges 0 reads_failed 0 seconds 0-10 turns 0 commits 0"
            ]
        );

        play.phone.let_in.set(true);
        play.press();
        play.speak(2);
        play.let_in(5, 6);
        play.start();
        play.press();
        play.say(&Play::wire("liveTerminals", "idle"));
        assert_eq!(play.sounds, [2]);
        assert_eq!(
            play.story(),
            [
                "pressed: OpenMicrophone, ReadPlan(5), Read(6), forgets the pass, feels MicrophoneOpened, checks, shows Connecting, says nothing, wakes in 10000",
                "sound 2: wakes in 9900",
                "read 6: wakes in 9900",
                "plan 5 WindmillOne: OpenDoor(7), lets in, checks no more, marks the page, wakes in 9900",
                "said 7: SendSound(7, 4800 bytes), shows Listening, wakes in 2000",
                "journal_talk_started open quick wait 0-0.5",
                "pressed: wakes in 2000",
                r#"said 7: LetGo(7), CloseMicrophone, feels EndedItself, shows Ended, says NoWordsHeard over lit words, writes "Hello", clears the mark"#,
                "journal_talk_ended pressed tap open quick cause service bridges 0 reads_failed 0 seconds 0-10 turns 0 commits 0 code idle"
            ]
        );

        // It waits ten seconds, whatever its check still waits for.
        let waits_for = |awaits: Option<Awaits>| {
            let mut play = Play::new("");
            play.phone.let_in.set(true);
            play.phone.awaits_pages.set(Some(Awaits::Answers));
            play.press();
            play.wait(4_000);
            play.phone.awaits_pages.set(awaits);
            play.wait(100);
            play.story();
            play.wait(5_900);
            play.story()
        };
        assert_eq!(
            waits_for(Some(Awaits::Answers)),
            [
                "woke: CloseMicrophone, feels Refused, checks no more, shows Ended, says Busy",
                "journal_talk_ended pressed tap open quick cause refused bridges 0 reads_failed 0 seconds 0-10 turns 0 commits 0",
                "journal_talk_refused reason busy phase before open quick"
            ]
        );
        assert_eq!(
            waits_for(Some(Awaits::Network)),
            [
                "woke: CloseMicrophone, feels Refused, checks no more, shows Ended, says NeedsConnection",
                "journal_talk_ended pressed tap open quick cause refused bridges 0 reads_failed 0 seconds 0-10 turns 0 commits 0",
                "journal_talk_refused reason offline phase before open quick"
            ]
        );
        assert_eq!(
            waits_for(None),
            [
                "woke: CloseMicrophone, LetGo(1), LetGo(2), feels Refused, checks no more, shows Ended, says NeedsConnection",
                "journal_talk_ended pressed tap open quick cause refused bridges 0 reads_failed 0 seconds 0-10 turns 0 commits 0",
                "journal_talk_refused reason offline phase before open quick"
            ]
        );
    }

    #[test]
    fn a_door_that_stays_shut_is_told_by_what_answered() {
        let asks = || {
            let mut play = Play::new("");
            play.press();
            play.let_in(1, 2);
            play.story();
            play
        };
        let unopened = |status: Option<u16>| {
            let mut play = asks();
            play.phone.now.set(1_500);
            play.hear(TalkHeard::Unopened {
                number: play.door,
                pass: PassNumber::new(1),
                status,
            });
            play.story()
        };

        assert_eq!(
            unopened(None),
            [
                "unopened 3 None: feels Refused, shows Ended, says NeedsConnection, clears the mark",
                "journal_talk_ended pressed tap open slow cause refused bridges 0 reads_failed 0 turns 0 commits 0 code offline",
                "journal_talk_refused reason offline phase during open slow code offline"
            ]
        );
        assert_eq!(
            unopened(Some(400)),
            [
                "unopened 3 Some(400): feels Refused, shows Ended, says NotAvailable, clears the mark, reports invalid_request",
                "journal_talk_ended pressed tap open slow cause refused bridges 0 reads_failed 0 turns 0 commits 0 code invalid_request",
                "journal_talk_refused reason defect phase during open slow code invalid_request"
            ]
        );
        assert_eq!(
            unopened(Some(503)),
            [
                "unopened 3 Some(503): feels Refused, shows Ended, says Busy, clears the mark",
                "api_request_failed method GET route v1 calls operation ai_live failure_kind http duration_ms 500 status 503",
                "journal_talk_ended pressed tap open slow cause refused bridges 0 reads_failed 0 turns 0 commits 0 code busy",
                "journal_talk_refused reason busy phase during open slow code busy"
            ]
        );

        let mut without_pass = asks();
        without_pass.hear(TalkHeard::NoPass {
            number: without_pass.door,
            fault: DoorFault::Lost,
        });
        assert_eq!(
            without_pass.story(),
            [
                "no pass 3: feels Refused, shows Ended, says NeedsConnection, clears the mark",
                "journal_talk_ended pressed tap open slow cause refused bridges 0 reads_failed 0 turns 0 commits 0 code offline",
                "journal_talk_refused reason offline phase during open slow code offline"
            ]
        );

        let mut unanswered = asks();
        unanswered.wait(15_000);
        assert_eq!(
            unanswered.story(),
            [
                "woke: LetGo(3), feels Refused, shows Ended, says Busy, clears the mark",
                "journal_talk_ended pressed tap open slow cause refused bridges 0 reads_failed 0 turns 0 commits 0",
                "journal_talk_refused reason busy phase during open slow"
            ]
        );
    }

    #[test]
    fn a_take_goes_on_over_two_lost_connections_and_its_words_are_asked_for_afterwards() {
        let mut play = Play::listening("Big task");
        for mark in 1..=10 {
            play.speak(mark);
            play.sent();
        }
        for _ in 0..6 {
            play.is_silent();
            play.sent();
        }
        play.story();

        // Somebody who pauses has what they said settled.
        play.is_silent();
        play.sent();
        assert_eq!(
            play.story(),
            [
                "sound 0: SendSound(3, 4800 bytes), wakes in 2000",
                r#"sent 3: SendWord(3, {"type":"commit"}), wakes in 2000"#
            ]
        );

        // The first goes with the phone's own network, and ten seconds of sound are all that is kept for the next.
        play.phone.is_connected.set(false);
        play.loses(3, LineLoss::Closed);
        play.phone.is_connected.set(true);
        play.answers(5, 404, &Play::refused("call_unknown"));
        assert_eq!(
            play.story(),
            [
                "lost 3 Closed: LetGo(3), OpenDoor(4), Read(5), shows Bridging, wakes in 10000",
                "read 5: reports call_unknown, wakes in 10000"
            ]
        );
        for _ in 0..101 {
            play.is_silent();
        }
        play.story();
        play.start();
        assert_eq!(
            play.story(),
            [
                "said 4: SendSound(4, 4800 bytes), shows Listening, reports sound_missing, wakes in 2000"
            ]
        );

        // Nothing is heard any more of a door that was given up.
        play.hear(TalkHeard::Sent(RequestNumber::new(3)));
        play.loses(3, LineLoss::Broken);
        play.hear(TalkHeard::Said {
            number: RequestNumber::new(3),
            text: "",
        });
        play.say(&Play::wire("liveTerminals", "provider_failed"));
        play.start();
        assert_eq!(
            play.story(),
            [
                "sent 3: wakes in 2000",
                "lost 3 Broken: wakes in 2000",
                "said 3: wakes in 2000",
                r#"said 4: LetGo(4), OpenDoor(6), shows Bridging, writes "Big task\n\nHello", wakes in 10000"#,
                "said 6: shows Listening, wakes in 599000"
            ]
        );

        play.phone.has_page.set(false);
        play.speak(1);
        play.phone.has_page.set(true);
        play.hear(TalkHeard::Ended);
        play.loses(6, LineLoss::Unanswered);
        assert_eq!(
            play.story(),
            [
                "sound 1: SendSound(6, 4800 bytes), wakes in 2000",
                "ended: CloseMicrophone, feels PersonEnded, shows Ending, wakes in 2000",
                "lost 6 Unanswered: LetGo(6), Read(7), Read(8), Read(9), shows Recovering, says Added, wakes in 598900",
                "journal_talk_ended pressed tap open slow cause person bridges 2 reads_failed 1 seconds 0-10 bridge_1 offline bridge_2 provider_failed turns 0 commits 1"
            ]
        );

        // Nobody has the first one's words, which was told already. The third one's are gone, and the second's are here.
        play.answers(7, 404, &Play::refused("call_unknown"));
        play.answers(9, 410, &Play::refused("result_gone"));
        play.hear(TalkHeard::RoomOpened);
        play.wait(5_000);
        play.answers(10, 410, &Play::refused("result_gone"));
        play.answers(8, 200, &Play::wire("liveTerminals", "completed"));
        assert_eq!(
            play.story(),
            [
                "read 7: wakes in 599900",
                "read 9: wakes in 5000",
                "room opened: wakes in 5000",
                "woke: Read(10), wakes in 594900",
                "read 10: reports result_gone, wakes in 594900",
                "read 8: shows Recovered, clears the mark",
                "journal_talk_recovered cause recovered sessions 3 answered 1 gone 2 written 1"
            ]
        );

        play.press();
        play.let_in(11, 12);
        play.start();
        play.hear(TalkHeard::Ended);
        play.say(&Play::wire("liveTerminals", "completed"));
        assert_eq!(
            play.story(),
            [
                "pressed: OpenMicrophone, ReadPlan(11), Read(12), forgets the pass, feels MicrophoneOpened, checks, shows Connecting, says nothing, wakes in 10000",
                "read 12: wakes in 10000",
                "plan 11 WindmillOne: OpenDoor(13), lets in, checks no more, marks the page, wakes in 10000",
                "said 13: shows Listening, wakes in 600000",
                "journal_talk_started open quick wait 0-0.5",
                r#"ended: CloseMicrophone, SendWord(13, {"type":"end"}), feels PersonEnded, shows Ending, wakes in 2000"#,
                r#"said 13: LetGo(13), shows Ended, says Added, writes "Big task\n\nHello\n\nHello", clears the mark"#,
                "journal_talk_ended pressed tap open quick cause person bridges 0 reads_failed 0 seconds 0-10 turns 0 commits 0"
            ]
        );
    }

    #[test]
    fn each_end_that_the_phone_brings_is_told_and_felt_as_what_it_was() {
        let ended_by = |heard: TalkHeard<'_>| {
            let mut play = Play::new("");
            play.press();
            play.let_in(1, 2);
            play.story();
            play.phone.now.set(1_500);
            play.start();
            play.phone.now.set(11_000);

            // The microphone may say that it stopped once more, after its take has closed it.
            play.hear(heard);
            play.hear(TalkHeard::MicrophoneStopped(MicrophoneStop::Taken));
            play.say(&Play::wire("liveTerminals", "completed"));
            play.story()
        };

        assert_eq!(
            ended_by(TalkHeard::LeftFront),
            [
                "said 3: OpenMicrophone, feels MicrophoneOpened, shows Listening, wakes in 599500",
                "journal_talk_started open slow wait 0-0.5",
                r#"left: CloseMicrophone, SendWord(3, {"type":"end"}), shows Ending, wakes in 2000"#,
                "microphone Taken: wakes in 2000",
                r#"said 3: LetGo(3), shows Ended, says LeftWindmill over lit words, writes "Hello", clears the mark"#,
                "journal_talk_ended pressed tap open slow cause background bridges 0 reads_failed 0 seconds 0-10 turns 0 commits 0"
            ]
        );
        let failed = TalkHeard::MicrophoneStopped(MicrophoneStop::Failed);
        assert_eq!(
            ended_by(failed),
            [
                "said 3: OpenMicrophone, feels MicrophoneOpened, shows Listening, wakes in 599500",
                "journal_talk_started open slow wait 0-0.5",
                r#"microphone Failed: CloseMicrophone, SendWord(3, {"type":"end"}), shows Ending, wakes in 2000"#,
                "microphone Taken: wakes in 2000",
                r#"said 3: LetGo(3), feels EndedItself, shows Ended, says MicrophoneLost over lit words, writes "Hello", clears the mark"#,
                "journal_talk_ended pressed tap open slow cause capture bridges 0 reads_failed 0 seconds 0-10 turns 0 commits 0"
            ]
        );

        let mut unplugged = Play::listening("");
        unplugged.story();
        unplugged.hear(TalkHeard::MicrophoneStopped(MicrophoneStop::Gone));
        unplugged.say(&Play::wire("liveTerminals", "completed"));
        assert_eq!(
            unplugged.story(),
            [
                r#"microphone Gone: CloseMicrophone, SendWord(3, {"type":"end"}), shows Ending, wakes in 2000"#,
                r#"said 3: LetGo(3), feels EndedItself, shows Ended, says MicrophoneGone over lit words, writes "Hello", clears the mark"#,
                "journal_talk_ended pressed tap open slow cause microphone bridges 0 reads_failed 0 seconds 0-10 turns 0 commits 0 microphone gone"
            ]
        );
    }

    #[test]
    fn a_take_that_used_the_plan_up_says_until_when_and_the_next_press_waits_for_its_check() {
        let until = r#""budgetResetsAt":1801440000000"#;
        let used_up = Play::wire("liveTerminals", "subject_exhausted");
        let used_up = used_up.replace(r#""budgetResetsAt":null"#, until);
        let mut play = Play::listening("");
        play.story();
        play.say(&used_up);
        play.press();
        play.hear(TalkHeard::Ended);
        assert_eq!(
            play.story(),
            [
                r#"said 3: LetGo(3), CloseMicrophone, shuts out, feels EndedItself, shows Ended, says AllowanceUsed { returns_at: Some(1801440000000) } over lit words, writes "Hello", clears the mark"#,
                "journal_talk_ended pressed tap open slow cause service bridges 0 reads_failed 0 seconds 0-10 turns 0 commits 0 code subject_exhausted",
                "pressed: ReadPlan(4), Read(5), forgets the pass, feels Pressed, checks, says nothing, wakes in 10000",
                "ended: LetGo(4), LetGo(5), feels PersonEnded, checks no more",
                "journal_talk_cancelled step checking"
            ]
        );

        // What an earlier press or take was told is not said of the next one, whose service does not say until when.
        play.phone.is_connected.set(false);
        play.press();
        play.phone.is_connected.set(true);
        play.press();
        play.let_in(6, 7);
        play.start();
        play.story();
        let used_up = Play::wire("liveTerminals", "null_charged");
        play.say(&used_up.replace("provider_failed", "subject_exhausted"));
        assert_eq!(
            play.story(),
            [
                r#"said 8: LetGo(8), CloseMicrophone, shuts out, feels EndedItself, shows Ended, says AllowanceUsed { returns_at: None } over lit words, writes "Hello\n\nHello", clears the mark"#,
                "journal_talk_ended pressed tap open slow cause service bridges 0 reads_failed 0 seconds 0-10 turns 0 commits 0 code subject_exhausted"
            ]
        );
    }

    #[test]
    fn a_take_of_an_earlier_process_waits_for_its_words_until_nobody_has_them() {
        let mut cut_off = Play::listening("Big task");
        cut_off.speak(1);
        cut_off.phone.let_in.set(false);
        let mut play = Play::new("");
        play.phone = cut_off.phone;

        // Not beside a press, and once the press is over from its beginning on.
        play.press();
        play.hear(TalkHeard::RoomOpened);
        play.hear(TalkHeard::Ended);
        play.hear(TalkHeard::RoomOpened);
        assert_eq!(
            play.story(),
            [
                "pressed: ReadPlan(1), Read(2), forgets the pass, feels Pressed, checks, wakes in 10000",
                "room opened: wakes in 10000",
                "ended: LetGo(1), LetGo(2), feels PersonEnded, checks no more",
                "journal_talk_cancelled step checking",
                "room opened: Read(3), shows Recovering, wakes in 599900"
            ]
        );

        // A pass that has expired is renewed once at each asking.
        play.hear(TalkHeard::NoPass {
            number: RequestNumber::new(3),
            fault: DoorFault::Lost,
        });
        play.wait(5_000);
        play.answers(4, 401, &Play::refused("pass_expired"));
        play.answers(5, 401, &Play::refused("pass_expired"));
        play.wait(5_000);
        assert_eq!(
            play.story(),
            [
                "no pass 3: wakes in 5000",
                "woke: Read(4), wakes in 594900",
                "read 4: Read(5) not under 4, wakes in 594900",
                "read 5: reports pass_expired, wakes in 5000",
                "woke: Read(6), wakes in 589900"
            ]
        );

        // Words whose page cannot be read are written nowhere.
        play.phone.has_page.set(false);
        play.answers(6, 200, &Play::wire("liveTerminals", "completed"));
        play.phone.has_page.set(true);
        play.wait(5_000);
        play.answers(7, 404, &Play::refused("call_unknown"));
        assert_eq!(
            play.story(),
            [
                "read 6: wakes in 5000",
                "woke: Read(7), wakes in 584900",
                "read 7: shows Recovered, clears the mark",
                "journal_talk_recovered cause recovered sessions 1 answered 0 gone 1 written 0"
            ]
        );

        // Why a later one waits is told no more.
        play.press();
        play.let_in(8, 9);
        play.start();
        play.stop(Way::Panic);
        play.story();
        play.phone.awaits_pages.set(Some(Awaits::Answers));
        play.hear(TalkHeard::RoomOpened);
        assert_eq!(play.story(), ["room opened: "]);
    }

    #[test]
    fn words_that_are_gone_are_told_though_a_press_came_to_nothing_meanwhile() {
        let mut play = Play::listening("Big task");
        play.hear(TalkHeard::Ended);
        play.wait(15_000);
        play.answers(4, 410, &Play::refused("result_gone"));
        play.story();

        play.press();
        play.hear(TalkHeard::Ended);
        play.wait(5_000);
        play.answers(7, 410, &Play::refused("result_gone"));
        assert_eq!(
            play.story(),
            [
                "pressed: OpenMicrophone, ReadPlan(5), Read(6), forgets the pass, feels MicrophoneOpened, checks, shows Connecting, wakes in 5000",
                "ended: CloseMicrophone, LetGo(5), LetGo(6), feels PersonEnded, checks no more, shows Recovering, wakes in 5000",
                "journal_talk_ended pressed tap open quick cause person bridges 0 reads_failed 0 seconds 0-10 turns 0 commits 0",
                "woke: Read(7), wakes in 580000",
                "read 7: shows Recovered, clears the mark, reports result_gone",
                "journal_talk_recovered cause recovered sessions 1 answered 0 gone 1 written 0"
            ]
        );
    }

    #[test]
    fn whoever_leaves_before_they_were_heard_leaves_no_mark_and_their_recovery_is_told() {
        let mut play = Play::new("Big task");
        play.press();
        play.let_in(1, 2);
        play.story();
        play.stop(Way::Seat);
        assert!(!play.phone.has_mark());
        assert_eq!(
            play.story(),
            [
                "woke: LetGoOfAll",
                "journal_talk_ended pressed tap open slow cause seat bridges 0 reads_failed 0"
            ]
        );

        play.press();
        play.let_in(4, 5);
        play.start();
        play.stop(Way::Panic);
        play.hear(TalkHeard::RoomOpened);
        play.story();
        play.stop(Way::Seat);
        assert!(play.phone.has_mark());
        assert_eq!(
            play.story(),
            [
                "woke: LetGoOfAll",
                "journal_talk_recovered cause seat sessions 1 answered 0 gone 0 written 0"
            ]
        );
    }
}
