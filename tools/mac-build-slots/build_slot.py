#!/usr/bin/env python3
from __future__ import annotations

import contextlib
import fcntl
import json
import os
import re
import signal
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path
from statistics import median
from typing import IO

SLOT_COUNT = 3
WORKERS = 3
WEEK = 7 * 24 * 3600
HELD = "BUILD_SLOT_HELD"
STOP_SIGNALS = (signal.SIGHUP, signal.SIGINT, signal.SIGTERM, signal.SIGALRM)


class GaveUp(Exception):
    def __init__(self, signum: int):
        self.signum = signum


@dataclass(frozen=True)
class Tool:
    heavy_words: tuple[str, ...]
    worker_flags: tuple[str, ...]
    worker_variables: tuple[str, ...] = ()

    def heavy_word(self, args: list[str]) -> str | None:
        own = args[: args.index("--")] if "--" in args else args
        return next((arg for arg in own if arg in self.heavy_words), None)

    def capped(self, args: list[str]) -> list[str]:
        end = args.index("--") if "--" in args else len(args)
        counted = re.compile(rf"((?:{'|'.join(self.worker_flags)})=?)?(\d+)")

        capped: list[str] = []
        names_workers = False
        for arg in args[:end]:
            count = counted.fullmatch(arg)
            follows_flag = bool(capped) and capped[-1] in self.worker_flags
            if count and (count[1] or follows_flag):
                arg = f"{count[1] or ''}{min(int(count[2]), WORKERS)}"
                names_workers = True
            capped.append(arg)

        heavy_word = self.heavy_word(capped)
        if heavy_word and not names_workers and not self.worker_variables:
            after = capped.index(heavy_word) + 1
            capped[after:after] = [self.worker_flags[0], str(WORKERS)]

        return capped + args[end:]

    def environment(self) -> dict[str, str]:
        return {name: str(WORKERS) for name in self.worker_variables} | dict(os.environ)


# `cargo run` keeps its worker limit but takes no slot: what it starts may be a server that runs for days.
TOOLS = {
    "cargo": Tool(
        heavy_words=(
            *("build", "b", "check", "c", "clippy", "test", "t", "bench", "doc", "d"),
            *("rustc", "rustdoc", "install", "fix", "mutants", "nextest", "miri"),
        ),
        worker_flags=("-j", "--jobs"),
        worker_variables=("CARGO_BUILD_JOBS", "RUST_TEST_THREADS"),
    ),
    "cmake": Tool(
        heavy_words=("--build",),
        worker_flags=("-j", "--parallel"),
        worker_variables=("CMAKE_BUILD_PARALLEL_LEVEL",),
    ),
    "swift": Tool(
        heavy_words=("build", "test", "run"),
        worker_flags=("-j", "--jobs"),
    ),
    # `test-without-building` compiles nothing, so it takes no slot; whoever drives a simulator queues for the simulator.
    "xcodebuild": Tool(
        heavy_words=("build", "build-for-testing", "test", "archive", "analyze", "docbuild", "install"),
        worker_flags=("-jobs",),
    ),
}


# A Gradle build holds several gigabytes, so one runs at a time. `build-slot ./gradlew …` starts it: it has no wrapper.
GRADLE = "gradlew"
GRADLE_TOOL = Tool(heavy_words=(), worker_flags=("--max-workers",))


class Slots:
    def __init__(self, home: Path, count: int):
        self.home = home
        self.count = count

    # One of a kind that runs alone waits for the one before it outside the line, where it would hold up everybody else.
    def take_alone(self, kind: str, label: str) -> IO[str]:
        self.home.mkdir(parents=True, exist_ok=True)

        alone = open(self.home / f"alone-{kind}", "a+")
        if not self.try_lock(alone):
            alone.seek(0)
            print(f"build-slot: {label} waits for {alone.read()}, one runs at a time", file=sys.stderr, flush=True)
            fcntl.flock(alone, fcntl.LOCK_EX)
        alone.truncate(0)
        alone.write(f"{label} in {os.getcwd()}")
        alone.flush()
        return alone

    def take(self, label: str) -> IO[str]:
        self.home.mkdir(parents=True, exist_ok=True)

        # Whoever holds the line looks for a free slot; the others queue behind it in the order they came.
        with open(self.home / "line", "a") as line:
            if not self.try_lock(line):
                self.announce_wait(label)
                fcntl.flock(line, fcntl.LOCK_EX)
                return self.first_free(label, announced=True)

            return self.first_free(label, announced=False)

    def first_free(self, label: str, announced: bool) -> IO[str]:
        while True:
            for number in range(1, self.count + 1):
                slot = open(self.home / f"slot{number}", "a+")
                if self.try_lock(slot):
                    slot.truncate(0)
                    slot.write(f"{label} in {os.getcwd()}")
                    slot.flush()
                    return slot
                slot.close()

            if not announced:
                self.announce_wait(label)
                announced = True
            time.sleep(1)

    def try_lock(self, file: IO[str]) -> bool:
        try:
            fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return True
        except BlockingIOError:
            return False

    def announce_wait(self, label: str) -> None:
        # A slot's file is written when the slot is taken, so its age is how long the build has run.
        holders = []
        for slot in sorted(self.home.glob("slot*")):
            minutes = (time.time() - slot.stat().st_mtime) / 60
            holders.append(f"{slot.read_text()} ({minutes:.0f} min so far)")

        print(f"build-slot: {label} waits for a slot, behind: {'; '.join(holders)}", file=sys.stderr, flush=True)


