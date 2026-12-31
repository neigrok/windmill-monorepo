# Talk in the Android app: what lived or was never tried in the trials 52794116646 and 52815792106.
from mistakes import Cargo, Gradle, Mistake

DESK = 'packages/device/crates/app/src/talk/desk.rs'
CHECK = 'packages/device/crates/app/src/talk/check.rs'
ANSWERS = 'packages/device/crates/app/src/talk/answers.rs'
ANSWER = 'packages/device/crates/app/src/talk/answer.rs'
FIGURES = 'packages/device/crates/app/src/talk/figures.rs'
REFUSAL = 'packages/device/crates/app/src/talk/refusal.rs'
HANDS = 'apps/android/app/src/main/kotlin/works/windmill/app/talk/JournalTalk.kt'
KEEPER = 'apps/android/app/src/main/kotlin/works/windmill/app/talk/TalkKeeper.kt'
OFFER = 'apps/android/app/src/main/kotlin/works/windmill/app/account/SignInKeeper.kt'
WHOLE_APP = 'apps/android/app/src/main/kotlin/works/windmill/app/WindmillApplication.kt'
PAGE = 'apps/android/journal/src/main/kotlin/works/windmill/journal/JournalPage.kt'
KEY = 'apps/android/journal/src/main/kotlin/works/windmill/journal/talk/TalkKey.kt'
SAYS = 'apps/android/journal/src/main/kotlin/works/windmill/journal/talk/TalkAnswers.kt'
SHOWN = 'apps/android/journal/src/main/kotlin/works/windmill/journal/talk/TalkLine.kt'
FINGER = 'apps/android/journal/src/main/kotlin/works/windmill/journal/talk/TalkFinger.kt'
LOCK = 'apps/android/journal/src/main/kotlin/works/windmill/journal/talk/TalkLock.kt'
FOOT = 'apps/android/journal/src/main/kotlin/works/windmill/journal/talk/TalkFoot.kt'
TALK = 'apps/android/journal/src/main/kotlin/works/windmill/journal/talk/Talk.kt'

APP = Cargo("-p device_app --lib", "packages/device")
TALKING = Cargo("-p device_testing --test syncing", "packages/device").only("talking::")
SCREENS = Gradle(":app:testProbeUnitTest", minutes=3)
JOURNAL = Gradle(":journal:testDebugUnitTest", minutes=2)

MISTAKES = []

