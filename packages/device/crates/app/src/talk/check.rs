use device_ai::passes::PassNumber;
use device_ai::refusals::CallRefusal;
use device_ai::wire::allowance::Allowance;
use device_ai::wire::whole_answer::AnswerFault;
use device_journal::talk::take::Take;
use device_kit::syncing::awaits::Awaits;
use sync_core::id::AccountId;

use crate::talk::answers::{AllowanceAnswer, CheckAnswers, CheckRefusal, PlanAnswer};
use crate::talk::errands::Errands;
use crate::talk::orders::{RequestNumber, TalkOrder};
use crate::talk::phone::TalkPhone;
use crate::talk::refusal::TalkRefusal;

// The two reads a press waits for.
#[derive(Clone, Copy, Debug)]
struct CheckReads {
    plan: RequestNumber,
    allowance: RequestNumber,
    // One that waits longer takes what has come.
    until: u64,
    plan_answer: Option<PlanAnswer>,
    allowance_answer: Option<AllowanceAnswer>,
    // The service let the pass of the first try expire.
    has_new_pass: bool,
}

impl CheckReads {
    const LONGEST: u64 = 10_000;

    // None while an answer may still come.
    fn answers(&self, now: u64) -> Option<CheckAnswers> {
        let is_whole = self.plan_answer.is_some() && self.allowance_answer.is_some();
        let lost = AllowanceAnswer::Failed(AnswerFault::Lost);

        (is_whole || now >= self.until).then(|| CheckAnswers {
            plan: self.plan_answer.unwrap_or(PlanAnswer::NoAnswer),
            allowance: self.allowance_answer.unwrap_or(lost),
        })
    }
}

#[derive(Clone, Copy, Debug)]
enum CheckStage {
    // The take follows today's page, so the page is all here first.
    AwaitsJournal,
    Reads(CheckReads),
    AsksMicrophone,
}

// How a check stands after it went on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckTold {
    Waits,
    Passed,
    Refused(CheckRefusal),
}

// A press that is looked into: whether this person may talk now, and the microphone asked for last, once nothing else stands in the way.
#[derive(Debug)]
pub struct TalkCheck {
    account: AccountId,
    // By the clock that counts sleep.
    pressed_at: u64,
    is_microphone_allowed: bool,
    stage: CheckStage,
}

impl TalkCheck {
    // How long it waits before it looks at the journal again.
    const LOOK: u64 = 100;