class WaitLog:
    def __init__(self, path: Path):
        self.path = path

    def add(self, label: str, asked_at: float, waited: float, ran: float | None) -> None:
        entry = {"label": label, "folder": os.getcwd(), "asked_at": round(asked_at), "waited": round(waited)}
        entry["ran"] = None if ran is None else round(ran)
        try:
            with open(self.path, "a") as log:
                log.write(json.dumps(entry) + "\n")
        except OSError as error:
            print(f"build-slot: the wait was not logged: {error}", file=sys.stderr)

    def summary(self, since: float) -> str:
        entries = [json.loads(line) for line in self.path.read_text().splitlines()] if self.path.exists() else []
        by_label: dict[str, list[dict]] = {}
        for entry in entries:
            if entry["asked_at"] >= since:
                by_label.setdefault(entry["label"], []).append(entry)

        rows = [f"{'command':32}{'asked':>7}{'gave up':>9}{'median wait':>13}{'longest wait':>14}{'ran for':>10}"]
        for label, asked in sorted(by_label.items(), key=lambda item: -sum(entry["waited"] for entry in item[1])):
            waits = [entry["waited"] / 60 for entry in asked]
            gave_up = sum(entry["ran"] is None for entry in asked)
            ran = sum(entry["ran"] or 0 for entry in asked) / 3600
            rows.append(
                f"{label:32}{len(asked):7}{gave_up:9}{median(waits):9.1f} min{max(waits):10.1f} min{ran:8.1f} h"
            )
        return "\n".join(rows)


def real_program(name: str) -> str:
    # Another copy of this wrapper is no real program either: the two would start each other for ever.
    wrapper = Path(__file__).resolve().name
    for folder in os.get_exec_path():
        candidate = Path(folder, name)
        if candidate.is_file() and os.access(candidate, os.X_OK) and candidate.resolve().name != wrapper:
            return str(candidate)

    print(f"build-slot: no {name} on PATH other than these wrappers", file=sys.stderr)
    sys.exit(127)


def on_stop_signals(handler) -> None:
    for signum in STOP_SIGNALS:
        if signal.getsignal(signum) != signal.SIG_IGN:
            signal.signal(signum, handler)


def become(command: list[str], environment: dict[str, str]) -> None:
    # Python ignores SIGPIPE and an ignored signal stays ignored after exec, so `cargo … | head` would fail.
    signal.signal(signal.SIGPIPE, signal.SIG_DFL)
    try:
        os.execvpe(command[0], command, environment)
    except OSError as error:
        print(f"build-slot: {command[0]}: {error.strerror}", file=sys.stderr)
        sys.exit(127)


def run(command: list[str], environment: dict[str, str]) -> int:
    try:
        child = subprocess.Popen(command, env=environment, close_fds=False)
    except OSError as error:
        print(f"build-slot: {command[0]}: {error.strerror}", file=sys.stderr)
        return 127

    on_stop_signals(lambda signum, _frame: child.send_signal(signum))
    return child.wait()


def gradle_command(program: str, args: list[str]) -> list[str]:
    names_workers = any(arg.split("=")[0] == "--max-workers" for arg in args)
    workers = [] if names_workers else [f"--max-workers={WORKERS}"]
    return [program, *workers, *GRADLE_TOOL.capped(args)]


def run_in_slot(slots: Slots, label: str, command: list[str], environment: dict[str, str]) -> int:
    waits = WaitLog(slots.home / "waits.jsonl")
    asked_at = time.time()

    # A caller's `alarm` limits the work, not the wait, so it stands still until the slot is taken.
    seconds_left = signal.alarm(0)

    def give_up(signum, _frame):
        raise GaveUp(signum)

    on_stop_signals(give_up)
    alone = contextlib.nullcontext()
    try:
        if label == GRADLE:
            alone = slots.take_alone("gradle", label)
        slot = slots.take(label)
    except GaveUp as stop:
        waits.add(label, asked_at, time.time() - asked_at, ran=None)
        return 128 + stop.signum
    except OSError as error:
        print(f"build-slot: {label} runs without a slot: {error}", file=sys.stderr)
        signal.alarm(seconds_left)
        become(command, environment)

    with alone, slot:
        started_at = time.time()
        signal.alarm(seconds_left)
        code = run(command, environment | {HELD: "1"})
        waits.add(label, asked_at, started_at - asked_at, time.time() - started_at)

    return code if code >= 0 else 128 - code


def main() -> int:
    home = Path(os.environ.get("BUILD_SLOTS_HOME") or Path.home() / ".local/state/build-slots")
    name = Path(sys.argv[0]).name
    args = sys.argv[1:]
    program = [] if name == "build-slot" else [real_program(name)]

    # `xcrun swift test` is `swift test` under another name.
    if name == "xcrun" and args and args[0] in TOOLS:
        name, *args = args
        program.append(name)

    if name in TOOLS:
        tool = TOOLS[name]
        heavy_word = tool.heavy_word(args)
        label = f"{name} {heavy_word}"
        command = [*program, *tool.capped(args)]
        environment = tool.environment()
        takes_slot = heavy_word is not None
    elif program:
        become([*program, *args], dict(os.environ))
    elif args == ["--waits"]:
        print(WaitLog(home / "waits.jsonl").summary(since=time.time() - WEEK))
        return 0
    elif args and not args[0].startswith("-"):
        label = Path(args[0]).name
        command = gradle_command(args[0], args[1:]) if label == GRADLE else args
        environment = dict(os.environ)
        takes_slot = True
    else:
        print("build-slot <command …>  run a heavy command once one of the Mac's build slots is free", file=sys.stderr)
        print("build-slot --waits      show how long builds waited over the last seven days", file=sys.stderr)
        return 64

    if not takes_slot or HELD in os.environ:
        become(command, environment)

    return run_in_slot(Slots(home, SLOT_COUNT), label, command, environment)


if __name__ == "__main__":
    sys.exit(main())
