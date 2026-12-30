import pathlib, re, subprocess, sys

TALK = "packages/device/crates/app/src/talk/"
DESK, CHECK, DOOR, ERRANDS = TALK + "desk.rs", TALK + "check.rs", TALK + "door.rs", TALK + "errands.rs"
ANSWERS, REFUSAL, FIGURES, ANSWER = TALK + "answers.rs", TALK + "refusal.rs", TALK + "figures.rs", TALK + "answer.rs"

PLANTS = {
    "desk": [
        ("nothing in the desk", []),
        ("a press during a check begins again", [(DESK, "if self.check.is_some() || self.is_running() {\n            return;\n        }\n\n        let now", "if self.is_running() {\n            return;\n        }\n\n        let now")]),
        ("a press during a take", [(DESK, "if self.check.is_some() || self.is_running() {\n            return;\n        }\n\n        let now", "if self.check.is_some() {\n            return;\n        }\n\n        let now")]),
        ("the last refusal hides the next end", [(DESK, "        self.refusal = None;\n        self.stop = None;", "        self.stop = None;")]),
        ("the last stop is told again", [(DESK, "        self.refusal = None;\n        self.stop = None;", "        self.refusal = None;")]),
        ("the last answer stands over a press", [(DESK, "        self.stop = None;\n        self.shown.answer = None;", "        self.stop = None;")]),
        ("an old pass at a press", [(DESK, "        phone.forget_pass();\n", "")]),
        ("a press without a connection asks", [(DESK, "        if !phone.is_connected() {\n            return self.refuse(", "        if !phone.is_connected() && !is_microphone_allowed {\n            return self.refuse(")]),
        ("quick without the microphone's right", [(DESK, "is_microphone_allowed && phone.is_turned_on(&account)", "phone.is_turned_on(&account)")]),
        ("quick though Talk is off", [(DESK, "is_microphone_allowed && phone.is_turned_on(&account) && phone", "is_microphone_allowed && phone")]),
        ("quick for anybody", [(DESK, " && phone.was_let_in(&account);", ";")]),
        ("a quick press is felt as a slow one", [(DESK, "        if !opens_quick {\n            self.feel", "        if !opens_quick || is_microphone_allowed {\n            self.feel")]),
        ("a quick take of a full page checks on", [(DESK, "        if opens_quick && !self.listen(&account, phone) {\n            return;\n        }", "        if opens_quick {\n            self.listen(&account, phone);\n        }")]),
        ("a check that was let go of is still waited for", [(DESK, "            check.let_go(&mut self.errands);\n", "            drop(check);\n")]),
        ("a defect is not reported", [(DESK, "        if refusal.is_reported {\n", "        if refusal.is_reported && self.is_running() {\n")]),
        ("a refusal is not counted", [(DESK, "        self.figures.refuse(refusal.why, refusal.code, \"before\");\n", "")]),
        ("a refused quick take goes on", [(DESK, "            self.step(TakeInput::Checked { may_begin: false }, phone);\n", "            self.step(TakeInput::Wake, phone);\n")]),
        ("a question is felt as a refusal", [(DESK, "(!refused.is_question()).then_some(TalkFeel::Refused)", "Some(TalkFeel::Refused)")]),
        ("a page that nobody read is no answer", [(DESK, "        if !self.step(TakeInput::Press, phone) {\n            self.refuse(CheckRefusal::new(TalkRefusal::Busy), phone);\n        }", "        self.step(TakeInput::Press, phone);")]),
        ("a second Stop is felt", [(DESK, "        if self.shown.phase == Some(TalkPhase::Take(TakePhase::Ending)) {\n            return;\n        }\n", "")]),
        ("a press ended while it is looked into goes on", [(DESK, "            self.feel = Some(TalkFeel::PersonEnded);\n            self.drop_check();\n", "            self.feel = Some(TalkFeel::PersonEnded);\n")]),
        ("a cancelled press is not counted", [(DESK, "            self.figures.cancel();\n", "")]),
        ("INV-3: a press outlives the front", [(DESK, "    fn leave_front(&mut self, phone: &dyn TalkPhone) {\n        self.drop_check();\n", "    fn leave_front(&mut self, phone: &dyn TalkPhone) {\n")]),
        ("INV-3: what waits goes out after the front was left", [(DESK, "            door.take_back();\n", "            let _ = door;\n")]),
        ("INV-3: a take outlives the front", [(DESK, "            self.step(TakeInput::LeftFront, phone);", "            self.step(TakeInput::Wake, phone);")]),
        ("INV-3: sound is taken after the microphone closed", [(DESK, ".filter(|take| take.is_microphone_open());", ".filter(|take| take.captured() > 0);")]),
        ("INV-3: Stop does not reach the take", [(DESK, "            self.step(TakeInput::End, phone);\n            return;", "            self.step(TakeInput::Wake, phone);\n            return;")]),
        ("INV-3: the microphone is not told to close", [(DESK, "                    self.errands.order(TalkOrder::CloseMicrophone);\n", "")]),
        ("INV-3: a door is not let go of at the end", [(DESK, "        self.sound.let_go();\n        self.close_door();\n", "        self.sound.let_go();\n")]),
        ("INV-3: any door may stand", [(DESK, "if self.door.as_ref().is_some_and(|door| door.call() == call) {", "if self.door.as_ref().is_some_and(|door| door.call() != call) {")]),
        ("INV-3: whoever leaves is heard on", [(DESK, "        let left = mem::take(self);\n        *self = TalkDesk::after(left);", "        let _ = &self.errands;")]),
        ("INV-3: a broken desk lets go of nothing", [(ERRANDS, "orders: vec![TalkOrder::LetGoOfAll]", "orders: Vec::new()")]),
        ("INV-3: what is taken back takes the end along", [(DOOR, "Sending::Word(word) => *word == LiveReader::END", "Sending::Word(word) => word.is_empty()")]),
        ("INV-3: sound is not taken back", [(DOOR, "Sending::Sound(_) => false", "Sending::Sound(_) => true")]),
        ("INV-3: a commit is not taken back", [(DOOR, "Sending::Word(word) => *word == LiveReader::END", "Sending::Word(word) => !word.is_empty()")]),
        ("a lost microphone is a taken one", [(DESK, "MicrophoneStop::Failed => TakeInput::CaptureFailed", "MicrophoneStop::Failed => TakeInput::MicrophoneTaken")]),
        ("why the microphone stopped is forgotten", [(DESK, "        self.stop = Some(stop);\n", "")]),
        ("the sound is a number off", [(DESK, "take.captured() + 1)", "take.captured())")]),
        ("the higher byte first", [(DESK, "map(i16::from_le_bytes)", "map(i16::from_be_bytes)")]),
        ("the level does not move", [(DESK, "            listening.hear(energy);\n", "            let _ = &listening;\n")]),
        ("a pass that never came is a defect", [(DESK, "DoorFault::Lost => LiveCode::Offline", "DoorFault::Lost => LiveCode::Unreadable")]),
        ("words without a pass are asked for no more", [(DESK, "            return self.hear_result(words.call, LiveResult::Unread, phone);", "            return self.hear_result(words.call, LiveResult::Unknown, phone);")]),
        ("renewed once: a result's pass for ever", [(DESK, "Err(AnswerFault::Refused(CallRefusal::PassExpired)) if !words.has_new_pass =>", "Err(AnswerFault::Refused(CallRefusal::PassExpired)) =>")]),
        ("renewed once: a result's pass never", [(DESK, "Err(AnswerFault::Refused(CallRefusal::PassExpired)) if !words.has_new_pass =>", "Err(AnswerFault::Refused(CallRefusal::PassExpired)) if words.has_new_pass =>")]),
        ("renewed once: a result's second pass is a first one", [(DESK, "has_new_pass: expired.is_some(),", "has_new_pass: false,")]),
        ("renewed once: the expired pass is not named for a result", [(DESK, "return self.read_words(words.call, Some(pass));", "return self.read_words(words.call, None);")]),
        ("renewed once: a door's pass never", [(DESK, "            && !door.has_new_pass()\n", "            && door.has_new_pass()\n")]),
        ("renewed once: a door's pass for ever", [(DESK, "            && !door.has_new_pass()\n", "")]),
        ("renewed once: a door's second pass is a first one", [(DOOR, "        self.has_new_pass = true;\n", "")]),
        ("renewed once: the expired pass is not named for a door", [(DESK, "self.errands.open_door(account, door.call(), Some(pass))", "self.errands.open_door(account, door.call(), Some(pass).filter(|_| false))")]),
        ("renewed once: an allowance's pass for ever", [(CHECK, "if answer == expired && !reads.has_new_pass {", "if answer == expired {")]),
        ("renewed once: an allowance's pass never", [(CHECK, "if answer == expired && !reads.has_new_pass {", "if answer == expired && reads.has_new_pass {")]),
        ("renewed once: the expired pass is not named for an allowance", [(CHECK, "errands.read(&self.account, Allowance::PATH, pass)", "errands.read(&self.account, Allowance::PATH, pass.filter(|_| false))")]),
        ("an unread result is not reported", [(DESK, "                    phone.report(TalkDesk::RECOVERING, code);\n                }\n                LiveResult::Unread", "                    let _ = code;\n                }\n                LiveResult::Unread")]),
        ("words gone once are a defect", [(DESK, "LiveResult::Gone if self.gone_once.contains(&call) => Some", "LiveResult::Gone if !self.gone_once.contains(&call) => Some")]),
        ("words gone twice are no defect", [(DESK, "                self.gone_once.push(call.clone());\n", "")]),
        ("an unknown call that never listened is reported", [(DESK, "            if self.started.contains(&call) {\n", "            if self.started.contains(&call) || self.started.is_empty() {\n")]),
        ("a missing result is reported twice", [(DESK, "                self.started.retain(|started| *started != call);\n", "")]),
        ("missing words are not counted", [(DESK, "                self.figures.miss_words();\n", "")]),
        ("a full service is a defect", [(DESK, "Some(429 | 500..=599) => LiveCode::Refused(CallRefusal::Busy)", "Some(429) => LiveCode::Refused(CallRefusal::Busy)")]),
        ("a refused pass is not reported", [(DESK, "Some(0..=401) => phone.report(", "Some(0..=400) => phone.report(")]),
        ("a door that ended is held open", [(DESK, "        if is_over {\n            self.close_door();\n        }\n", "        let _ = is_over;\n")]),
    ],
    "steps": [
        ("nothing in the steps", []),
        ("another door is heard", [(DESK, "let Some(door) = self.door.as_mut().filter(|door| door.number() == number) else {", "let Some(door) = self.door.as_mut() else {")]),
        ("another door's sending lets a sound go", [(DESK, "if let Some(door) = self.door.as_mut().filter(|door| door.number() == number) {", "if let Some(door) = self.door.as_mut() {")]),
        ("another door's loss", [(DESK, "                if self.door.as_ref().is_some_and(|door| door.number() == number) {\n                    self.lose_door", "                if self.door.is_some() {\n                    self.lose_door")]),
        ("an allowance is forgotten", [(DESK, "door.reader.allowance().or(self.allowance)", "self.allowance")]),
        ("why a bridge was needed is forgotten", [(DESK, "self.bridged_by = Some(code.code())", "drop(code.code())")]),
        ("words nobody can read are not reported", [(DESK, "                phone.report(TalkDesk::OPENING, LiveCode::Unreadable.code());\n", "")]),
        ("the phone's network is not told apart", [(DESK, "false => self.give_up_door(\"offline\", phone)", "false => self.give_up_door(cause, phone)")]),
        ("a lost door is not let go of", [(DESK, "        self.errands.let_go(door.number());\n        self.bridged_by = Some(cause);", "        self.bridged_by = Some(cause);")]),
        ("a new day keeps yesterday's answer", [(DESK, ".is_some_and(|day| day != today);", ".is_some_and(|day| day == today);")]),
        ("a new day drops the word that the last one ended", [(DESK, "if has_changed && !self.shown.answer.is_some_and(TalkAnswer::says_day_ended) {", "if has_changed {")]),
        ("a recovery beside a check", [(DESK, "if self.check.is_some() || self.is_running() || self.is_recovering() {\n            return;", "if self.is_running() || self.is_recovering() {\n            return;")]),
        ("a recovery begun twice", [(DESK, "if self.check.is_some() || self.is_running() || self.is_recovering() {\n            return;", "if self.check.is_some() || self.is_running() {\n            return;")]),
        ("a recovery before the pages are here", [(DESK, "        if !phone.has_caught_up() {\n            return self.figures.wait_to_recover(\"scope\");\n        }\n", "")]),
        ("a recovery without a session", [(DESK, "        if signed_in.served_account().is_none() {\n            return self.figures.wait_to_recover(\"session\");\n        }\n", "")]),
        ("a door that takes nothing is waited for", [(DESK, "        if given_up_at.is_some_and(|at| at <= phone.now().mono()) {\n            self.give_up_door(\"backlog\", phone);\n        }\n", "        let _ = given_up_at;\n")]),
        ("a check is not looked at as it wakes", [(DESK, "        self.go_on_checking(phone);\n\n        if self.is_running() ||", "        if self.is_running() ||")]),
        ("an Undo outlives its day", [(DESK, " || self.takes.offers_undo() {", " {")]),
        ("a press lets go of the page that a recovery knows", [(DESK, "let known = self.page.take_if(|_| !is_press);", "let known = self.page.take().filter(|_| !is_press);")]),
        ("a press goes by the page of before", [(DESK, "let known = self.page.take_if(|_| !is_press);", "let known = self.page.take();")]),
        ("a running take needs its page each time", [(DESK, "let Some(page) = read.or(known) else {", "let Some(page) = read.or(known.filter(|_| false)) else {")]),
        ("an unread page is not counted", [(DESK, "            self.figures.miss_page();\n", "")]),
        ("words are taken though their page was not read", [(DESK, "            true => TalkDesk::without_page(input),", "            true => input,")]),
        ("a quick take is told as a slow one", [(DESK, "        self.figures.listen_at_once();\n", "")]),
        ("a take keeps the doors of the one before", [(DESK, "            self.started.clear();\n", "")]),
        ("a take keeps what was gone in the one before", [(DESK, "            self.gone_once.clear();\n", "")]),
        ("a take keeps the allowance of the one before", [(DESK, "            self.allowance = None;\n", "")]),
        ("a take keeps why the last door fell", [(DESK, "            self.bridged_by = None;\n", "")]),
        ("a take has no clock of its own", [(DESK, "            self.clock = Some(TakeClock::new(&now));\n", "")]),
        ("a save that was not taken is not told", [(DESK, "        if !has_saved {\n            self.step(TakeInput::Unsaved, phone);\n        }\n", "        let _ = has_saved;\n")]),
        ("saves go on after one was not taken", [(DESK, "                return false;\n            }\n            if is_recovering", "                continue;\n            }\n            if is_recovering")]),
        ("what a recovery wrote is not counted", [(DESK, "                self.figures.write_recovered();\n", "")]),
        ("missing sound is not reported", [(DESK, "                        phone.report(TalkDesk::SENDING, \"sound_missing\");\n", "")]),
        ("a pause is sent as the end", [(DESK, "SentFrame::Commit => door.send_word(LiveReader::COMMIT)", "SentFrame::Commit => door.send_word(LiveReader::END)")]),
        ("the end is sent as a pause", [(DESK, "SentFrame::End => door.send_word(LiveReader::END)", "SentFrame::End => door.send_word(LiveReader::COMMIT)")]),
        ("an open microphone is not felt", [(DESK, "                    self.feel = Some(TalkFeel::MicrophoneOpened);\n", "")]),
        ("a closed microphone is shown", [(DESK, "                    self.shown.listening = None;\n", "")]),
        ("how long it listened is not kept", [(DESK, "                        self.figures.close_microphone(take.pressed_at(), at);\n", "                        let _ = take;\n")]),
        ("a new door leaves the old one open", [(DESK, "                TakeOrder::OpenDoor(call) => {\n                    self.close_door();\n", "                TakeOrder::OpenDoor(call) => {\n")]),
        ("a bridge is not counted", [(DESK, "                        self.figures.bridge(cause);\n", "                        let _ = cause;\n")]),
        ("a start is not told", [(DESK, "            self.figures.start(now);\n", "            let _ = now;\n")]),
        ("a start and an end are told without their clock", [(DESK, "self.takes.take().filter(|_| self.clock.is_some())", "self.takes.take()")]),
        ("a clock outlives the end of its take", [(DESK, "        self.clock = None;\n", "")]),
        ("a recovery's end is not told", [(DESK, "        if was_recovering && !self.is_recovering() {\n", "        if was_recovering && self.is_recovering() {\n")]),
        ("a take that ended keeps its sound", [(DESK, "        self.sound.let_go();\n", "")]),
        ("a cut-off take is not recovered at once", [(DESK, "            self.recover(&page, phone);\n        }\n    }", "            let _ = page;\n        }\n    }")]),
        ("why it ended is told over the check's word", [(DESK, "        if self.refusal.is_some() {\n            return;\n        }\n", "")]),
        ("a check that never saw the journal is busy", [(DESK, "None if awaits_journal => TalkRefusal::Offline", "None if awaits_journal => TalkRefusal::Busy")]),
        ("a service that never answered is a defect", [(DESK, "                None => TalkRefusal::Busy,\n            };", "                None => TalkRefusal::Defect,\n            };")]),
        ("a refusal in a take is one before it", [(DESK, "let phase = if take.has_sessions() {", "let phase = if !take.has_sessions() {")]),
        ("an unpaid take lets in the next", [(DESK, "            && told.is_some_and(TalkRefusal::is_unpaid)\n", "            && told.is_some_and(TalkRefusal::is_unpaid)\n            && self.bridged_by == Some(\"nothing\")\n")]),
        ("any end shuts the next out", [(DESK, "            && told.is_some_and(TalkRefusal::is_unpaid)\n", "            && told.is_none_or(TalkRefusal::is_unpaid)\n")]),
        ("words nobody waits for are asked for on", [(DESK, "            self.errands.let_go(unanswered.number);\n", "            let _ = unanswered.number;\n")]),
        ("whoever leaves loses what they said", [(DESK, "                self.save(&step, &page, false, phone);\n", "                let _ = step;\n")]),
        ("a take that a seat ended is not told", [(DESK, "            self.figures.end_with_seat();\n", "")]),
        ("a recovery that a seat ended is not told", [(DESK, "            self.figures.end_recovery_with_seat(answered);\n", "            let _ = answered;\n")]),
        ("a step's own time wakes nobody", [(DESK, "[check, door, self.wakes_at]", "[check, door, None]")]),
        ("a check's time wakes nobody", [(DESK, "[check, door, self.wakes_at]", "[None::<u64>.and(check), door, self.wakes_at]")]),
        ("a dead door's time wakes nobody", [(DESK, "[check, door, self.wakes_at]", "[check, None::<u64>.and(door), self.wakes_at]")]),
        ("a felt touch is felt again", [(DESK, "feel: self.feel.take(),", "feel: self.feel,")]),
        ("the door sends without a wait", [(DOOR, "        if self.leaving_since.is_some() {\n            return None;\n        }\n", "")]),
        ("a dead line is given up later", [(DOOR, "LONGEST_LEAVING: u64 = 2_000", "LONGEST_LEAVING: u64 = 3_000")]),
        ("a line is dead since its opening", [(DOOR, "self.leaving_since.map(|since| since +", "self.leaving_since.map(|_| self.asked_at +")]),
        ("numbers begin again", [(ERRANDS, "            last_number: other.last_number,\n", "            last_number: RequestNumber::default(),\n")]),
    ],
    "check": [
        ("nothing in the check", []),
        ("one answer is enough", [(CHECK, "self.plan_answer.is_some() && self.allowance_answer.is_some()", "self.plan_answer.is_some() || self.allowance_answer.is_some()")]),
        ("a check waits for ever", [(CHECK, "(is_whole || now >= self.until)", "(is_whole || now > self.until + 600_000)")]),
        ("a check waits for longer", [(CHECK, "LONGEST: u64 = 10_000", "LONGEST: u64 = 12_000")]),
        ("a plan that never came is a broken one", [(CHECK, "self.plan_answer.unwrap_or(PlanAnswer::NoAnswer)", "self.plan_answer.unwrap_or(PlanAnswer::Broken)")]),
        ("a journal looked at less often", [(CHECK, "LOOK: u64 = 100", "LOOK: u64 = 200")]),
        ("a check does not wake for its reads", [(CHECK, "CheckStage::Reads(reads) => Some(reads.until)", "CheckStage::Reads(reads) => Some(reads.until).filter(|_| false)")]),
        ("a check goes on for somebody else", [(CHECK, "        if !self.is_served(phone) {\n            return", "        if !self.is_served(phone) && self.awaits_journal() {\n            return")]),
        ("a page that is not all here is written on", [(CHECK, "        if phone.has_caught_up() {\n", "        if phone.has_caught_up() || phone.is_connected() {\n")]),
        ("the journal is waited for without a connection", [(CHECK, "match is_too_late || !phone.is_connected() {", "match is_too_late {")]),
        ("the journal is waited for for ever", [(CHECK, "match is_too_late || !phone.is_connected() {", "match (is_too_late && now == 0) || !phone.is_connected() {")]),
        ("nobody is let in next time", [(CHECK, "        phone.keep_let_in(&self.account, answers.lets_in());\n", "")]),
        ("the order: the microphone is asked for though it is allowed", [(CHECK, "        if self.is_microphone_allowed {\n            return CheckTold::Passed;\n        }\n", "")]),
        ("the order: the microphone is never asked for", [(CHECK, "        if self.is_microphone_allowed {\n", "        if self.is_microphone_allowed || self.pressed_at > 0 {\n")]),
        ("the order: the microphone is asked for before the reads", [(CHECK, "        let is_too_late = now", "        errands.order(TalkOrder::AskMicrophone);\n        let is_too_late = now")]),
        ("the order: the microphone is asked for before a refusal", [(CHECK, "        let is_turned_on = phone.is_turned_on(&self.account);\n", "        let is_turned_on = phone.is_turned_on(&self.account);\n        errands.order(TalkOrder::AskMicrophone);\n")]),
        ("the order: Talk need not be on", [(CHECK, "answers.refusal(phone.is_connected(), is_turned_on)", "answers.refusal(phone.is_connected(), is_turned_on || !is_turned_on)")]),
        ("somebody else's yes to the microphone", [(CHECK, "CheckStage::AsksMicrophone if !self.is_served(phone) =>", "CheckStage::AsksMicrophone if !self.is_served(phone) && !is_allowed =>")]),
        ("a no to the microphone passes", [(CHECK, "CheckStage::AsksMicrophone if is_allowed =>", "CheckStage::AsksMicrophone if is_allowed || self.pressed_at > 0 =>")]),
        ("a yes that nobody asked for passes", [(CHECK, "CheckStage::AwaitsJournal | CheckStage::Reads(_) => CheckTold::Waits,\n            CheckStage::AsksMicrophone if !", "CheckStage::AwaitsJournal | CheckStage::Reads(_) => CheckTold::Passed,\n            CheckStage::AsksMicrophone if !")]),
        ("any plan is heard", [(CHECK, "            && reads.plan == number\n", "            && number != RequestNumber::default()\n")]),
        ("any allowance is heard", [(CHECK, "CheckStage::Reads(reads) => reads.allowance == number", "CheckStage::Reads(reads) => reads.plan != number")]),
        ("a plan that came is let go of", [(CHECK, "        if reads.plan_answer.is_none() {\n", "        if reads.plan_answer.is_some() {\n")]),
        ("an allowance that waits is not let go of", [(CHECK, "        if reads.allowance_answer.is_none() {\n", "        if reads.allowance_answer.is_some() {\n")]),
        ("let in without speech", [(ANSWERS, "self.plan == PlanAnswer::WindmillOne && self.allowance.pays_for_speech() && !is_unpaid", "self.plan == PlanAnswer::WindmillOne && !is_unpaid")]),
        ("let in without a plan", [(ANSWERS, "self.plan == PlanAnswer::WindmillOne && self.allowance.pays_for_speech() && !is_unpaid", "self.allowance.pays_for_speech() && !is_unpaid")]),
        ("let in with nothing left", [(ANSWERS, "self.plan == PlanAnswer::WindmillOne && self.allowance.pays_for_speech() && !is_unpaid", "self.plan == PlanAnswer::WindmillOne && self.allowance.pays_for_speech()")]),
        ("the order: a lost plan is no lost connection", [(ANSWERS, "if !is_connected || self.plan == PlanAnswer::NoAnswer {", "if !is_connected {")]),
        ("the order: a phone without a connection hears a refusal", [(ANSWERS, "if !is_connected || self.plan == PlanAnswer::NoAnswer {", "if self.plan == PlanAnswer::NoAnswer {")]),
        ("the order: an old app is asked to sign in", [(ANSWERS, "        if at_pass_door == Some(TalkRefusal::UpdateRequired) {\n            return unread;\n        }\n", "")]),
        ("the order: a plan's ended session is no reason", [(ANSWERS, "        if self.plan == PlanAnswer::SignedOut {\n            return Some(CheckRefusal::new(TalkRefusal::SignedOut));\n        }\n", "")]),
        ("the order: a pass's ended session comes after the plan", [(ANSWERS, "        if at_pass_door == Some(TalkRefusal::SignedOut) {\n            return unread;\n        }\n", "")]),
        ("the order: an unread allowance comes before the plan", [(ANSWERS, "        self.refused_plan()\n            .or(unread)\n", "        unread\n            .or(self.refused_plan())\n")]),
        ("the order: Talk is offered before it is paid", [(ANSWERS, "            .or_else(|| self.refused_allowance())\n            .or_else(|| (!is_turned_on).then(|| CheckRefusal::new(TalkRefusal::NotTurnedOn)))", "            .or_else(|| (!is_turned_on).then(|| CheckRefusal::new(TalkRefusal::NotTurnedOn)))\n            .or_else(|| self.refused_allowance())")]),
        ("a plan without speech passes", [(ANSWERS, "PlanAnswer::WindmillOne if is_told && !is_funded =>", "PlanAnswer::WindmillOne if is_told && is_funded && !is_told =>")]),
        ("a busy plan stops who pays", [(ANSWERS, "PlanAnswer::Busy if is_told && !is_funded =>", "PlanAnswer::Busy if is_told || is_funded =>")]),
        ("a broken plan is not reported", [(ANSWERS, "                is_reported: true,\n", "                is_reported: false,\n")]),
        ("the pass door's defect is told twice", [(ANSWERS, "refused.is_reported && !refusal.is_defect()", "refused.is_reported")]),
        ("a lost allowance is a defect", [(ANSWERS, "                Some(CheckRefusal::new(TalkRefusal::Busy))\n", "                Some(CheckRefusal::new(TalkRefusal::Defect))\n")]),
        ("a plan's 401 is broken", [(ANSWERS, "(Err(_), Some(401)) => PlanAnswer::SignedOut", "(Err(_), Some(401)) => PlanAnswer::Broken")]),
        ("a plan's 503 is broken", [(ANSWERS, "(Err(_), Some(429 | 500..=599)) =>", "(Err(_), Some(429)) =>")]),
        ("a used allowance is no unpaid one", [(REFUSAL, "            | TalkRefusal::NotFunded\n            | TalkRefusal::AllowanceUsed { .. } => true,", "            | TalkRefusal::NotFunded => true,\n            TalkRefusal::AllowanceUsed { .. } => false,")]),
        ("no word of when it returns", [(REFUSAL, "returns_at: allowance.and_then(|allowance| allowance.returns_at())", "returns_at: allowance.and_then(|allowance| allowance.returns_at()).filter(|_| false)")]),
        ("a paused service is busy", [(REFUSAL, "CallRefusal::ProviderUnavailable | CallRefusal::Paused => TalkRefusal::Off", "CallRefusal::ProviderUnavailable | CallRefusal::Paused => TalkRefusal::Busy")]),
        ("a pass door that is not there is a defect", [(REFUSAL, "PassRefusal::NotFound | PassRefusal::Unavailable => TalkRefusal::Off", "PassRefusal::NotFound | PassRefusal::Unavailable => TalkRefusal::Defect")]),
        ("a restart is no refusal", [(REFUSAL, "LiveCode::Restarting => Some(TalkRefusal::Off)", "LiveCode::Restarting => None")]),
        ("a day's end is any end", [(ANSWER, "sentence == TalkSentence::DayEnds", "sentence != TalkSentence::Busy")]),
        ("silence is told as a stop", [(ANSWER, "None if code == Some(LiveCode::Idle) => TalkSentence::NoWordsHeard", "None if code == Some(LiveCode::Idle) => TalkSentence::Stopped")]),
        ("words are added where none were", [(ANSWER, "return self.has_added.then_some(TalkAnswer::Added)", "return Some(TalkAnswer::Added)")]),
        ("a full page is told as words that did not fit", [(ANSWER, "            EndCause::PageFull if !self.has_started => TalkSentence::PageIsFull,\n", "")]),
        ("midnight at the press is told as its end", [(ANSWER, "            EndCause::DayEnd if !self.has_started => TalkSentence::StartsAfterMidnight,\n", "")]),
        ("a microphone that is gone was taken", [(ANSWER, "Some(MicrophoneStop::Gone) => TalkSentence::MicrophoneGone", "Some(MicrophoneStop::Gone) => TalkSentence::MicrophoneTaken")]),
        ("words that were added are not lit", [(ANSWER, "is_lit: self.has_added", "is_lit: false")]),
        ("a take that never began answers for the one before", [(DESK, "has_added: take.has_started() && self.takes.offers_undo()", "has_added: self.takes.offers_undo()")]),
        ("a phone that was left is felt", [(ANSWER, "EndCause::Person | EndCause::LeftFront => None", "EndCause::Person => None,\n            EndCause::LeftFront => Some(TalkFeel::EndedItself)")]),
        ("a page without room is felt as an end", [(ANSWER, "EndCause::DayEnd | EndCause::PageFull if !self.has_started => Some(TalkFeel::Refused)", "EndCause::DayEnd | EndCause::PageFull if !self.has_started => Some(TalkFeel::EndedItself)")]),
        ("a start is told twice", [(FIGURES, "if mem::replace(&mut self.take.has_started, true) {", "if mem::replace(&mut self.take.has_started, false) {")]),
        ("a wait is told by the next name", [(FIGURES, "waited <= *last", "waited < *last")]),
        ("a length is told by the next name", [(FIGURES, "listened / 1_000 <= *last", "listened / 1_000 < *last")]),
        ("a taken microphone is told with any end", [(FIGURES, "stop.filter(|_| end.cause() == EndCause::Microphone)", "stop.filter(|_| end.cause() != EndCause::Person)")]),
        ("a wait to recover is told each time", [(FIGURES, "if self.has_recovered || self.waits_told.contains(&reason) {", "if self.has_recovered {")]),
        ("a wait to recover is told after a recovery", [(FIGURES, "if self.has_recovered || self.waits_told.contains(&reason) {", "if self.waits_told.contains(&reason) {")]),
        ("a recovery's end is told twice", [(FIGURES, "let Some(recovery) = self.recovery.take() else {", "let Some(recovery) = &self.recovery else {")]),
        ("events are told twice", [(FIGURES, "mem::take(&mut self.events)", "self.events.iter().map(|_| Event::new(\"journal_talk_ended\", Vec::new())).collect()")]),
    ],
}

