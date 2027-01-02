#!/usr/bin/env python3
from __future__ import annotations

import contextlib
import json
import os
import re
import runpy
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as xml
from abc import ABC, abstractmethod
from dataclasses import asdict, dataclass, field, replace
from enum import StrEnum
from functools import cache
from pathlib import Path
from statistics import median
from typing import ClassVar

JOBS = 4
SHORTEST_LIMIT = 120
LONGEST_FIRST_BUILD = 1500
LONGEST_QUOTE = 8000

# Of the 1,100 mistakes that were planted on 30 December 2026 about one in six lived.
LIKELY_TO_LIVE = 1 / 6


@dataclass(frozen=True)
class Outcome:
    passed: tuple[str, ...]
    failed: tuple[str, ...]
    code: int
    seconds: float
    said: str
    is_hung: bool = False
    is_built: bool = True

    @property
    def is_green(self) -> bool:
        return self.code == 0 and not self.is_hung

    def last_words(self) -> str:
        errors = [line for line in self.said.splitlines() if re.match(r"e: |error|\* What went wrong", line)]
        return "\n".join((errors or self.said.splitlines()[-8:])[:8])


# A suite, or some tests of it by their names. `minutes` is what they take once they are built, where that is much.
@dataclass(frozen=True)
class Tests(ABC):
    target: str
    folder: str
    minutes: float = field(default=0, compare=False)
    names: tuple[str, ...] = ()

    first_build: ClassVar[float]
    each: ClassVar[float]
    memory: ClassVar[int]

    @abstractmethod
    def command(self) -> list[str]: ...

    @abstractmethod
    def read(self, said: str, code: int, seconds: float) -> Outcome: ...

    # Ends what goes on after the command was killed.
    @abstractmethod
    def end_the_rest(self) -> None: ...

    @abstractmethod
    def is_in(self, name: str, source: str) -> bool: ...

    @abstractmethod
    def sources(self) -> str: ...

    # Those of it that an outcome names.
    @abstractmethod
    def these(self, ran: tuple[str, ...]) -> Tests: ...

    def only(self, *names: str) -> Tests:
        return replace(self, names=names, minutes=0)

    def suite(self) -> Tests:
        return replace(self, names=())

    def missing(self) -> list[str]:
        source = self.suite().sources()
        return [name for name in self.names if not self.is_in(name, source)]

    def unlike(self, ran: tuple[str, ...]) -> list[str]:
        return [name for name in self.names if not any(name in test for test in ran)]

    def run(self, limit: float) -> Outcome:
        started = time.monotonic()
        # A mistake may ask for memory without end, so no program gets more than this many KB of it.
        command = ["bash", "-c", f'ulimit -v {self.memory}; exec "$@"', "bash", *self.command()]
        # Into a file, since a daemon that outlives the command would hold a pipe open.
        with tempfile.TemporaryFile("w+", errors="replace") as output:
            process = subprocess.Popen(command, cwd=self.folder, stdout=output, stderr=output, start_new_session=True)
            is_hung = False
            try:
                process.wait(limit)
            except subprocess.TimeoutExpired:
                is_hung = True
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
                self.end_the_rest()
            output.seek(0)
            said = output.read()

        outcome = self.read(said, process.returncode, time.monotonic() - started)
        return replace(outcome, is_hung=is_hung)


# Cargo("-p device_app --lib", "packages/device")
@dataclass(frozen=True)
class Cargo(Tests):
    first_build = 1.5
    each = 0.2
    memory = 25_165_824

    def command(self) -> list[str]:
        return ["cargo", "test", "--locked", "--no-fail-fast", *shlex.split(self.target), "--", *self.names]

    def read(self, said: str, code: int, seconds: float) -> Outcome:
        ran = re.findall(r"^test (.+?) \.\.\. (ok|FAILED)$", said, re.M)
        return Outcome(
            passed=tuple(name for name, end in ran if end == "ok"),
            failed=tuple(name for name, end in ran if end == "FAILED"),
            code=code,
            seconds=seconds,
            said=said,
            is_built="error: could not compile" not in said,
        )

    def these(self, ran: tuple[str, ...]) -> Tests:
        return self.only(*ran)

    # Its test programs are of the command's own group.
    def end_the_rest(self) -> None:
        pass

    # The last part of a path names a test or its module: talk::desk::, or talk::desk::tests::a_press_…
    def is_in(self, name: str, source: str) -> bool:
        last = re.escape(name.removesuffix("::").split("::")[-1])
        module, test = rf"\bmod \w*{last}\b", rf"\bfn \w*{last}\w*\("
        return re.search(module if name.endswith("::") else f"{module}|{test}", source) is not None

    @cache
    def sources(self) -> str:
        files = (file for file in Path(self.folder).rglob("*.rs") if "target" not in file.parts)
        return "\n".join(file.read_text() for file in files)