MISTAKES += [
    Mistake(name, changes, APP.only("talk::"), (APP, TALKING))
    for name, changes in [
        ('a press during a check begins again', ((DESK, 'if self.check.is_some() || self.is_running() {\n            return;\n        }\n\n        let now', 'if self.is_running() {\n            return;\n        }\n\n        let now'),)),
        ('a press during a take', ((DESK, 'if self.check.is_some() || self.is_running() {\n            return;\n        }\n\n        let now', 'if self.check.is_some() {\n            return;\n        }\n\n        let now'),)),
        ('the last refusal hides the next end', ((DESK, '        self.refusal = None;\n        self.stop = None;', '        self.stop = None;'),)),
        ('the last stop is told again', ((DESK, '        self.refusal = None;\n        self.stop = None;', '        self.refusal = None;'),)),
        ('the last answer stands over a press', ((DESK, '        self.stop = None;\n        self.shown.answer = None;', '        self.stop = None;'),)),
        ('an old pass at a press', ((DESK, '        phone.forget_pass();\n', ''),)),
        ('a press without a connection asks', ((DESK, '        if !phone.is_connected() {\n            return self.refuse(', '        if !phone.is_connected() && !is_microphone_allowed {\n            return self.refuse('),)),
        ("quick without the microphone's right", ((DESK, 'is_microphone_allowed && phone.is_turned_on(&account)', 'phone.is_turned_on(&account)'),)),
        ('quick though Talk is off', ((DESK, 'is_microphone_allowed && phone.is_turned_on(&account) && phone', 'is_microphone_allowed && phone'),)),
        ('a quick press is felt as a slow one', ((DESK, '        if !opens_quick {\n            self.feel', '        if !opens_quick || is_microphone_allowed {\n            self.feel'),)),
        ('a question is felt as a refusal', ((DESK, '(!refused.is_question()).then_some(TalkFeel::Refused)', 'Some(TalkFeel::Refused)'),)),
        ('a second Stop is felt', ((DESK, '        if self.shown.phase == Some(TalkPhase::Take(TakePhase::Ending)) {\n            return;\n        }\n', ''),)),
        ('a press ended while it is looked into goes on', ((DESK, '            self.feel = Some(TalkFeel::PersonEnded);\n            self.drop_check();\n', '            self.feel = Some(TalkFeel::PersonEnded);\n'),)),
        ('a cancelled press is not counted', ((DESK, '            self.figures.cancel();\n', ''),)),
        ('INV-3: a press outlives the front', ((DESK, '    fn leave_front(&mut self, phone: &dyn TalkPhone) {\n        self.drop_check();\n', '    fn leave_front(&mut self, phone: &dyn TalkPhone) {\n'),)),
        ('INV-3: a door is not let go of at the end', ((DESK, '        self.sound.let_go();\n        self.close_door();\n', '        self.sound.let_go();\n'),)),
        ('INV-3: any door may stand', ((DESK, 'if self.door.as_ref().is_some_and(|door| door.call() == call) {', 'if self.door.as_ref().is_some_and(|door| door.call() != call) {'),)),
        ('a lost microphone is a taken one', ((DESK, 'MicrophoneStop::Failed => TakeInput::CaptureFailed', 'MicrophoneStop::Failed => TakeInput::MicrophoneTaken'),)),
        ('why the microphone stopped is forgotten', ((DESK, '        self.stop = Some(stop);\n', ''),)),
        ('the higher byte first', ((DESK, 'map(i16::from_le_bytes)', 'map(i16::from_be_bytes)'),)),
        ('the level does not move', ((DESK, '            listening.hear(energy);\n', '            let _ = &listening;\n'),)),
        ('a pass that never came is a defect', ((DESK, 'DoorFault::Lost => LiveCode::Offline', 'DoorFault::Lost => LiveCode::Unreadable'),)),
        ('words without a pass are asked for no more', ((DESK, '            return self.hear_result(words.call, LiveResult::Unread, phone);', '            return self.hear_result(words.call, LiveResult::Unknown, phone);'),)),
        ("renewed once: a result's pass for ever", ((DESK, 'Err(AnswerFault::Refused(CallRefusal::PassExpired)) if !words.has_new_pass =>', 'Err(AnswerFault::Refused(CallRefusal::PassExpired)) =>'),)),
        ("renewed once: a result's pass never", ((DESK, 'Err(AnswerFault::Refused(CallRefusal::PassExpired)) if !words.has_new_pass =>', 'Err(AnswerFault::Refused(CallRefusal::PassExpired)) if words.has_new_pass =>'),)),
        ("renewed once: a result's second pass is a first one", ((DESK, 'has_new_pass: expired.is_some(),', 'has_new_pass: false,'),)),
        ('renewed once: the expired pass is not named for a result', ((DESK, 'return self.read_words(words.call, Some(pass));', 'return self.read_words(words.call, None);'),)),
        ('renewed once: the expired pass is not named for a door', ((DESK, 'self.errands.open_door(account, door.call(), Some(pass))', 'self.errands.open_door(account, door.call(), Some(pass).filter(|_| false))'),)),
        ('renewed once: the expired pass is not named for an allowance', ((CHECK, 'errands.read(&self.account, Allowance::PATH, pass)', 'errands.read(&self.account, Allowance::PATH, pass.filter(|_| false))'),)),
        ('an unread result is not reported', ((DESK, '                    phone.report(TalkDesk::RECOVERING, code);\n                }\n                LiveResult::Unread', '                    let _ = code;\n                }\n                LiveResult::Unread'),)),
        ('words gone once are a defect', ((DESK, 'LiveResult::Gone if self.gone_once.contains(&call) => Some', 'LiveResult::Gone if !self.gone_once.contains(&call) => Some'),)),
        ('words gone twice are no defect', ((DESK, '                self.gone_once.push(call.clone());\n', ''),)),
        ('an unknown call that never listened is reported', ((DESK, '            if self.started.contains(&call) {\n', '            if self.started.contains(&call) || self.started.is_empty() {\n'),)),
        ('a missing result is reported twice', ((DESK, '                self.started.retain(|started| *started != call);\n', ''),)),
        ('missing words are not counted', ((DESK, '                self.figures.miss_words();\n', ''),)),
        ('a full service is a defect', ((DESK, 'Some(429 | 500..=599) => LiveCode::Refused(CallRefusal::Busy)', 'Some(429) => LiveCode::Refused(CallRefusal::Busy)'),)),
        ('a door that ended is held open', ((DESK, '        if is_over {\n            self.close_door();\n        }\n', '        let _ = is_over;\n'),)),
    ]
]

