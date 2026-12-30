import pathlib, re, subprocess, sys

PLANTS = {'rules': [('nothing in the rules', []),
           ('four bridges', [('packages/device/crates/journal/src/talk/take.rs', 'MOST_BRIDGES: usize = 3', 'MOST_BRIDGES: usize = 4')]),
           ('a take at the last instant of its day', [('packages/device/crates/journal/src/talk/take.rs', 'if at >= self.last_end_at()', 'if at > self.last_end_at()')]),
           ('a check comes to a take that ended',
            [('packages/device/crates/journal/src/talk/take.rs',
              'self.opening == Opening::Quick && self.sessions.is_empty() && !self.has_ended()',
              'self.opening == Opening::Quick && self.sessions.is_empty()')]),
           ('a check comes to a slow take',
            [('packages/device/crates/journal/src/talk/take.rs', 'self.opening == Opening::Quick && self.sessions.is_empty() && !self.has_ended()', 'self.sessions.is_empty() && !self.has_ended()')]),
           ('a quick take keeps the page of its touch',
            [('packages/device/crates/journal/src/talk/take.rs', '        self.read_page(desk.held());\n        match self.refusal(at)', '        match self.refusal(at)')]),
           ('the first code wins', [('packages/device/crates/journal/src/talk/take.rs', 'self.code = code.or(self.code);', 'self.code = self.code.or(code);')]),
           ('a full page takes the last turn', [('packages/device/crates/journal/src/talk/take.rs', 'true => session.words_on_full_page(),', 'true => session.words(),')]),
           ('an earlier session is heard', [('packages/device/crates/journal/src/talk/take.rs', 'if self.has_ended() || !is_last {', 'if self.has_ended() {')]),
           ('last words without room are placed',
            [('packages/device/crates/journal/src/talk/take.rs', 'self.session(call).filter(|_| !has_room)', 'self.session(call).filter(|_| !has_room && false)')]),
           ('a refused bridge leaves its session waiting',
            [('packages/device/crates/journal/src/talk/take.rs',
              '            session.give_up();\n        }\n\n        self.blame(EndCause::Bridge, code);',
              '        }\n\n        self.blame(EndCause::Bridge, code);')]),
           ('a loss after the end opens a bridge',
            [('packages/device/crates/journal/src/talk/take.rs', '        if self.end_sent_at.is_some() {\n            return self.finish(desk);\n        }\n', '')]),
           ('a phone that is left waits for its door',
            [('packages/device/crates/journal/src/talk/take.rs',
              'if cause == EndCause::LeftFront && !self.has_started()',
              'if cause == EndCause::LeftFront && self.captured > 0 && !self.has_started()')]),
           ('a lost session answered with nothing waits on',
            [('packages/device/crates/journal/src/talk/take.rs', '            session.give_up();\n            session.take_as_heard();\n', '            session.take_as_heard();\n')]),
           ('a recovery comes before a take', [('packages/device/crates/journal/src/talk/takes.rs', 'if recovery < take =>', 'if recovery <= take =>')]),
           ('a recovery reads by the mark that was lost',
            [('packages/device/crates/journal/src/talk/takes.rs', 'Some(mark) if reading.reads_by(&mark) => reading.read_by(mark),', 'Some(mark) if reading.reads_by(&mark) => {}')]),
           ('a refused press hides a recovery',
            [('packages/device/crates/journal/src/talk/takes.rs', '        if has_ended && self.shown == Some(Part::Recovery) {\n            return;\n        }\n', '')]),
           ('last words are shown settled at once',
            [('packages/device/crates/journal/src/talk/session.rs', 'SpokenWords::new(words.clone(), self.stored.has_last_words)', 'SpokenWords::new(words.clone(), true)')]),
           ('a session is heard after its loss', [('packages/device/crates/journal/src/talk/session.rs', '!self.is_lost && self.last_words.is_none()', 'self.last_words.is_none()')]),
           ('a session is heard after its last words', [('packages/device/crates/journal/src/talk/session.rs', '!self.is_lost && self.last_words.is_none()', '!self.is_lost')]),
           ('a turn without a word is counted',
            [('packages/device/crates/journal/src/talk/session.rs', '.filter(|turn| Document::is_writing(turn.words.as_str())).count()', '.filter(|turn| turn.number > 0).count()')]),
           ('a full page counts the words it has no room for',
            [('packages/device/crates/journal/src/talk/session.rs', 'SpokenWords::new(self.stored.words.clone(), true)]', 'SpokenWords::new(self.stored.words.clone(), false)]')]),
           ('a misfit found by an answer keeps its mark',
            [('packages/device/crates/journal/src/talk/recovery.rs',
              '        if TakeRecovery::misfits(mark, desk.held().text()) {\n            self.drop_mark(desk);\n            return None;\n        }\n',
              '')]),
           ('a passage read over other words', [('packages/device/crates/journal/src/talk/passage.rs', 'true => rest.is_empty(),', "true => rest.is_empty() || rest.starts_with(' '),")]),
           ('a page read whose take wrote nothing and another did', [('packages/device/crates/journal/src/talk/passage.rs', 'false => !Document::is_writing(rest),', 'false => true,')]),
           ('the first of two equal pages is the taken one',
            [('packages/device/crates/journal/src/talk/desk.rs', '.rposition(|left| left.holds_same(held))', '.position(|left| left.holds_same(held))')]),
           ('frames that do not follow join a run', [('packages/device/crates/journal/src/talk/desk.rs', '            && *last + 1 == frame\n', '            && *last < frame\n')]),
           ('a digest is printed', [('packages/device/crates/journal/src/talk/mark.rs', 'formatter.write_str("PageDigest")', 'write!(formatter, "{:x}", self.0)')]),
           ("a mark without a session's name",
            [('packages/device/crates/journal/src/talk/mark.rs',
              'CallId::new(session.get("callId")?.as_str()?)?',
              'CallId::new(session.get("callId")?.as_str()?).or(CallId::new("AAAAAAAAAAAAAAAAAAAAAA"))?')]),
           ('spoken words that are gone delete the page',
            [('packages/device/crates/journal/src/edit.rs',
              '        let is_another_body = typed.document().body() != typed_over.document().body();\n        let has_words',
              '        let is_another_body = typed != typed_over;\n        let has_words')]),
           ('a save that waits is not joined here', [('packages/device/crates/journal/src/held.rs', 'is_kept_by_phone || !self.refused.is_empty()', 'is_kept_by_phone')])]}