# What another trial has planted already is left out.
LATE = {'desk': ['nothing in the desk', 'the last refusal hides the next end', 'the last stop is told again', 'the last answer stands over a press', 'a quick press is felt as a slow one', 'a question is felt as a refusal', 'a second Stop is felt', 'a press ended while it is looked into goes on', 'why the microphone stopped is forgotten', 'the level does not move'], 'steps': ['nothing in the steps', "a new day keeps yesterday's answer", 'a new day drops the word that the last one ended', 'an open microphone is not felt', 'a closed microphone is shown', 'a cut-off take is not recovered at once', "why it ended is told over the check's word", 'a felt touch is felt again'], 'check': ['nothing in the check', "a day's end is any end", 'silence is told as a stop', 'words are added where none were', 'a full page is told as words that did not fit', 'midnight at the press is told as its end', 'a microphone that is gone was taken', 'words that were added are not lit', 'a take that never began answers for the one before', 'a phone that was left is felt', 'a page without room is felt as an end']}
PLANTS = {part: [plant for plant in plants if plant[0] in LATE[part]] for part, plants in PLANTS.items()}


def changed(changes):
    texts = {}
    for file, old, new in changes:
        text = texts.get(file) or pathlib.Path(file).read_text()
        assert text.count(old) == 1, (file, old, text.count(old))
        texts[file] = text.replace(old, new)
    return texts