MISTAKES += [
    Mistake(name, changes, APP.only("talk::"), (APP, TALKING))
    for name, changes in [
        ('another door is heard', ((DESK, 'let Some(door) = self.door.as_mut().filter(|door| door.number() == number) else {', 'let Some(door) = self.door.as_mut() else {'),)),
        ("another door's sending lets a sound go", ((DESK, 'if let Some(door) = self.door.as_mut().filter(|door| door.number() == number) {', 'if let Some(door) = self.door.as_mut() {'),)),
        ("another door's loss", ((DESK, '                if self.door.as_ref().is_some_and(|door| door.number() == number) {\n                    self.lose_door', '                if self.door.is_some() {\n                    self.lose_door'),)),
        ('an allowance is forgotten', ((DESK, 'door.reader.allowance().or(self.allowance)', 'self.allowance'),)),
        ('why a bridge was needed is forgotten', ((DESK, 'self.bridged_by = Some(code.code())', 'drop(code.code())'),)),
        ("the phone's network is not told apart", ((DESK, 'false => self.give_up_door("offline", phone)', 'false => self.give_up_door(cause, phone)'),)),
        ("a new day keeps yesterday's answer", ((DESK, '.is_some_and(|day| day != today);', '.is_some_and(|day| day == today);'),)),
        ('a new day drops the word that the last one ended', ((DESK, 'if has_changed && !self.shown.answer.is_some_and(TalkAnswer::says_day_ended) {', 'if has_changed {'),)),
        ('a recovery beside a check', ((DESK, 'if self.check.is_some() || self.is_running() || self.is_recovering() {\n            return;', 'if self.is_running() || self.is_recovering() {\n            return;'),)),
        ('a recovery begun twice', ((DESK, 'if self.check.is_some() || self.is_running() || self.is_recovering() {\n            return;', 'if self.check.is_some() || self.is_running() {\n            return;'),)),
        ('an Undo outlives its day', ((DESK, ' || self.takes.offers_undo() {', ' {'),)),
        ('an unread page is not counted', ((DESK, '            self.figures.miss_page();\n', ''),)),
        ('words are taken though their page was not read', ((DESK, '            true => TalkDesk::without_page(input),', '            true => input,'),)),
        ('a take keeps the doors of the one before', ((DESK, '            self.started.clear();\n', ''),)),
        ('a take keeps what was gone in the one before', ((DESK, '            self.gone_once.clear();\n', ''),)),
        ('a take keeps the allowance of the one before', ((DESK, '            self.allowance = None;\n', ''),)),
        ('a take keeps why the last door fell', ((DESK, '            self.bridged_by = None;\n', ''),)),
        ('missing sound is not reported', ((DESK, '                        phone.report(TalkDesk::SENDING, "sound_missing");\n', ''),)),
        ('a pause is sent as the end', ((DESK, 'SentFrame::Commit => door.send_word(LiveReader::COMMIT)', 'SentFrame::Commit => door.send_word(LiveReader::END)'),)),
        ('an open microphone is not felt', ((DESK, '                    self.feel = Some(TalkFeel::MicrophoneOpened);\n', ''),)),
        ('a closed microphone is shown', ((DESK, '                    self.shown.listening = None;\n', ''),)),
        ('a new door leaves the old one open', ((DESK, '                TakeOrder::OpenDoor(call) => {\n                    self.close_door();\n', '                TakeOrder::OpenDoor(call) => {\n'),)),
        ('a take that ended keeps its sound', ((DESK, '        self.sound.let_go();\n', ''),)),
        ('a cut-off take is not recovered at once', ((DESK, '            self.recover(&page, phone);\n        }\n    }', '            let _ = page;\n        }\n    }'),)),
        ("why it ended is told over the check's word", ((DESK, '        if self.refusal.is_some() {\n            return;\n        }\n', ''),)),
        ('a check that never saw the journal is busy', ((DESK, 'None if awaits_journal => TalkRefusal::Offline', 'None if awaits_journal => TalkRefusal::Busy'),)),
        ('a service that never answered is a defect', ((DESK, '                None => TalkRefusal::Busy,\n            };', '                None => TalkRefusal::Defect,\n            };'),)),
        ('a refusal in a take is one before it', ((DESK, 'let phase = if take.has_sessions() {', 'let phase = if !take.has_sessions() {'),)),
        ('an unpaid take lets in the next', ((DESK, '            && told.is_some_and(TalkRefusal::is_unpaid)\n', '            && told.is_some_and(TalkRefusal::is_unpaid)\n            && self.bridged_by == Some("nothing")\n'),)),
        ('any end shuts the next out', ((DESK, '            && told.is_some_and(TalkRefusal::is_unpaid)\n', '            && told.is_none_or(TalkRefusal::is_unpaid)\n'),)),
        ('whoever leaves loses what they said', ((DESK, '                self.save(&step, &page, false, phone);\n', '                let _ = step;\n'),)),
        ('a recovery that a seat ended is not told', ((DESK, '            self.figures.end_recovery_with_seat(answered);\n', '            let _ = answered;\n'),)),
        ("a check's time wakes nobody", ((DESK, '[check, door, self.wakes_at]', '[None::<u64>.and(check), door, self.wakes_at]'),)),
        ('a felt touch is felt again', ((DESK, 'feel: self.feel.take(),', 'feel: self.feel,'),)),
    ]
]