    pub fn new(account: AccountId, pressed_at: u64, is_microphone_allowed: bool) -> TalkCheck {
        TalkCheck {
            account,
            pressed_at,
            is_microphone_allowed,
            stage: CheckStage::AwaitsJournal,
        }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn awaits_journal(&self) -> bool {
        matches!(self.stage, CheckStage::AwaitsJournal)
    }

    pub fn wakes_at(&self, now: u64) -> Option<u64> {
        match self.stage {
            CheckStage::AwaitsJournal => Some(now + TalkCheck::LOOK),
            CheckStage::Reads(reads) => Some(reads.until),
            CheckStage::AsksMicrophone => None,
        }
    }

    // As far as it goes now.
    pub fn go_on(&mut self, errands: &mut Errands, phone: &dyn TalkPhone) -> CheckTold {
        if !self.is_served(phone) {
            return CheckTold::Refused(CheckRefusal::new(TalkRefusal::SignedOut));
        }

        let now = phone.now().mono();
        match self.stage {
            CheckStage::AwaitsJournal => self.await_journal(now, errands, phone),
            CheckStage::Reads(reads) => match reads.answers(now) {
                Some(answers) => self.judge(answers, errands, phone),
                None => CheckTold::Waits,
            },
            CheckStage::AsksMicrophone => CheckTold::Waits,
        }
    }

    fn is_served(&self, phone: &dyn TalkPhone) -> bool {
        phone.signed_in().served_account() == Some(&self.account)
    }

    fn await_journal(
        &mut self,
        now: u64,
        errands: &mut Errands,
        phone: &dyn TalkPhone,
    ) -> CheckTold {
        let Some(awaits) = phone.awaits_pages() else {
            self.stage = CheckStage::Reads(CheckReads {
                plan: errands.read_plan(&self.account),
                allowance: errands.read(&self.account, Allowance::PATH, None),
                until: now + CheckReads::LONGEST,
                plan_answer: None,
                allowance_answer: None,
                has_new_pass: false,
            });
            return CheckTold::Waits;
        };

        // It says what keeps the pages, and never that the network is gone where the service answered.
        let is_too_late = now >= self.pressed_at + Take::OPEN_WAIT.unsigned_abs();
        let why = match awaits {
            Awaits::SignIn => TalkRefusal::SignedOut,
            Awaits::Update => TalkRefusal::UpdateRequired,
            Awaits::Answers | Awaits::Network if !phone.is_connected() => TalkRefusal::Offline,
            Awaits::Answers | Awaits::Network if !is_too_late => return CheckTold::Waits,
            Awaits::Answers => TalkRefusal::Busy,
            Awaits::Network => TalkRefusal::Offline,
        };
        CheckTold::Refused(CheckRefusal::new(why))
    }

    fn judge(
        &mut self,
        answers: CheckAnswers,
        errands: &mut Errands,
        phone: &dyn TalkPhone,
    ) -> CheckTold {
        phone.keep_let_in(&self.account, answers.lets_in());

        let is_turned_on = phone.is_turned_on(&self.account);
        if let Some(refusal) = answers.refusal(phone.is_connected(), is_turned_on) {
            return CheckTold::Refused(refusal);
        }
        if self.is_microphone_allowed {
            return CheckTold::Passed;
        }

        errands.order(TalkOrder::AskMicrophone);
        self.stage = CheckStage::AsksMicrophone;
        CheckTold::Waits
    }

    // Nothing, where nobody was asked.
    pub fn hear_permission(&self, is_allowed: bool, phone: &dyn TalkPhone) -> CheckTold {
        match self.stage {
            CheckStage::AwaitsJournal | CheckStage::Reads(_) => CheckTold::Waits,
            CheckStage::AsksMicrophone if !self.is_served(phone) => {
                CheckTold::Refused(CheckRefusal::new(TalkRefusal::SignedOut))
            }
            CheckStage::AsksMicrophone if is_allowed => CheckTold::Passed,
            CheckStage::AsksMicrophone => {
                CheckTold::Refused(CheckRefusal::new(TalkRefusal::Microphone))
            }
        }
    }

    pub fn hear_plan(&mut self, number: RequestNumber, answer: PlanAnswer) {
        if let CheckStage::Reads(reads) = &mut self.stage
            && reads.plan == number
        {
            reads.plan_answer = Some(answer);
        }
    }

    pub fn awaits_allowance(&self, number: RequestNumber) -> bool {
        match self.stage {
            CheckStage::Reads(reads) => reads.allowance == number,
            CheckStage::AwaitsJournal | CheckStage::AsksMicrophone => false,
        }
    }

    // The one it awaits. A pass that has expired is renewed once.
    pub fn hear_allowance(
        &mut self,
        answer: AllowanceAnswer,
        pass: Option<PassNumber>,
        errands: &mut Errands,
    ) {
        let CheckStage::Reads(reads) = &mut self.stage else {
            return;
        };

        let expired = AllowanceAnswer::Failed(AnswerFault::Refused(CallRefusal::PassExpired));
        if answer == expired && !reads.has_new_pass {
            reads.has_new_pass = true;
            reads.allowance = errands.read(&self.account, Allowance::PATH, pass);
            return;
        }
        reads.allowance_answer = Some(answer);
    }

    // Nobody waits any more for what it asked for.
    pub fn let_go(self, errands: &mut Errands) {
        let CheckStage::Reads(reads) = self.stage else {
            return;
        };

        if reads.plan_answer.is_none() {
            errands.let_go(reads.plan);
        }
        if reads.allowance_answer.is_none() {
            errands.let_go(reads.allowance);
        }
    }
}
