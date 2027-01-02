import contextlib
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from mistakes import Cargo, Gradle, Mistake, Planter, Row, Share, Table, Trial, Verdict, main

# Each test of the two programs holds one line of the source, as real ones hold what the code does.
CARGO = """#!/usr/bin/env python3
import pathlib, sys, time
source = pathlib.Path("src/page.rs").read_text()
if "no code" in source:
    sys.exit("error: could not compile `page` (lib) due to 1 previous error")
if "wait forever" in source:
    time.sleep(60)
holds = {"page::tests::a_page_ends": "limit 10", "page::tests::a_page_begins": "first 1", "takes::a_take_is_kept": "keep yes"}
chosen = sys.argv[sys.argv.index("--") + 1:]
failed = False
for name, line in holds.items():
    if not chosen or any(word in name for word in chosen):
        is_kept = line in source
        if f"{line} at times" in source and not pathlib.Path("failed once").exists():
            pathlib.Path("failed once").touch()
            is_kept = False
        print(f"test {name} ... {'ok' if is_kept else 'FAILED'}")
        failed |= not is_kept
sys.exit(101 if failed else 0)
"""
GRADLEW = """#!/usr/bin/env python3
import os, pathlib, signal, subprocess, sys, time
if "--stop" in sys.argv:
    os.kill(int(pathlib.Path("daemon.pid").read_text()), signal.SIGKILL)
    sys.exit()
source = pathlib.Path("journal/src/main/Page.kt").read_text()
if "wait forever" in source:
    for name, main_class in {"daemon": "GradleDaemon", "worker": "GradleWorkerMain"}.items():
        command = [sys.executable, "-c", "import time; time.sleep(60)", main_class, str(pathlib.Path("journal/build/tmp").resolve())]
        pathlib.Path(f"{name}.pid").write_text(str(subprocess.Popen(command, start_new_session=True).pid))
    time.sleep(60)
if "no code" in source:
    sys.exit("e: Page.kt:1 Expecting an expression")
holds = {"a page opens": "opens", "a page closes": "closes"}
chosen = [name.removeprefix("*.PageTest").removeprefix(".") for name in sys.argv if name.startswith("*.")]
cases = {name: line in source for name, line in holds.items() if not chosen or "" in chosen or name in chosen}
if "a page closes" in cases and "closes at times" in source and not pathlib.Path("failed once").exists():
    pathlib.Path("failed once").touch()
    cases["a page closes"] = False
results = pathlib.Path("journal/build/test-results/testDebugUnitTest")
results.mkdir(parents=True)
written = "".join(f'<testcase classname="works.PageTest" name="{name}">{"" if holds else "<failure/>"}</testcase>' for name, holds in cases.items())
(results / "TEST-works.PageTest.xml").write_text(f"<testsuite>{written}</testsuite>")
sys.exit(0 if all(cases.values()) else 1)
"""

RUST, KOTLIN = "device/src/page.rs", "apps/android/journal/src/main/Page.kt"
PAGE = Cargo("-p page", "device")
JOURNAL = Gradle(":journal:testDebugUnitTest")


def is_running(pid: str) -> bool:
    state = subprocess.run(["ps", "-o", "stat=", "-p", pid], capture_output=True, text=True).stdout
    return state.strip() != "" and "Z" not in state