MISTAKES += [
    Mistake(name, changes, APP.only("talk::"), (APP, TALKING))
    for name, changes in [
        ('one answer is enough', ((CHECK, 'self.plan_answer.is_some() && self.allowance_answer.is_some()', 'self.plan_answer.is_some() || self.allowance_answer.is_some()'),)),
        ('a check waits for ever', ((CHECK, '(is_whole || now >= self.until)', '(is_whole || now > self.until + 600_000)'),)),
        ('a check waits for longer', ((CHECK, 'LONGEST: u64 = 10_000', 'LONGEST: u64 = 12_000'),)),
        ('a plan that never came is a broken one', ((CHECK, 'self.plan_answer.unwrap_or(PlanAnswer::NoAnswer)', 'self.plan_answer.unwrap_or(PlanAnswer::Broken)'),)),
        ('a journal looked at less often', ((CHECK, 'LOOK: u64 = 100', 'LOOK: u64 = 200'),)),
        ('a check does not wake for its reads', ((CHECK, 'CheckStage::Reads(reads) => Some(reads.until)', 'CheckStage::Reads(reads) => Some(reads.until).filter(|_| false)'),)),
        ('a check goes on for somebody else', ((CHECK, '        if !self.is_served(phone) {\n            return', '        if !self.is_served(phone) && self.awaits_journal() {\n            return'),)),
        ('a page that is not all here is written on', ((CHECK, '        let Some(awaits) = phone.awaits_pages() else {\n', '        let Some(awaits) = phone.awaits_pages().filter(|_| !phone.is_connected()) else {\n'),)),
        ('the journal is waited for without a connection', ((CHECK, 'Awaits::Answers | Awaits::Network if !phone.is_connected() => TalkRefusal::Offline,\n            Awaits::Answers', 'Awaits::Answers | Awaits::Network if !phone.is_connected() => return CheckTold::Waits,\n            Awaits::Answers'),)),
        ('the journal is waited for for ever', ((CHECK, 'Awaits::Answers | Awaits::Network if !is_too_late =>', 'Awaits::Answers | Awaits::Network if !is_too_late || now > 0 =>'),)),
        ('nobody is let in next time', ((CHECK, '        phone.keep_let_in(&self.account, answers.lets_in());\n', ''),)),
        ('the order: the microphone is asked for though it is allowed', ((CHECK, '        if self.is_microphone_allowed {\n            return CheckTold::Passed;\n        }\n', ''),)),
        ('the order: the microphone is never asked for', ((CHECK, '        if self.is_microphone_allowed {\n', '        if self.is_microphone_allowed || self.pressed_at > 0 {\n'),)),
        ('the order: the microphone is asked for before the reads', ((CHECK, '        let is_too_late = now', '        errands.order(TalkOrder::AskMicrophone);\n        let is_too_late = now'),)),
        ('the order: the microphone is asked for before a refusal', ((CHECK, '        let is_turned_on = phone.is_turned_on(&self.account);\n', '        let is_turned_on = phone.is_turned_on(&self.account);\n        errands.order(TalkOrder::AskMicrophone);\n'),)),
        ('the order: Talk need not be on', ((CHECK, 'answers.refusal(phone.is_connected(), is_turned_on)', 'answers.refusal(phone.is_connected(), is_turned_on || !is_turned_on)'),)),
        ("somebody else's yes to the microphone", ((CHECK, 'CheckStage::AsksMicrophone if !self.is_served(phone) =>', 'CheckStage::AsksMicrophone if !self.is_served(phone) && !is_allowed =>'),)),
        ('a no to the microphone passes', ((CHECK, 'CheckStage::AsksMicrophone if is_allowed =>', 'CheckStage::AsksMicrophone if is_allowed || self.pressed_at > 0 =>'),)),
        ('a yes that nobody asked for passes', ((CHECK, 'CheckStage::AwaitsJournal | CheckStage::Reads(_) => CheckTold::Waits,\n            CheckStage::AsksMicrophone if !', 'CheckStage::AwaitsJournal | CheckStage::Reads(_) => CheckTold::Passed,\n            CheckStage::AsksMicrophone if !'),)),
        ('any plan is heard', ((CHECK, '            && reads.plan == number\n', '            && number != RequestNumber::default()\n'),)),
        ('any allowance is heard', ((CHECK, 'CheckStage::Reads(reads) => reads.allowance == number', 'CheckStage::Reads(reads) => reads.plan != number'),)),
        ('a plan that came is let go of', ((CHECK, '        if reads.plan_answer.is_none() {\n', '        if reads.plan_answer.is_some() {\n'),)),
        ('an allowance that waits is not let go of', ((CHECK, '        if reads.allowance_answer.is_none() {\n', '        if reads.allowance_answer.is_some() {\n'),)),
        ('let in without speech', ((ANSWERS, 'self.plan == PlanAnswer::WindmillOne && self.allowance.pays_for_speech() && !is_unpaid', 'self.plan == PlanAnswer::WindmillOne && !is_unpaid'),)),
        ('let in without a plan', ((ANSWERS, 'self.plan == PlanAnswer::WindmillOne && self.allowance.pays_for_speech() && !is_unpaid', 'self.allowance.pays_for_speech() && !is_unpaid'),)),
        ('let in with nothing left', ((ANSWERS, 'self.plan == PlanAnswer::WindmillOne && self.allowance.pays_for_speech() && !is_unpaid', 'self.plan == PlanAnswer::WindmillOne && self.allowance.pays_for_speech()'),)),
        ('the order: a lost plan is no lost connection', ((ANSWERS, 'if !is_connected || self.plan == PlanAnswer::NoAnswer {', 'if !is_connected {'),)),
        ('the order: a phone without a connection hears a refusal', ((ANSWERS, 'if !is_connected || self.plan == PlanAnswer::NoAnswer {', 'if self.plan == PlanAnswer::NoAnswer {'),)),
        ('the order: an old app is asked to sign in', ((ANSWERS, '        if at_pass_door == Some(TalkRefusal::UpdateRequired) {\n            return unread;\n        }\n', ''),)),
        ("the order: a plan's ended session is no reason", ((ANSWERS, '        if self.plan == PlanAnswer::SignedOut {\n            return Some(CheckRefusal::new(TalkRefusal::SignedOut));\n        }\n', ''),)),
        ("the order: a pass's ended session comes after the plan", ((ANSWERS, '        if at_pass_door == Some(TalkRefusal::SignedOut) {\n            return unread;\n        }\n', ''),)),
        ('the order: an unread allowance comes before the plan', ((ANSWERS, '        self.refused_plan()\n            .or(unread)\n', '        unread\n            .or(self.refused_plan())\n'),)),
        ('the order: Talk is offered before it is paid', ((ANSWERS, '            .or_else(|| self.refused_allowance())\n            .or_else(|| (!is_turned_on).then(|| CheckRefusal::new(TalkRefusal::NotTurnedOn)))', '            .or_else(|| (!is_turned_on).then(|| CheckRefusal::new(TalkRefusal::NotTurnedOn)))\n            .or_else(|| self.refused_allowance())'),)),
        ('a plan without speech passes', ((ANSWERS, 'PlanAnswer::WindmillOne if is_told && !is_funded =>', 'PlanAnswer::WindmillOne if is_told && is_funded && !is_told =>'),)),
        ('a busy plan stops who pays', ((ANSWERS, 'PlanAnswer::Busy if is_told && !is_funded =>', 'PlanAnswer::Busy if is_told || is_funded =>'),)),
        ('a broken plan is not reported', ((ANSWERS, '                is_reported: true,\n', '                is_reported: false,\n'),)),
        ("the pass door's defect is told twice", ((ANSWERS, 'refused.is_reported && !refusal.is_defect()', 'refused.is_reported'),)),
        ('a lost allowance is a defect', ((ANSWERS, '                Some(CheckRefusal::new(TalkRefusal::Busy))\n', '                Some(CheckRefusal::new(TalkRefusal::Defect))\n'),)),
        ("a plan's 401 is broken", ((ANSWERS, '(Err(_), Some(401)) => PlanAnswer::SignedOut', '(Err(_), Some(401)) => PlanAnswer::Broken'),)),
        ("a plan's 503 is broken", ((ANSWERS, '(Err(_), Some(429 | 500..=599)) =>', '(Err(_), Some(429)) =>'),)),
        ('a used allowance is no unpaid one', ((REFUSAL, '            | TalkRefusal::NotFunded\n            | TalkRefusal::AllowanceUsed { .. } => true,', '            | TalkRefusal::NotFunded => true,\n            TalkRefusal::AllowanceUsed { .. } => false,'),)),
        ('no word of when it returns', ((REFUSAL, 'returns_at: allowance.and_then(|allowance| allowance.returns_at())', 'returns_at: allowance.and_then(|allowance| allowance.returns_at()).filter(|_| false)'),)),
        ('a paused service is busy', ((REFUSAL, 'CallRefusal::ProviderUnavailable | CallRefusal::Paused => TalkRefusal::Off', 'CallRefusal::ProviderUnavailable | CallRefusal::Paused => TalkRefusal::Busy'),)),
        ('a pass door that is not there is a defect', ((REFUSAL, 'PassRefusal::NotFound | PassRefusal::Unavailable => TalkRefusal::Off', 'PassRefusal::NotFound | PassRefusal::Unavailable => TalkRefusal::Defect'),)),
        ('a restart is no refusal', ((REFUSAL, 'LiveCode::Restarting => Some(TalkRefusal::Off)', 'LiveCode::Restarting => None'),)),
        ("a day's end is any end", ((ANSWER, 'sentence == TalkSentence::DayEnds', 'sentence != TalkSentence::Busy'),)),
        ('silence is told as a stop', ((ANSWER, 'None if code == Some(LiveCode::Idle) => TalkSentence::NoWordsHeard', 'None if code == Some(LiveCode::Idle) => TalkSentence::Stopped'),)),
        ('words are added where none were', ((ANSWER, 'return self.has_added.then_some(TalkAnswer::Added)', 'return Some(TalkAnswer::Added)'),)),
        ('a full page is told as words that did not fit', ((ANSWER, '            EndCause::PageFull if !self.has_started => TalkSentence::PageIsFull,\n', ''),)),
        ('midnight at the press is told as its end', ((ANSWER, '            EndCause::DayEnd if !self.has_started => TalkSentence::StartsAfterMidnight,\n', ''),)),
        ('a microphone that is gone was taken', ((ANSWER, 'Some(MicrophoneStop::Gone) => TalkSentence::MicrophoneGone', 'Some(MicrophoneStop::Gone) => TalkSentence::MicrophoneTaken'),)),
        ('words that were added are not lit', ((ANSWER, 'is_lit: self.has_added', 'is_lit: false'),)),
        ('a take that never began answers for the one before', ((DESK, 'has_added: take.has_started() && self.takes.offers_undo()', 'has_added: self.takes.offers_undo()'),)),
        ('a phone that was left is felt', ((ANSWER, 'EndCause::Person | EndCause::LeftFront => None', 'EndCause::Person => None,\n            EndCause::LeftFront => Some(TalkFeel::EndedItself)'),)),
        ('a page without room is felt as an end', ((ANSWER, 'EndCause::DayEnd | EndCause::PageFull if !self.has_started => Some(TalkFeel::Refused)', 'EndCause::DayEnd | EndCause::PageFull if !self.has_started => Some(TalkFeel::EndedItself)'),)),
        ('a start is told twice', ((FIGURES, 'if mem::replace(&mut self.take.has_started, true) {', 'if mem::replace(&mut self.take.has_started, false) {'),)),
        ('a wait is told by the next name', ((FIGURES, 'waited <= *last', 'waited < *last'),)),
        ('a length is told by the next name', ((FIGURES, 'listened / 1_000 <= *last', 'listened / 1_000 < *last'),)),
        ('a taken microphone is told with any end', ((FIGURES, 'stop.filter(|_| end.cause() == EndCause::Microphone)', 'stop.filter(|_| end.cause() != EndCause::Person)'),)),
        ('a wait to recover is told each time', ((FIGURES, 'if self.has_recovered || self.waits_told.contains(&reason) {', 'if self.has_recovered {'),)),
        ('a wait to recover is told after a recovery', ((FIGURES, 'if self.has_recovered || self.waits_told.contains(&reason) {', 'if self.waits_told.contains(&reason) {'),)),
        ("a recovery's end is told twice", ((FIGURES, 'let Some(recovery) = self.recovery.take() else {', 'let Some(recovery) = &self.recovery else {'),)),
        ('events are told twice', ((FIGURES, 'mem::take(&mut self.events)', 'self.events.iter().map(|_| Event::new("journal_talk_ended", Vec::new())).collect()'),)),
    ]
]