def changed(changes):
    texts = {}
    for file, old, new in changes:
        text = texts.get(file) or pathlib.Path(file).read_text()
        assert text.count(old) == 1, (file, old, text.count(old))
        texts[file] = text.replace(old, new)
    return texts


def ran_engine():
    passed, failed, output = 0, [], ""
    for chosen in ["-p device_journal", "-p device_app --lib", "-p device_testing --test syncing talking"]:
        limited = f"ulimit -v 16000000; exec timeout --kill-after=10 1200 cargo test {chosen} --no-fail-fast"
        run = subprocess.run(["bash", "-c", limited], cwd="packages/device", capture_output=True, text=True, errors="replace")
        passed += len(re.findall(r"^test .* \.\.\. ok$", run.stdout, re.M))
        failed += re.findall(r"^test (\S+) \.\.\. FAILED$", run.stdout, re.M)
        if "error: could not compile" in run.stderr:
            return 0, [], run.stderr
        if run.returncode not in (0, 101):
            failed.append(f"it ended with {run.returncode}")
        output += run.stderr
    return passed, failed, output


def run(part):
    broken = False
    for name, changes in PLANTS[part]:
        kept = {file: pathlib.Path(file).read_text() for file, _, _ in changes}
        for file, text in changed(changes).items():
            pathlib.Path(file).write_text(text)
        passed, failed, output = ran_engine()
        for file, text in kept.items():
            pathlib.Path(file).write_text(text)

        if passed + len(failed) == 0:
            errors = [line for line in output.splitlines() if line.startswith(("error", "e: "))] or output.splitlines()[-8:]
            print(f"PLANT {name} -> DOES NOT BUILD, OR RAN TOO LONG\n" + "\n".join(errors[:8]), flush=True)
            broken = True
            continue
        verdict = f"caught, {len(failed)} of {passed + len(failed)} failed: {'; '.join(failed[:3])}" if failed else f"lived, {passed} passed"
        print(f"PLANT {name} -> {verdict}", flush=True)
        broken |= not changes and bool(failed)
    sys.exit(broken)


if __name__ == "__main__":
    if sys.argv[1] == "check":
        for part, plants in PLANTS.items():
            for name, changes in plants:
                changed(changes)
            print(part, len(plants) - 1)
    else:
        run(sys.argv[1])