# Gradle(":app:testProbeUnitTest"), and of it "TalkTest" or "TalkTest.the words of one test"
@dataclass(frozen=True)
class Gradle(Tests):
    folder: str = "apps/android"
    first_build = 5.5
    each = 0.5
    memory = 60_000_000

    def module(self) -> Path:
        return Path(self.folder, *self.target.split(":")[1:-1])

    def results(self) -> Path:
        return self.module() / "build/test-results" / self.target.split(":")[-1]

    def command(self) -> list[str]:
        shutil.rmtree(self.results(), ignore_errors=True)
        chosen = [part for name in self.names for part in ("--tests", f"*.{name}")]
        return ["./gradlew", "-q", "--continue", self.target, *chosen]

    def read(self, said: str, code: int, seconds: float) -> Outcome:
        cases = [case for file in sorted(self.results().glob("*.xml")) for case in xml.parse(file).getroot().iter("testcase")]
        named = [(f"{case.get('classname')}.{case.get('name')}", case) for case in cases]
        failed = [name for name, case in named if case.find("failure") is not None or case.find("error") is not None]
        return Outcome(
            passed=tuple(name for name, _ in named if name not in failed),
            failed=tuple(failed),
            code=code,
            seconds=seconds,
            said=said,
            is_built=code == 0 or bool(cases),
        )

    # An outcome names the package too, which no name of a list does.
    def these(self, ran: tuple[str, ...]) -> Tests:
        return self.only(*(".".join(name.split(".")[-2:]) for name in ran))

    # The daemon has a session of its own, and a test worker in an endless loop outlives even the daemon.
    def end_the_rest(self) -> None:
        with contextlib.suppress(subprocess.TimeoutExpired):
            subprocess.run(["./gradlew", "--stop"], cwd=self.folder, stdout=subprocess.DEVNULL, timeout=60)

        listed = subprocess.run(["ps", "-axww", "-o", "pid=,command="], capture_output=True, text=True, check=True).stdout
        for pid, command in (line.split(maxsplit=1) for line in listed.splitlines()):
            if "GradleWorkerMain" in command and f"{self.module().resolve()}/build/" in command:
                with contextlib.suppress(ProcessLookupError):
                    os.kill(int(pid), signal.SIGKILL)

    def is_in(self, name: str, source: str) -> bool:
        of_class, _, test = name.partition(".")
        has_test = not test or f"fun `{test}`" in source or f"fun {test}(" in source
        return has_test and re.search(rf"\bclass {of_class}\b", source) is not None

    @cache
    def sources(self) -> str:
        return "\n".join(file.read_text() for file in self.module().glob("src/*est*/**/*.kt"))


class NotThere(Exception):
    pass


# The tests named for it go first. `whole` decides once it lives there, and `harmless` says why nothing can catch it.
@dataclass(frozen=True)
class Mistake:
    name: str
    changes: tuple[tuple[str, str, str], ...]
    named: Tests
    whole: tuple[Tests, ...] = ()
    harmless: str | None = None

    def planted(self) -> dict[Path, str]:
        texts: dict[Path, str] = {}
        for name, now, then in self.changes:
            file = Path(name)
            if not file.exists():
                raise NotThere(f"there is no {name}")

            text = texts.get(file, file.read_text())
            if text.count(now) != 1:
                raise NotThere(f"{text.count(now)} times in {name}: {now.strip()[:80]}")
            if now == then:
                raise NotThere(f"nothing changes in {name}: {now.strip()[:80]}")
            texts[file] = text.replace(now, then)
        return texts

    def tests(self) -> list[Tests]:
        return list(dict.fromkeys((self.named, *self.whole)))

    # What has to be green with nothing planted: the tests that decide, and the named ones where they are no part of those.
    def first_tests(self) -> list[Tests]:
        is_part = any(tests.suite() == self.named.suite() for tests in self.whole)
        return list(self.whole) if is_part else [self.named, *self.whole]

    def minutes(self) -> float:
        return self.named.each + LIKELY_TO_LIVE * sum(tests.minutes for tests in self.tests())


class Verdict(StrEnum):
    CAUGHT = "caught"
    CAUGHT_ELSEWHERE = "caught by a test that was not named"
    HARMLESS = "lives, as the list says"
    NOT_HARMLESS = "caught, though the list says that nothing can"
    UNSTEADY = "lived, and a test that is unsteady failed once"
    LIVED = "lived"
    HUNG = "hung"
    NOT_BUILT = "did not build"
    NOT_THERE = "not there"
    NOT_TRIED = "not tried"

    @property
    def is_good(self) -> bool:
        return self in (Verdict.CAUGHT, Verdict.CAUGHT_ELSEWHERE, Verdict.HARMLESS)


