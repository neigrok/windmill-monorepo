import pathlib, re, shutil, subprocess, sys
import xml.etree.ElementTree as xml

ENGINE = "packages/device/crates/coach/src/turn.rs"
CARRIED = "packages/device/crates/app/src/coach_turn.rs"
TURNS = "apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt"

ANSWER_WAITS = """            showing = launch {
                delay(left.toLong())
                showing = null
                act { turn.showText() }
            }
"""

PLANTS = {
    "engine": [
        ("nothing in the engine", []),
        ("a show is not remembered", [(ENGINE, "                        self.has_new_text = false;\n                        self.shown_at = now;\n", "                        self.has_new_text = false;\n")]),
        ("the beginning of a round is not remembered", [(ENGINE, "        self.has_new_text = false;\n        self.shown_at = now;\n        self.is_round_counted", "        self.has_new_text = false;\n        self.is_round_counted")]),
        ("what an earlier process wrote is not remembered", [(ENGINE, "        self.recovered_before = Some(before);\n        self.shown_at = now;\n", "        self.recovered_before = Some(before);\n")]),
        ("words wait beside the end", [(ENGINE, "let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_));", "let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_) | Phase::Ending(_));")]),
        ("words wait after the end", [(ENGINE, "let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_));", "let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_) | Phase::Over(_));")]),
        ("no words wait while Coach works", [(ENGINE, "let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_));", "let is_growing = matches!(self.phase, Phase::Asking(_));")]),
        ("a time is named where nothing waits", [(ENGINE, "(is_growing && self.has_new_text).then_some", "is_growing.then_some")]),
        ("the time is a moment late", [(ENGINE, "is_some_and(|at| at <= now)", "is_some_and(|at| at < now)")]),
        ("the time is not kept", [(ENGINE, "self.shows_at().is_some_and(|at| at <= now)", "self.shows_at().is_some()")]),
        ("a step shows words before their time", [(ENGINE, "if has_text_to_show => {", "if self.has_new_text => {")]),
        ("words are shown for ever", [(ENGINE, "                        self.has_new_text = false;\n                        self.shown_at = now;\n", "                        self.shown_at = now;\n")]),
        ("words that a round wrote still wait", [(ENGINE, "        self.has_new_text = false;\n        self.shown_at = now;\n        self.is_round_counted", "        self.shown_at = now;\n        self.is_round_counted")]),
        ("ten seconds go by", [(CARRIED, "const SHOWN_EVERY_MS: u64 = 1000;", "const SHOWN_EVERY_MS: u64 = 10_000;")]),
        ("a tenth of a second goes by", [(CARRIED, "const SHOWN_EVERY_MS: u64 = 1000;", "const SHOWN_EVERY_MS: u64 = 100;")]),
        ("nobody is told of the time", [(CARRIED, "shows_at.map(|at| at.saturating_sub(now))", "shows_at.filter(|_| false).map(|at| at.saturating_sub(now))")]),
        ("nothing is shown at that time", [(CARRIED, "|standing, now| {\n            standing.show_text(now)\n        })", "|_, _| {})")]),
        ("bytes that come in time show nothing", [(CARRIED, "            CoachTurn::hear(standing, heard, now);\n            standing.show_text(now);\n", "            CoachTurn::hear(standing, heard, now);\n")]),
    ],
    "app": [
        ("nothing in the app", []),
        ("nobody shows the words that wait", [(TURNS, "                act { turn.showText() }\n", "")]),
        ("nobody waits", [(TURNS, ANSWER_WAITS, "")]),
        ("a second wait begins beside the first", [(TURNS, "            if (showing != null) return\n", "")]),
        ("only one wait a turn", [(TURNS, "                showing = null\n", "")]),
        ("a wait outlives the turn", [(TURNS, "            showing?.cancel()\n", "")]),
        ("the wait is over at once", [(TURNS, "delay(left.toLong())", "delay(1)")]),
        ("the wait takes twenty times as long", [(TURNS, "delay(left.toLong())", "delay(left.toLong() * 20)")]),
    ],
}


def changed(changes):
    texts = {}
    for file, old, new in changes:
        text = texts.get(file) or pathlib.Path(file).read_text()
        assert text.count(old) == 1, (file, old, text.count(old))
        texts[file] = text.replace(old, new)
    return texts


def ran_engine():
    passed, failed, output = 0, [], ""
    for chosen in ["-p device_coach --test turns", "-p device_testing --test coaching"]:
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


def ran_app():
    passed, failed = 0, []
    results = pathlib.Path("apps/android/app/build/test-results")
    shutil.rmtree(results, ignore_errors=True)
    chosen = "--tests '*CoachTurnsTest' --tests '*RoadmapCoachKeeperTest'"
    limited = f"ulimit -v 60000000; exec timeout --kill-after=10 1200 ./gradlew --no-daemon -q :app:testProbeUnitTest {chosen} --continue"
    output = subprocess.run(["bash", "-c", limited], cwd="apps/android", capture_output=True, text=True, errors="replace").stderr
    for file in results.rglob("*.xml"):
        for case in xml.parse(file).getroot().iter("testcase"):
            if case.find("failure") is None and case.find("error") is None:
                passed += 1
            else:
                failed.append(case.get("name"))
    return passed, failed, output


def run(part):
    broken = False
    for name, changes in PLANTS[part]:
        kept = {file: pathlib.Path(file).read_text() for file, _, _ in changes}
        for file, text in changed(changes).items():
            pathlib.Path(file).write_text(text)
        passed, failed, output = {"engine": ran_engine, "app": ran_app}[part]()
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
