import pathlib, re, subprocess, sys

TALK = "packages/device/crates/journal/src/talk/"
TAKE, TAKES, SESSION = TALK + "take.rs", TALK + "takes.rs", TALK + "session.rs"
RECOVERY, DESK, PASSAGE = TALK + "recovery.rs", TALK + "desk.rs", TALK + "passage.rs"
MARK, SAVE, PAUSE = TALK + "mark.rs", TALK + "spoken_save.rs", TALK + "pause_rule.rs"
EDIT, HELD = "packages/device/crates/journal/src/edit.rs", "packages/device/crates/journal/src/held.rs"

PLANTS = {
    "take": [
        ("nothing in the take", []),
        ("a take of eleven minutes", [(TAKE, "LONGEST: i64 = 600_000", "LONGEST: i64 = 660_000")]),
        ("a door waited for longer", [(TAKE, "OPEN_WAIT: i64 = 15_000", "OPEN_WAIT: i64 = 16_000")]),
        ("a bridge waited for longer", [(TAKE, "BRIDGE_WAIT: i64 = 10_000", "BRIDGE_WAIT: i64 = 11_000")]),
        ("four bridges", [(TAKE, "MOST_BRIDGES: usize = 3", "MOST_BRIDGES: usize = 4")]),
        ("a bridge tried again later", [(TAKE, "BRIDGE_RETRY: i64 = 2_000", "BRIDGE_RETRY: i64 = 3_000")]),
        ("last words waited for longer", [(TAKE, "END_WAIT: i64 = 15_000", "END_WAIT: i64 = 20_000")]),
        ("a day to its very end", [(TAKE, "DAY_MARGIN: i64 = 5_000", "DAY_MARGIN: i64 = 0")]),
        ("a take at the last instant of its day", [(TAKE, "if at >= self.last_end_at()", "if at > self.last_end_at()")]),
        ("a take on a page without room", [(TAKE, "(!has_room).then_some(EndCause::PageFull)", "(!has_room && opening.is_empty()).then_some(EndCause::PageFull)")]),
        ("room for the opening alone", [(TAKE, "opening.len() < Page::MAX_BODY_BYTES", "opening.len() <= Page::MAX_BODY_BYTES")]),
        ("the day counted by the world's clock", [(TAKE, "- i64::from(self.offset_seconds) * 1_000", "- i64::from(self.offset_seconds) * 0")]),
        ("a check comes to a take that ended", [(TAKE, "self.opening == Opening::Quick && self.sessions.is_empty() && !self.has_ended()", "self.opening == Opening::Quick && self.sessions.is_empty()")]),
        ("a check comes to a slow take", [(TAKE, "self.opening == Opening::Quick && self.sessions.is_empty() && !self.has_ended()", "self.sessions.is_empty() && !self.has_ended()")]),
        ("a quick take keeps the page of its touch", [(TAKE, "        self.read_page(desk.held());\n        match self.refusal(at)", "        match self.refusal(at)")]),
        ("the first door leaves no mark", [(TAKE, "        desk.save(SpokenSave::mark_alone(self.day, Some(self.mark())));\n    }\n\n    // False where", "    }\n\n    // False where")]),
        ("the microphone stays open", [(TAKE, "        if self.is_microphone_open {\n            desk.close_microphone();\n        }\n        self.is_microphone_open = false;", "        if self.is_microphone_open && desk.held().text().is_empty() {\n            desk.close_microphone();\n        }\n        self.is_microphone_open = false;")]),
        ("frames after the microphone closed", [(TAKE, "        if !self.is_microphone_open {\n            return;\n        }\n\n        self.captured += 1;", "        self.captured += 1;")]),
        ("a take that came to nothing keeps its microphone", [(TAKE, "        self.close_microphone(desk);\n        if self.kept.is_end_owed {", "        if self.kept.is_end_owed {")]),
        ("a take that came to nothing keeps its mark", [(TAKE, "            desk.save(SpokenSave::mark_alone(self.day, None));\n        }\n        self.stop(cause, code);", "        }\n        self.stop(cause, code);")]),
        ("a take that came to nothing keeps its door", [(TAKE, "        if self.has_sessions() {\n            self.close_door(desk);\n", "        if self.has_sessions() {\n")]),
        ("the person ended what the service refused", [(TAKE, "            self.cause = None;\n        }\n        self.kept = Kept::default();", "        }\n        self.kept = Kept::default();")]),
        ("the last cause wins", [(TAKE, "self.cause = self.cause.or(Some(cause));", "self.cause = Some(cause);")]),
        ("the first code wins", [(TAKE, "self.code = code.or(self.code);", "self.code = self.code.or(code);")]),
        ("a page whose words are gone keeps them", [(TAKE, "None if self.written != self.found => Some(self.found.clone()),", "None if self.written != self.found => None,")]),
        ("the source stays what it was", [(TAKE, "ok()?.with_source(Source::Spoken))", "ok()?)")]),
        ("a full page takes the last turn", [(TAKE, "true => session.words_on_full_page(),", "true => session.words(),")]),
        ("a page lit though another hand wrote it", [(TAKE, "passage.range_in(self.left.as_str()).filter(|_| is_as_written)", "passage.range_in(self.left.as_str()).filter(|_| is_as_written || self.has_ended())")]),
        ("a quick take kept as long as a slow one", [(TAKE, "Opening::Quick => Take::BRIDGE_WAIT,", "Opening::Quick => Take::OPEN_WAIT,")]),
        ("last words waited for over midnight", [(TAKE, "end_wait.map(|end| end.min(self.day_ends_at()))", "end_wait")]),
        ("a take that ends is ended again", [(TAKE, "            TakePhase::Ending => false,\n", "            TakePhase::Ending => true,\n")]),
        ("frames sent before the service listens", [(TAKE, "if self.phase == TakePhase::Listening {\n            return self.send(frame, desk);", "if self.phase != TakePhase::Bridging {\n            return self.send(frame, desk);")]),
        ("a pause is never settled", [(TAKE, "if last.is_some_and(|session| session.commits_after(frame.energy))", "if last.is_some_and(|session| session.commits_after(frame.energy) && frame.number == 0)")]),
        ("an earlier session is heard", [(TAKE, "if self.has_ended() || !is_last {", "if self.has_ended() {")]),
        ("a take that ended hears on", [(TAKE, "if self.has_ended() || !is_last {", "if !is_last {")]),
        ("a session begins twice", [(TAKE, "        if session.has_started() {\n            return self.break_off(desk);\n        }\n", "")]),
        ("what was kept is lost", [(TAKE, "        for frame in kept.frames {\n            self.send(frame, desk);\n        }\n        match kept.is_end_owed", "        match kept.is_end_owed")]),
        ("the end that was owed is forgotten", [(TAKE, "            true => self.send_end(at, desk),\n            false => self.phase = TakePhase::Listening,", "            true | false => self.phase = TakePhase::Listening,")]),
        ("the bridge goes on after it stands", [(TAKE, "        session.start();\n        self.bridge = None;\n", "        session.start();\n")]),
        ("a full page ends no take", [(TAKE, "                self.is_page_full = true;\n                self.end(at, EndCause::PageFull, desk);", "                self.is_page_full = true;")]),
        ("a provider's failure ends a take", [(TAKE, "if is_failure && self.phase == TakePhase::Listening", "if is_failure && self.phase == TakePhase::Bridging")]),
        ("last words without room are placed", [(TAKE, "self.session(call).filter(|_| !has_room)", "self.session(call).filter(|_| !has_room && self.is_page_full)")]),
        ("another call ends the bridge", [(TAKE, "Some(bridge) if code == Some(another_call) =>", "Some(bridge) if code != Some(another_call) && bridge.retry_at.is_some() =>")]),
        ("a refused bridge leaves its session waiting", [(TAKE, "            session.give_up();\n        }\n\n        self.blame(EndCause::Bridge, code);", "        }\n\n        self.blame(EndCause::Bridge, code);")]),
        ("a broken service keeps its door", [(TAKE, "            desk.close_door(session.call());\n        }\n        self.lose_last();\n        self.blame(EndCause::Defect, None);", "        }\n        self.lose_last();\n        self.blame(EndCause::Defect, None);")]),
        ("a lost session's words are not asked for", [(TAKE, "        desk.read_result(lost);\n", "")]),
        ("a bridge opens without a mark", [(TAKE, "        desk.read_result(lost);\n        desk.save(SpokenSave::mark_alone(self.day, Some(self.mark())));", "        desk.read_result(lost);")]),
        ("each bridge has its own ten seconds", [(TAKE, "ends_at: ends_at.unwrap_or(at.plus_millis(Take::BRIDGE_WAIT))", "ends_at: at.plus_millis(Take::BRIDGE_WAIT)")]),
        ("a loss after the end opens a bridge", [(TAKE, "        if self.end_sent_at.is_some() {\n            return self.finish(desk);\n        }\n", "")]),
        ("a phone that is left waits for its door", [(TAKE, "if cause == EndCause::LeftFront && !self.has_started()", "if cause == EndCause::LeftFront && self.captured > 0 && !self.has_started()")]),
        ("a phone that is left still bridges", [(TAKE, "if cause == EndCause::LeftFront && self.bridge.is_some()", "if cause == EndCause::LeftFront && self.bridge.is_some() && self.has_ended()")]),
        ("a silent touch is sent", [(TAKE, "if self.phase == TakePhase::Connecting && !PauseRule::finds_speech(&kept)", "if self.phase == TakePhase::Bridging && !PauseRule::finds_speech(&kept)")]),
        ("the end closes no microphone", [(TAKE, "        self.blame(cause, None);\n        self.close_microphone(desk);\n        self.phase = TakePhase::Ending;", "        self.blame(cause, None);\n        self.phase = TakePhase::Ending;")]),
        ("the mark stays though all answered", [(TAKE, "Some(writing) => self.save(writing, is_all_answered, desk),", "Some(writing) => self.save(writing, false, desk),")]),
        ("the mark goes though one has not answered", [(TAKE, "Some(writing) => self.save(writing, is_all_answered, desk),", "Some(writing) => self.save(writing, true, desk),")]),
        ("no Undo", [(TAKE, "        self.offer = Some(self.undo());\n    }\n\n    fn come_to_rest", "    }\n\n    fn come_to_rest")]),
        ("unsettled words are lost at the end", [(TAKE, "        for session in &mut self.sessions {\n            session.take_as_heard();\n        }\n", "")]),
        ("a lost session answered with nothing waits on", [(TAKE, "            session.give_up();\n            session.take_as_heard();\n", "            session.take_as_heard();\n")]),
        ("a take crosses midnight", [(TAKE, "        self.blame(EndCause::DayEnd, None);\n        if self.phase == TakePhase::Listening {\n            desk.send_end();\n        }\n        self.close_door(desk);", "        self.blame(EndCause::DayEnd, None);\n        if self.phase == TakePhase::Listening {\n            desk.send_end();\n        }")]),
        ("a save that was lost is believed", [(TAKE, "            self.written = stored.written;\n            self.has_written = stored.has_written;\n", "")]),
        ("a take that wrote nothing keeps an old page", [(TAKE, "        if !self.has_written {\n            self.read_page(held);\n        }\n", "")]),
    ],
    "rest": [
        ("nothing in the rest", []),
        ("deadlines come after the input", [(TAKES, "        self.meet_deadlines(now.at(), &mut desk);\n        self.hand(input, now, &mut desk);\n", "        self.hand(input, now, &mut desk);\n        self.meet_deadlines(now.at(), &mut desk);\n")]),
        ("the clock of the press stays", [(TAKES, "            take.keep_offset(now.offset_seconds());\n", "            take.keep_offset(0 * now.offset_seconds());\n")]),
        ("a recovery comes before a take", [(TAKES, "if recovery < take =>", "if recovery <= take =>")]),
        ("nothing is due at its very instant", [(TAKES, "due.at() <= until", "due.at() < until")]),
        ("a take without a session keeps the room", [(TAKES, "if take.has_ended() && !take.has_sessions() && is_reading {", "if take.has_ended() && take.has_sessions() && is_reading {")]),
        ("an Undo comes back over another page", [(TAKES, "        if has_returned && !is_over {\n            self.offer = None;\n        }\n", "")]),
        ("a recovery reads by the mark that was lost", [(TAKES, "Some(mark) if reading.reads_by(&mark) => reading.read_by(mark),", "Some(mark) if reading.reads_by(&mark) => {}")]),
        ("a recovery never begins again", [(TAKES, "Some(_) | None => *reading = reading.begun_again(at, desk),", "Some(_) | None => {}")]),
        ("yesterday's Undo", [(TAKES, "self.offer.take().filter(|offer| offer.found().day() == today)", "self.offer.take()")]),
        ("a second press begins a second take", [(TAKES, "        if self.take.as_ref().is_some_and(|take| !take.has_ended()) {\n            return;\n        }\n\n        let take = Take::new", "        let take = Take::new")]),
        ("a refused press hides a recovery", [(TAKES, "        if has_ended && self.shown == Some(Part::Recovery) {\n            return;\n        }\n", "")]),
        ("an old Undo beside a new take", [(TAKES, "        self.offer = None;\n        if let Some(recovery) = self.recovery.as_mut()", "        if let Some(recovery) = self.recovery.as_mut()")]),
        ("a recovery writes into a new take", [(TAKES, "            recovery.end(RecoveryCause::Press);\n", "")]),
        ("frames at one instant", [(TAKES, "            at = at.plus_millis(Take::FRAME);\n", "")]),
        ("the Undo of a take stands over the old page", [(TAKES, "                offer.move_over(page);\n", "")]),
        ("a recovery while a take runs", [(TAKES, "if is_running || is_reading || is_nothing_left {", "if is_reading || is_nothing_left {")]),
        ("a recovery begins twice", [(TAKES, "if is_running || is_reading || is_nothing_left {", "if is_running || is_nothing_left {")]),
        ("a recovery of nothing", [(TAKES, "if is_running || is_reading || is_nothing_left {", "if is_running || is_reading {")]),
        ("an Undo over another hand's page", [(TAKES, "        if !offer.is_over(desk.held()) {\n            return;\n        }\n", ""), (SAVE, "digest == PageDigest::new(held.text())", "digest == digest || held.text().is_empty()")]),
        ("an Undo leaves a recovery reading", [(TAKES, "            recovery.end(RecoveryCause::Undo);\n", "")]),
        ("a settled turn grows", [(SESSION, "            Some(turn) if turn.is_settled => {}\n", "")]),
        ("turns in the order they came", [(SESSION, "        let place = self.turns.partition_point(|earlier| earlier.number < turn.number);\n        self.turns.insert(place, turn);", "        self.turns.push(turn);")]),
        ("a saved turn is shown unsettled", [(SESSION, "let is_stored = turn.is_settled && self.stored.turns.contains(&turn.number);", "let is_stored = turn.is_settled && self.stored.turns.is_empty();")]),
        ("a turn the store lost is shown settled", [(SESSION, "let is_stored = turn.is_settled && self.stored.turns.contains(&turn.number);", "let is_stored = turn.is_settled;")]),
        ("last words are shown settled at once", [(SESSION, "SpokenWords::new(words.clone(), self.stored.has_last_words)", "SpokenWords::new(words.clone(), true)")]),
        ("a session is heard after its loss", [(SESSION, "!self.is_lost && self.last_words.is_none()", "self.last_words.is_none()")]),
        ("a session is heard after its last words", [(SESSION, "!self.is_lost && self.last_words.is_none()", "!self.is_lost")]),
        ("a turn without a word is counted", [(SESSION, ".filter(|turn| Document::is_writing(turn.words.as_str())).count()", ".filter(|turn| turn.number > 0).count()")]),
        ("a session is heard from at its door alone", [(SESSION, "        self.heard_at = at;\n", "        self.heard_at = self.heard_at.max(at.min(self.heard_at));\n")]),
        ("a full page counts the words it has no room for", [(SESSION, "SpokenWords::new(self.stored.words.clone(), true)]", "SpokenWords::new(self.stored.words.clone(), false)]")]),
        ("a result asked for again too soon", [(RECOVERY, "AGAIN_AFTER: i64 = 5_000", "AGAIN_AFTER: i64 = 4_000")]),
        ("a recovery that never gives up", [(RECOVERY, "GIVEN_UP_AFTER: i64 = 600_000", "GIVEN_UP_AFTER: i64 = 6_000_000")]),
        ("gone is gone at once", [(RECOVERY, "            LiveResult::Gone => {\n                awaited.was_gone = true;\n                ReadWords::AskedAgain\n            }", "            LiveResult::Gone => ReadWords::AsHeard,")]),
        ("gone is asked for without an end", [(RECOVERY, "LiveResult::Gone if awaited.was_gone => ReadWords::AsHeard", "LiveResult::Gone if awaited.was_gone => ReadWords::AskedAgain")]),
        ("an unknown call is asked for again", [(RECOVERY, "LiveResult::Unknown => ReadWords::AsHeard", "LiveResult::Unknown => ReadWords::AskedAgain")]),
        ("a call that is open has no words", [(RECOVERY, "LiveResult::Open | LiveResult::Unread => ReadWords::AskedAgain", "LiveResult::Open | LiveResult::Unread => ReadWords::AsHeard")]),
        ("a mark of another day is read", [(RECOVERY, "if !is_of_today || mark.sessions().is_empty() || is_misfit {", "if mark.sessions().is_empty() || is_misfit {")]),
        ("a mark that fits no page is read", [(RECOVERY, "if !is_of_today || mark.sessions().is_empty() || is_misfit {", "if !is_of_today || mark.sessions().is_empty() {")]),
        ("a mark of nothing is read", [(RECOVERY, "if !is_of_today || mark.sessions().is_empty() || is_misfit {", "if !is_of_today || is_misfit {")]),
        ("what is given up is asked for", [(RECOVERY, "at < TakeRecovery::given_up_at(session.heard_at())", "at <= TakeRecovery::given_up_at(session.heard_at())")]),
        ("an answer on its way is asked for twice", [(RECOVERY, "            if !asked.is_on_its_way(session.call()) {\n                desk.read_result(session.call());\n            }", "            desk.read_result(session.call());")]),
        ("the mark stays after a recovery", [(RECOVERY, "        desk.save(SpokenSave::mark_alone(desk.held().page().day(), None));\n        self.end(RecoveryCause::Recovered);", "        self.end(RecoveryCause::Recovered);")]),
        ("a recovery goes on after midnight", [(RECOVERY, "if self.is_reading() && is_past {", "if self.is_reading() && is_past && self.answered > 0 {")]),
        ("a recovery writes over another hand's page", [(RECOVERY, "        if PageDigest::new(text) != mark.page_digest() {\n            return None;\n        }\n", ""), (RECOVERY, "        Some(save.only_over(mark.page_digest()))", "        Some(save)")]),
        ("a misfit found by an answer keeps its mark", [(RECOVERY, "        if TakeRecovery::misfits(mark, desk.held().text()) {\n            self.drop_mark(desk);\n            return None;\n        }\n", "")]),
        ("the mark names the page before the answer", [(RECOVERY, "mark.with_page(&page, &passage.saved_parts())", "mark.with_page(text, &passage.saved_parts())")]),
        ("a passage without a blank line", [(PASSAGE, 'BLANK_LINE: &\'static str = "\\n\\n"', 'BLANK_LINE: &\'static str = "\\n"')]),
        ("a passage read over other words", [(PASSAGE, "true => rest.is_empty(),", "true => rest.is_empty() || rest.starts_with(' '),")]),
        ("a page read whose take wrote nothing and another did", [(PASSAGE, "false => !Document::is_writing(rest),", "false => true,")]),
        ("a silent turn takes a space", [(PASSAGE, "settled.filter(|words| Document::is_writing(words)).collect()", "settled.collect()")]),
        ("unsettled words are saved", [(PASSAGE, "part.iter().filter(|spoken| spoken.is_settled)", "part.iter().filter(|spoken| spoken.is_settled || !spoken.words.as_str().is_empty())")]),
        ("a place counted in bytes", [(PASSAGE, "text.encode_utf16().count()", "text.len()")]),
        ("a place counted in characters", [(PASSAGE, "text.encode_utf16().count()", "text.chars().count()")]),
        ("a save the store took is taken back", [(DESK, "last_taken.map_or(0, |last| last + 1)", "last_taken.unwrap_or(0)")]),
        ("the first of two equal pages is the taken one", [(DESK, ".rposition(|left| left.holds_same(held))", ".position(|left| left.holds_same(held))")]),
        ("a door opened and closed in one step is opened", [(DESK, "let opened = self.opened.iter().filter(|call| !is_both(call)).cloned();", "let opened = self.opened.iter().cloned();")]),
        ("frames that do not follow join a run", [(DESK, "            && *last + 1 == frame\n", "            && *last < frame\n")]),
        ("a digest is printed", [(MARK, 'formatter.write_str("PageDigest")', 'write!(formatter, "{:x}", self.0)')]),
        ("a level is printed", [(PAUSE, 'formatter.write_str("Energy")', 'write!(formatter, "Energy({})", self.0)')]),
        ("a mark of any day is today's", [(MARK, "*self.day == day.text()", "self.day.len() == day.text().len()")]),
        ("a mark without a session's name", [(MARK, "CallId::new(session.get(\"callId\")?.as_str()?)?", "CallId::new(session.get(\"callId\")?.as_str()?).or(CallId::new(\"AAAAAAAAAAAAAAAAAAAAAA\"))?")]),
        ("a guarded save writes over anything", [(SAVE, "digest == PageDigest::new(held.text())", "digest == digest || held.text().is_empty()")]),
        ("spoken words that are gone delete the page", [(EDIT, "        let is_another_body = typed.document().body() != typed_over.document().body();\n        let has_words", "        let is_another_body = typed != typed_over;\n        let has_words")]),
        ("a save that waits is not joined here", [(HELD, "is_kept_by_phone || !self.refused.is_empty()", "is_kept_by_phone")]),
        ("a pause of six frames", [(PAUSE, "PAUSE_FRAMES: u32 = 7", "PAUSE_FRAMES: u32 = 6")]),
        ("a floor of nine blocks", [(PAUSE, "BLOCKS: usize = 10", "BLOCKS: usize = 9")]),
    ],
}


def changed(changes):
    texts = {}
    for file, old, new in changes:
        text = texts.get(file) or pathlib.Path(file).read_text()
        assert text.count(old) == 1, (file, old, text.count(old))
        texts[file] = text.replace(old, new)
    return texts


def ran():
    limited = "ulimit -v 16000000; exec timeout --kill-after=10 300 cargo test -p device_journal --no-fail-fast"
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