@dataclass(frozen=True)
class Row:
    name: str
    verdict: Verdict
    why: str
    seconds: float = 0

    @classmethod
    def read(cls, row: dict) -> Row:
        return cls(**row | {"verdict": Verdict(row["verdict"])})

    def line(self) -> str:
        return f"{self.verdict:<9} {self.seconds / 60:4.1f} min  {self.name}" + (f" | {self.why}" if self.why else "")


# One job's part of the list.
class Share:
    def __init__(self, mistakes: list[Mistake]):
        self.mistakes = mistakes

    def first_tests(self) -> list[Tests]:
        return list(dict.fromkeys(tests for mistake in self.mistakes for tests in mistake.first_tests()))

    def minutes(self) -> float:
        first = self.first_tests()
        builds = {(type(tests), tests.folder): tests.first_build for tests in first}
        return sum(builds.values()) + sum(tests.minutes for tests in first) + sum(mistake.minutes() for mistake in self.mistakes)


class Trial:
    def __init__(self, mistakes: list[Mistake]):
        self.mistakes = mistakes

    @classmethod
    def read(cls, file: str) -> Trial:
        return cls(runpy.run_path(file)["MISTAKES"])

    # The list is laid end to end with those together that need the same suites, and cut where the longest piece is shortest.
    def shares(self) -> list[Share]:
        together = sorted(self.mistakes, key=lambda mistake: [(type(tests).__name__, tests.target) for tests in mistake.tests()])
        longest = Share(together).minutes() / JOBS
        while True:
            shares = [Share([])]
            for mistake in together:
                longer = Share([*shares[-1].mistakes, mistake])
                if shares[-1].mistakes and longer.minutes() > longest:
                    shares.append(Share([mistake]))
                else:
                    shares[-1] = longer
            if len(shares) <= JOBS:
                return shares + [Share([])] * (JOBS - len(shares))
            longest *= 1.02

    def wrong(self) -> list[str]:
        names = [mistake.name for mistake in self.mistakes]
        wrong = [f"{name}: named twice" for name in dict.fromkeys(names) if names.count(name) > 1]
        for mistake in self.mistakes:
            try:
                mistake.planted()
            except NotThere as why:
                wrong.append(f"{mistake.name}: {why}")
            wrong += [f"{mistake.name}: no test is named {name}" for tests in mistake.tests() for name in tests.missing()]
        return wrong


class Planter:
    def __init__(self, share: Share, report: Path, shortest_limit: float = SHORTEST_LIMIT):
        self.share = share
        self.report = report
        self.shortest_limit = shortest_limit
        self.rows: list[Row] = []
        self.usual: dict[tuple[Tests, bool], list[float]] = {}
        self.first: dict[Tests, Outcome] = {}

    def run(self) -> None:
        for tests in self.share.first_tests():
            outcome = tests.run(LONGEST_FIRST_BUILD)
            self.first[tests] = outcome
            print(f"as it is  {outcome.seconds / 60:4.1f} min  {tests.target}: {len(outcome.passed)} passed", flush=True)
            if not outcome.is_green:
                print(outcome.last_words(), flush=True)

        for mistake in self.share.mistakes:
            unfit = self.unfit(mistake)
            self.tell(Row(mistake.name, Verdict.NOT_TRIED, unfit) if unfit else self.tried(mistake))

    # Why its tests cannot tell this mistake from none.
    def unfit(self, mistake: Mistake) -> str | None:
        for tests in mistake.first_tests():
            outcome = self.first[tests]
            if not outcome.is_green:
                return f"{tests.target} is red with nothing planted: {', '.join(outcome.failed) or outcome.last_words()}"

        passed = [test for tests, outcome in self.first.items() if tests.suite() == mistake.named.suite() for test in outcome.passed]
        absent = mistake.named.unlike(tuple(passed))
        return f"{mistake.named.target} ran no test named {', '.join(absent)}" if absent else None

    def tried(self, mistake: Mistake) -> Row:
        try:
            planted = mistake.planted()
        except NotThere as why:
            return Row(mistake.name, Verdict.NOT_THERE, str(why))

        as_it_was = {file: file.read_text() for file in planted}
        try:
            for file, text in planted.items():
                file.write_text(text)
            return self.judged(mistake)
        finally:
            for file, text in as_it_was.items():
                file.write_text(text)

    def judged(self, mistake: Mistake) -> Row:
        seconds = 0.0
        unsteady: list[str] = []
        for tests in mistake.tests():
            outcome = tests.run(self.limit(tests))
            seconds += outcome.seconds
            if outcome.is_hung:
                return Row(mistake.name, Verdict.HUNG, f"{tests.target} was ended after {outcome.seconds / 60:.1f} min", seconds)
            if not outcome.is_built:
                return Row(mistake.name, Verdict.NOT_BUILT, outcome.last_words(), seconds)

            self.usual.setdefault((tests.suite(), bool(tests.names)), []).append(outcome.seconds)
            if outcome.is_green:
                continue

            # Nobody said that these tests see it, so they have to fail twice: one that is unsteady looks just like one that caught it.
            failed = outcome.failed
            if failed and (mistake.harmless or tests != mistake.named):
                those = tests.these(failed)
                again = those.run(self.limit(those))
                seconds += again.seconds
                failed = tuple(name for name in failed if name not in again.passed)
                if not failed:
                    print(outcome.said[-LONGEST_QUOTE:], flush=True)
                    unsteady += outcome.failed
                    continue

            by = ", ".join(failed[:2]) or f"the end of {tests.target} with {outcome.code}"
            more = f" and {len(failed) - 2} more" if len(failed) > 2 else ""
            if mistake.harmless:
                return Row(mistake.name, Verdict.NOT_HARMLESS, by + more, seconds)
            return Row(mistake.name, Verdict.CAUGHT if tests == mistake.named else Verdict.CAUGHT_ELSEWHERE, by + more, seconds)

        if unsteady:
            return Row(mistake.name, Verdict.UNSTEADY, ", ".join(unsteady), seconds)
        if mistake.harmless:
            return Row(mistake.name, Verdict.HARMLESS, mistake.harmless, seconds)
        return Row(mistake.name, Verdict.LIVED, "", seconds)

    # Until one has ended, only the first build says how long its tests may take.
    def limit(self, tests: Tests) -> float:
        first = max(outcome.seconds for ran, outcome in self.first.items() if ran.suite() == tests.suite())
        usual = self.usual.get((tests.suite(), bool(tests.names)), [first])
        return max(self.shortest_limit, 3 * median(usual))

    # Written anew after each, so that a job that is cut off leaves what it knows.
    def tell(self, row: Row) -> None:
        print(row.line(), flush=True)
        self.rows.append(row)
        self.report.write_text(json.dumps([asdict(row) for row in self.rows], ensure_ascii=False, indent=1))