class PlantedMistakes(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        self.addCleanup(os.environ.update, PATH=os.environ["PATH"])
        os.chdir(folder.name)

        for name, text in {
            RUST: "limit 10\nfirst 1\nkeep yes\ncolour red\n",
            "device/src/tests.rs": "mod takes {\nfn a_page_ends() {\nfn a_page_begins() {\nfn a_take_is_kept() {\n",
            KOTLIN: "opens\ncloses\n",
            "apps/android/journal/src/test/PageTest.kt": "class PageTest {\n    fun `a page opens`() {\n    fun `a page closes`() {\n",
            "bin/cargo": CARGO,
            "apps/android/gradlew": GRADLEW,
        }.items():
            Path(name).parent.mkdir(parents=True, exist_ok=True)
            Path(name).write_text(text)
        for program in ("bin/cargo", "apps/android/gradlew"):
            Path(program).chmod(0o755)
        os.environ["PATH"] = f"{Path('bin').resolve()}:{os.environ['PATH']}"

    def found(self, mistakes: list[Mistake]) -> list[Row]:
        with contextlib.redirect_stdout(io.StringIO()):
            Planter(Share(mistakes), Path("mistakes-1.json"), shortest_limit=2).run()
        return Table(mistakes, Path()).rows

    def test_each_is_told_as_what_became_of_it(self):
        ends = PAGE.only("a_page_ends")
        opens = JOURNAL.only("PageTest.a page opens")
        rust, kotlin = Path(RUST).read_text(), Path(KOTLIN).read_text()

        rows = self.found([
            Mistake("a page of eleven", ((RUST, "limit 10", "limit 11"),), ends, (PAGE,)),
            Mistake("a page from nought", ((RUST, "first 1", "first 0"),), ends, (PAGE,)),
            Mistake("another colour", ((RUST, "colour red", "colour blue"),), ends, (PAGE,)),
            Mistake("a colour nobody sees", ((RUST, "colour red", "colour grey"),), ends, (PAGE,), harmless="nothing draws it"),
            Mistake("a page said to end anywhere", ((RUST, "limit 10", "limit 12"),), ends, (PAGE,), harmless="nobody counts"),
            Mistake("a take kept at times", ((RUST, "keep yes", "keep yes at times"),), ends, (PAGE,)),
            Mistake("a page waited for", ((RUST, "colour red", "wait forever"),), ends, (PAGE,)),
            Mistake("a page of nothing", ((RUST, "colour red", "no code"),), ends, (PAGE,)),
            Mistake("a line that went", ((RUST, "size 4", "size 5"),), ends, (PAGE,)),
            Mistake("a journal that stays shut", ((KOTLIN, "opens", "shut"),), opens, (JOURNAL,)),
            Mistake("a journal that stays open", ((KOTLIN, "closes", "open"),), opens, (JOURNAL,)),
            Mistake("a journal that closes at times", ((KOTLIN, "closes", "closes at times"),), opens, (JOURNAL,), harmless="nobody looks"),
            Mistake("a journal of nothing", ((KOTLIN, "opens", "no code"),), opens, (JOURNAL,)),
        ])

        self.assertEqual(
            [(row.name, row.verdict, row.why) for row in rows],
            [
                ("a page of eleven", Verdict.CAUGHT, "page::tests::a_page_ends"),
                ("a page from nought", Verdict.CAUGHT_ELSEWHERE, "page::tests::a_page_begins"),
                ("another colour", Verdict.LIVED, ""),
                ("a colour nobody sees", Verdict.HARMLESS, "nothing draws it"),
                ("a page said to end anywhere", Verdict.NOT_HARMLESS, "page::tests::a_page_ends"),
                ("a take kept at times", Verdict.UNSTEADY, "takes::a_take_is_kept"),
                ("a page waited for", Verdict.HUNG, "-p page was ended after 0.0 min"),
                ("a page of nothing", Verdict.NOT_BUILT, "error: could not compile `page` (lib) due to 1 previous error"),
                ("a line that went", Verdict.NOT_THERE, "0 times in device/src/page.rs: size 4"),
                ("a journal that stays shut", Verdict.CAUGHT, "works.PageTest.a page opens"),
                ("a journal that stays open", Verdict.CAUGHT_ELSEWHERE, "works.PageTest.a page closes"),
                ("a journal that closes at times", Verdict.UNSTEADY, "works.PageTest.a page closes"),
                ("a journal of nothing", Verdict.NOT_BUILT, "e: Page.kt:1 Expecting an expression"),
            ],
        )
        self.assertEqual((Path(RUST).read_text(), Path(KOTLIN).read_text()), (rust, kotlin))

    def test_what_a_hung_gradle_leaves_behind_is_ended_and_no_worker_of_another_folder(self):
        sleeps = [sys.executable, "-c", "import time; time.sleep(60)", "GradleWorkerMain"]
        stranger = subprocess.Popen([*sleeps, "/another/apps/android/journal/build/tmp"])
        self.addCleanup(stranger.wait)
        self.addCleanup(stranger.kill)
        opens = JOURNAL.only("PageTest.a page opens")

        rows = self.found([
            Mistake("a journal waited for", ((KOTLIN, "opens", "wait forever"),), opens),
            Mistake("a journal that stays shut", ((KOTLIN, "opens", "shut"),), opens),
        ])

        self.assertEqual([row.verdict for row in rows], [Verdict.HUNG, Verdict.CAUGHT])
        left = [Path("apps/android", f"{name}.pid").read_text() for name in ("daemon", "worker")]
        self.assertEqual([is_running(pid) for pid in (*left, str(stranger.pid))], [False, False, True])

    def test_a_mistake_is_not_tried_where_its_own_tests_are_red_or_missing_as_it_is(self):
        Path(RUST).write_text("limit 9\nfirst 1\nkeep yes\ncolour red\n")
        begins, takes = PAGE.only("a_page_begins"), PAGE.only("takes::a_take_is_lost")

        rows = self.found([
            Mistake("a page from nought", ((RUST, "first 1", "first 0"),), begins),
            Mistake("another colour", ((RUST, "colour red", "colour blue"),), begins, (PAGE,)),
            Mistake("a take that is lost", ((RUST, "keep yes", "keep no"),), takes),
            Mistake("a journal that stays shut", ((KOTLIN, "opens", "shut"),), JOURNAL),
        ])

        self.assertEqual(
            [(row.verdict, row.why) for row in rows],
            [
                (Verdict.CAUGHT, "page::tests::a_page_begins"),
                (Verdict.NOT_TRIED, "-p page is red with nothing planted: page::tests::a_page_ends"),
                (Verdict.NOT_TRIED, "-p page ran no test named takes::a_take_is_lost"),
                (Verdict.CAUGHT, "works.PageTest.a page opens"),
            ],
        )

    def test_the_check_before_the_push_names_what_is_wrong(self):
        Path("list.py").write_text(
            "from mistakes import Cargo, Gradle, Mistake\n"
            "PAGE, JOURNAL = Cargo('-p page', 'device'), Gradle(':journal:testDebugUnitTest')\n"
            f"RUST = {RUST!r}\n"
            "MISTAKES = [\n"
            "    Mistake('all is well', ((RUST, 'limit 10', 'limit 11'),), PAGE.only('page::tests::a_page_ends', 'takes::')),\n"
            "    Mistake('two of it', ((RUST, 'e', 'a'),), PAGE.only('a_page_goes', 'a_page_ends::')),\n"
            "    Mistake('two of it', ((RUST, 'first 1', 'first 1'),), JOURNAL.only('PageTest.a page opens', 'PageTest.a page burns')),\n"
            "    Mistake('no such file', (('device/src/gone.rs', 'a', 'b'),), JOURNAL.only('BookTest')),\n"
            "]\n"
        )

        with contextlib.redirect_stdout(io.StringIO()) as said:
            ended = main(["check", "list.py"])

        self.assertEqual(
            said.getvalue().splitlines(),
            [
                "two of it: named twice",
                "two of it: 4 times in device/src/page.rs: e",
                "two of it: no test is named a_page_goes",
                "two of it: no test is named a_page_ends::",
                "two of it: nothing changes in device/src/page.rs: first 1",
                "two of it: no test is named PageTest.a page burns",
                "no such file: there is no device/src/gone.rs",
                "no such file: no test is named BookTest",
                "2 mistakes, about 2 min",
                "1 mistakes, about 6 min",
                "1 mistakes, about 6 min",
                "0 mistakes, about 0 min",
            ],
        )
        self.assertEqual(ended, 1)

    def test_four_jobs_end_at_about_the_same_time_and_each_builds_as_little_as_it_can(self):
        slow = Cargo("-p slow", "device", minutes=5)
        rust = [Mistake(f"rust {n}", ((RUST, "a", "b"),), PAGE) for n in range(60)]
        kotlin = [Mistake(f"kotlin {n}", ((KOTLIN, "a", "b"),), JOURNAL) for n in range(60)]
        whole = [Mistake(f"slow {n}", ((RUST, "a", "b"),), PAGE, (slow,)) for n in range(12)]

        shares = Trial(kotlin + whole + rust).shares()

        self.assertEqual(
            [(sorted({mistake.name.split()[0] for mistake in share.mistakes}), len(share.mistakes), round(share.minutes())) for share in shares],
            [(["rust", "slow"], 62, 21), (["slow"], 10, 17), (["kotlin"], 30, 20), (["kotlin"], 30, 20)],
        )

    def test_a_run_is_red_over_whatever_was_not_caught(self):
        Path("list.py").write_text(
            "from mistakes import Cargo, Mistake\n"
            "PAGE = Cargo('-p page', 'device')\n"
            "MISTAKES = [Mistake(name, (('a', 'b', 'c'),), PAGE) for name in ('a page of eleven', 'another colour', 'a page | of nothing')]\n"
        )
        Path("reports/one").mkdir(parents=True)
        caught = {"name": "a page of eleven", "verdict": "caught", "why": "a_page_ends", "seconds": 30}

        Path("reports/one/mistakes-1.json").write_text(json.dumps([caught, caught | {"name": "another colour", "verdict": "lived", "why": ""}]))
        with contextlib.redirect_stdout(io.StringIO()) as said:
            ended = main(["table", "list.py", "reports"])
        self.assertEqual(
            said.getvalue(),
            "| Mistake |  | By which test, or why | Minutes |\n"
            "| --- | --- | --- | --- |\n"
            "| a page \\| of nothing | not tried | its job ended before | 0.0 |\n"
            "| another colour | lived |  | 0.5 |\n"
            "| a page of eleven | caught | a_page_ends | 0.5 |\n"
            "\n"
            "3 mistakes: 1 caught, 1 lived, 1 not tried\n",
        )
        self.assertEqual(ended, 1)

        names = ["a page of eleven", "another colour", "a page | of nothing"]
        Path("reports/one/mistakes-1.json").write_text(json.dumps([caught | {"name": name} for name in names]))
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(main(["table", "list.py", "reports"]), 0)

    def test_nothing_is_planted_on_a_machine_of_ours(self):
        self.addCleanup(os.environ.update, {name: os.environ[name] for name in ("GITHUB_ACTIONS",) if name in os.environ})
        os.environ.pop("GITHUB_ACTIONS", None)

        with contextlib.redirect_stdout(io.StringIO()) as said:
            ended = main(["plant", "list.py", "1"])

        self.assertEqual((said.getvalue(), ended), ("mistakes.py: mistakes are planted on GitHub's machines alone\n", 2))


if __name__ == "__main__":
    unittest.main()