MISTAKES += [
    Mistake(name, changes, SCREENS.only("TalkKeeperTest", "TalkInAppTest", "WorkBehindTest"), (SCREENS,))
    for name, changes in [
        ('a sound passes what happened before it', ((KEEPER, '                    happened.onReceive { it }\n                    sounds.onReceive { TalkHeard.Frame(it) }', '                    sounds.onReceive { TalkHeard.Frame(it) }\n                    happened.onReceive { it }'),)),
        ('the microphone does not wait for the one before', ((KEEPER, '            before?.join()\n\n', ''),)),
        ('the room does not read what was written', ((KEEPER, 'if (LaneName.JOURNAL in turn.turn.changed) onWritten()', 'if (turn.turn.changed.isEmpty()) onWritten()'),)),
        ('whoever leaves the app is still heard', ((WHOLE_APP, '                    journalTalk.leaveFront()\n', ''),)),
        ('only the take hears that the app was left', ((WHOLE_APP, 'journalTalk.leaveFront()', 'talk?.hear(works.windmill.core.TalkHeard.LeftFront)'),)),
        ('a press comes before what was typed is kept', ((HANDS, 'if (writing?.handsOver() == true && isOnItsWay)', 'if (writing?.handsOver() != null && isOnItsWay)'),)),
        ("a press writes on yesterday's page", ((HANDS, '                if (writing.given.day != journal.today()) journal.comeToToday()\n', ''),)),
        ('a press that is owed does not wait for the account', ((HANDS, ' && account.progress == AccountProgress.Rests && !aiAnswers.isReading', ''),)),
        ('a press that is owed goes on for nobody', ((HANDS, 'return isOwed && account.whose is Whose.Persons && ', 'return isOwed && '),)),
        ('a press is owed for good', ((HANDS, '    override fun press() {\n        isOwed = false\n', '    override fun press() {\n'),)),
        ('an end leaves a press owed', ((HANDS, '    override fun end() {\n        isOwed = false\n', '    override fun end() {\n'),)),
        ('a press is owed after the app was left', ((HANDS, '    fun leaveFront() {\n        isOwed = false\n', '    fun leaveFront() {\n'),)),
        ('a press on its way outlives the app', ((HANDS, '    fun leaveFront() {\n        isOwed = false\n        isOnItsWay = false\n', '    fun leaveFront() {\n        isOwed = false\n'),)),
        ('a press asks nobody whether the app was left', ((HANDS, 'writing?.handsOver() == true && isOnItsWay', 'writing?.handsOver() == true'),)),
        ('the app is left in the line of acts', ((HANDS, '        isOnItsWay = false\n        keeper.hear(TalkHeard.LeftFront)', '        isOnItsWay = false\n        tellKeeper(TalkHeard.LeftFront)'),)),
        ('whoever is signed in already is asked in as somebody new', ((HANDS, 'is Whose.Persons -> SignInOffer.Again', 'is Whose.Persons -> SignInOffer.Talk'),)),
    ]
]