def ran():
    limited = "ulimit -v 16000000; exec timeout --kill-after=10 300 cargo test -p device_app --lib --no-fail-fast"
    run = subprocess.run(["bash", "-c", limited], cwd="packages/device", capture_output=True, text=True, errors="replace")
    passed = len(re.findall(r"^test .* \.\.\. ok$", run.stdout, re.M))
    failed = re.findall(r"^test (\S+) \.\.\. FAILED$", run.stdout, re.M)
    return passed, failed, run


def run(part):
    broken = False
    for name, changes in PLANTS[part]:
        kept = {file: pathlib.Path(file).read_text() for file, _, _ in changes}
        for file, text in changed(changes).items():
            pathlib.Path(file).write_text(text)
        passed, failed, output = ran()
        for file, text in kept.items():
            pathlib.Path(file).write_text(text)

        if passed + len(failed) == 0:
            errors = [line for line in output.stderr.splitlines() if line.startswith("error")] or output.stderr.splitlines()[-8:]
            print(f"PLANT {name} -> DOES NOT BUILD\n" + "\n".join(errors[:8]), flush=True)
            broken = True
            continue
        if failed:
            verdict = f"caught, {len(failed)} of {passed + len(failed)} failed: {'; '.join(failed[:3])}"
        elif output.returncode != 0:
            verdict = f"caught, it ended with {output.returncode} after {passed} passed"
        else:
            verdict = f"lived, {passed} passed"
        print(f"PLANT {name} -> {verdict}", flush=True)
        broken |= not changes and output.returncode != 0
    sys.exit(broken)


if __name__ == "__main__":
    if sys.argv[1] == "check":
        for part, plants in PLANTS.items():
            for name, changes in plants:
                try:
                    changed(changes)
                except AssertionError as wrong:
                    print(name, wrong)
            print(part, len(plants) - 1)
    else:
        run(sys.argv[1])