# What the four jobs found, as one table.
class Table:
    def __init__(self, mistakes: list[Mistake], reports: Path):
        told = {row["name"]: Row.read(row) for file in sorted(reports.rglob("*.json")) for row in json.loads(file.read_text())}
        self.rows = [told.get(mistake.name, Row(mistake.name, Verdict.NOT_TRIED, "its job ended before")) for mistake in mistakes]

    def is_good(self) -> bool:
        return all(row.verdict.is_good for row in self.rows)

    def counted(self) -> str:
        found = [row.verdict for row in self.rows]
        return f"{len(found)} mistakes: " + ", ".join(f"{found.count(verdict)} {verdict}" for verdict in Verdict if verdict in found)

    def written(self) -> str:
        order = list(reversed(Verdict))
        rows = sorted(self.rows, key=lambda row: order.index(row.verdict))
        cells = [[row.name, row.verdict, row.why.replace("\n", " "), f"{row.seconds / 60:.1f}"] for row in rows]
        lines = [["Mistake", "", "By which test, or why", "Minutes"], ["---"] * 4, *cells]
        return "\n".join("| " + " | ".join(cell.replace("|", "\\|") for cell in line) + " |" for line in lines)


def main(args: list[str]) -> int:
    match args:
        case ["check", file]:
            trial = Trial.read(file)
            for wrong in (found := trial.wrong()):
                print(wrong)
            for share in trial.shares():
                print(f"{len(share.mistakes)} mistakes, about {share.minutes():.0f} min")
            return 1 if found else 0

        case ["plant", file, job]:
            if "GITHUB_ACTIONS" not in os.environ:
                print("mistakes.py: mistakes are planted on GitHub's machines alone")
                return 2
            Planter(Trial.read(file).shares()[int(job) - 1], Path(f"mistakes-{job}.json")).run()
            return 0

        case ["table", file, reports]:
            table = Table(Trial.read(file).mistakes, Path(reports))
            print(f"{table.written()}\n\n{table.counted()}")
            if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
                Path(summary).write_text(f"{table.counted()}\n\n{table.written()}\n")
            return 0 if table.is_good() else 1

        case _:
            print("mistakes.py check <list> | plant <list> <job of 1 to 4> | table <list> <folder of the reports>")
            return 2


if __name__ == "__main__":
    # A list imports what it needs from `mistakes`, and has to be given these classes and no copies of them.
    sys.modules["mistakes"] = sys.modules[__name__]
    sys.exit(main(sys.argv[1:]))