MISTAKES += [
    Mistake(name, changes, JOURNAL.only("TalkTest", "JournalPageTest"), (JOURNAL,))
    for name, changes in [
        ('a press that is owed goes on under a question', ((PAGE, 'if (talk.goesOn && !isCovered) pressTalk()', 'if (talk.goesOn) pressTalk()'),)),
        ('a press that is owed is forgotten', ((PAGE, 'if (talk.goesOn && !isCovered) pressTalk()', 'if (talk.goesOn && isCovered) pressTalk()'),)),
        ('a take goes on under a question', ((PAGE, '    LaunchedEffect(isCovered) { if (isCovered) talk.end() }\n', ''),)),
        ('a take goes on without its room', ((PAGE, '            if (activity?.isChangingConfigurations != true) {\n                talk.end()\n', '            if (activity?.isChangingConfigurations != true) {\n'),)),
        ('an answer outlives its room', ((PAGE, '                talk.end()\n                talk.dismiss()\n', '                talk.end()\n'),)),
        ('Talk is pressed while a question stands', ((PAGE, 'canPress = take == TalkStage.Rests && !isWaiting', 'canPress = take == TalkStage.Rests'),)),
        ('somebody types while a take runs', ((PAGE, 'val isSpoken = take != TalkStage.Rests', 'val isSpoken = take == TalkStage.Ends'),)),
        ('whoever writes leaves the answer standing', ((PAGE, '            walk.end()\n            talk?.dismiss()\n', '            walk.end()\n'),)),
        ('the note stays while somebody speaks', ((PAGE, '            writing.began()\n            writing.ended()\n', '            writing.ended()\n'),)),
        ('a word that was left unsaid is lit', ((PAGE, 'is TalkAnswer.Says -> answer.isLit', 'is TalkAnswer.Says -> true'),)),
        ('a tap ends the take as it lifts', ((FINGER, 'val held = stand == Stand.Holds', 'val held = stand != Stand.Locked'),)),
        ('a hold goes on without its finger', ((FINGER, 'val held = stand == Stand.Holds', 'val held = stand == Stand.Away'),)),
        ('a finger that rises never locks', ((FINGER, 'if (risen == 1f) stand = Stand.Locked', 'if (risen > 1f) stand = Stand.Locked'),)),
        ('a finger locks before it has held', ((FINGER, 'if (stand != Stand.Holds) return', 'if (stand == Stand.Away) return'),)),
        ('a finger locks half way', ((KEY, 'LockTravel = 64.dp', 'LockTravel = 32.dp'),)),
        ('a hold begins too late', ((KEY, 'HOLD_AFTER_MS = 500L', 'HOLD_AFTER_MS = 700L'),)),
        ('the rules do not hear of a hold', ((KEY, '        talk.held()\n', ''),)),
        ('the rules do not hear of the lock', ((KEY, 'if (!isLocked && finger.stand == TalkFinger.Stand.Locked) talk.locked()', 'if (isLocked && finger.stand == TalkFinger.Stand.Away) talk.locked()'),)),
        ("the system's question ends a hold", ((KEY, 'if (finger.lift() && !talk.isAsking) talk.end()', 'if (finger.lift()) talk.end()'),)),
        ('a finger presses as it lifts too', ((KEY, '    down.consume()\n', ''),)),
        ('TalkBack cannot press', ((KEY, 'role = Role.Button, onClick = onPress)', 'role = Role.Button, onClick = { })'),)),
        ('Stop comes under a finger that holds', ((FOOT, 'if (runs && !isTouched)', 'if (runs)'),)),
        ('Talk stays while a take runs', ((FOOT, 'if (runs && !isTouched)', 'if (runs && isTouched)'),)),
        ('a take that opens has no Stop', ((FOOT, 'TalkStage.Opens, TalkStage.Listens, TalkStage.Bridges -> true\n        TalkStage.Rests, TalkStage.Ends -> false', 'TalkStage.Listens, TalkStage.Bridges -> true\n        TalkStage.Opens, TalkStage.Rests, TalkStage.Ends -> false'),)),
        ('a question comes over the finger', ((SAYS, '        if (isTouched) return@LaunchedEffect\n\n', ''),)),
        ('a question comes again and again', ((SAYS, '        talk.open(door)\n        talk.dismiss()\n', '        talk.open(door)\n'),)),
        ('the way to the settings leads nowhere', ((SAYS, 'if (left == SnackbarResult.ActionPerformed && act != null) talk.open(act.door)', 'if (left == SnackbarResult.Dismissed && act != null) talk.open(act.door)'),)),
        ('a sentence goes by itself', ((SAYS, 'SnackbarDuration.Indefinite', 'SnackbarDuration.Short'),)),
        ('nobody is told that words were added', ((SAYS, '        TalkAnswer.Added -> SaysAdded()\n', '        TalkAnswer.Added -> Unit\n'),)),
        ('a press that is looked into rests', ((TALK, 'if (isChecking) TalkStage.Opens else TalkStage.Rests', 'TalkStage.Rests'),)),
        ('the time is said each second', ((SHOWN, 'if (time == null) contentDescription = state else text = AnnotatedString("$state, ${left ?: time.spoken(language)}")', 'contentDescription = if (time == null) state else "$state, ${left ?: time.spoken(language)}"'),)),
        ('what is left is read as what has gone', ((SHOWN, '${left ?: time.spoken(language)}', '${time.spoken(language)}'),)),
        ('the last minute counts up', ((SHOWN, 'if (now < listening.lastMinuteAtMs)', 'if (now < listening.endsAtMs)'),)),
        ('what is left is rounded down', ((SHOWN, '(left.toLong() + 999) / 1_000', 'left.toLong() / 1_000'),)),
        ('a minute has a zeroth second', ((SHOWN, 'takeIf { seconds % 60 > 0 || minutes == null }', 'takeIf { seconds >= 0 }'),)),
    ]
]

MISTAKES += [
    Mistake(name, changes, SCREENS.only("SignInKeeperTest", "SignInTest", "TalkInAppTest"), (SCREENS,))
    for name, changes in [
        ('nobody hears that a person is signed in', ((OFFER, '        onTurn(OfferTurn.SignedIn)\n', ''),)),
        ('nobody hears that an offer is declined', ((OFFER, '        endOffer(OfferTurn.Declined)\n', ''),)),
        ('nobody hears that a person went elsewhere', ((OFFER, '        if (page != offeredOn && !page.isOfSignIn) endOffer(OfferTurn.Strayed)\n', ''),)),
        ('the way in counts as elsewhere', ((OFFER, 'if (page != offeredOn && !page.isOfSignIn)', 'if (page != offeredOn)'),)),
        ('the page of the offer counts as elsewhere', ((OFFER, 'if (page != offeredOn && !page.isOfSignIn)', 'if (!page.isOfSignIn)'),)),
        ('an offer that is over is heard of again', ((OFFER, '        val tell = onTurn\n        onTurn = {}\n', '        val tell = onTurn\n'),)),
        ('whoever made the offer before hears of this one', ((OFFER, '        this.onTurn = onTurn\n', ''),)),
        ('the page of the offer is not kept', ((OFFER, '        offeredOn = standing\n', ''),)),
        ('a press is owed after a decline', ((HANDS, 'isOwed = it == OfferTurn.SignedIn', 'isOwed = it != OfferTurn.Strayed'),)),
        ('a press is owed to whoever went elsewhere', ((HANDS, 'isOwed = it == OfferTurn.SignedIn', 'isOwed = it != OfferTurn.Declined'),)),
        ('a declined offer ends sharing', ((WHOLE_APP, 'if (it == OfferTurn.Strayed) roadmap', 'if (it != OfferTurn.SignedIn) roadmap'),)),
        ('sharing goes on elsewhere', ((WHOLE_APP, 'if (it == OfferTurn.Strayed) roadmap', 'if (it == OfferTurn.Declined) roadmap'),)),
        ('a declined offer to keep the pages comes again', ((WHOLE_APP, 'if (it == OfferTurn.Declined) journal.declineKeep()', 'if (it == OfferTurn.Strayed) journal.declineKeep()'),)),
    ]
]

MISTAKES += [
    Mistake(name, changes, JOURNAL.only("TalkPicturesTest"), (JOURNAL,))
    for name, changes in [
        ('the ring reckons its own margin', ((LOCK, 'import androidx.compose.ui.graphics.drawscope.Stroke\n', 'import androidx.compose.ui.graphics.drawscope.Stroke\nimport androidx.compose.ui.graphics.drawscope.inset\n'), (LOCK, 'Modifier.size(32.dp).padding(line / 2).drawBehind {', 'Modifier.size(32.dp).drawBehind {'), (LOCK, 'drawArc(lamp, -90f, 360 * finger.risen, useCenter = false, style = Stroke(line.toPx()))', 'inset(line.toPx() / 2) { drawArc(lamp, -90f, 360 * finger.risen, useCenter = false, style = Stroke(line.toPx())) }'),)),
        ('the ring has no margin', ((LOCK, 'Modifier.size(32.dp).padding(line / 2).drawBehind {', 'Modifier.size(32.dp).drawBehind {'),)),
    ]
]
