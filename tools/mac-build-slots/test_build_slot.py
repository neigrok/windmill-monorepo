import json
import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

from build_slot import TOOLS, WaitLog, gradle_command

WRAPPER = Path(__file__).with_name("build_slot.py").resolve()


class Machine:
    def __init__(self, folder: Path):
        self.folder = folder
        self.home = folder / "home"
        self.events = folder / "events"
        self.events.touch()

        wrappers = folder / "wrappers"
        wrappers.mkdir()
        for name in ["build-slot", "xcrun", *TOOLS]:
            (wrappers / name).symlink_to(WRAPPER)

        programs = folder / "programs"
        programs.mkdir()
        for name in ["cargo", "xcrun", "gradlew"]:
            program = programs / name
            program.write_text(
                '#!/bin/bash\necho "start $NAME" >> "$EVENTS"\n'
                'while [ -n "$GATE" ] && [ ! -e "$GATE" ]; do sleep 0.05; done\n'
                'echo "end $NAME" >> "$EVENTS"\nexit "${CODE:-0}"\n'
            )
            program.chmod(0o755)
        self.path = f"{wrappers}:{programs}:{os.environ['PATH']}"

    def add_second_copy(self) -> None:
        copies = self.folder / "copies"
        copies.mkdir()
        (copies / WRAPPER.name).write_text(WRAPPER.read_text())
        (copies / WRAPPER.name).chmod(0o755)
        (copies / "cargo").symlink_to(copies / WRAPPER.name)
        self.path = f"{copies}:{self.path}"

    def start(self, name: str, *command: str, **options) -> subprocess.Popen:
        environment = {key: value for key, value in os.environ.items() if key != "BUILD_SLOT_HELD"}
        environment |= {"PATH": self.path, "BUILD_SLOTS_HOME": str(self.home), "EVENTS": str(self.events)}
        environment |= {"NAME": name, "GATE": options.get("gate", ""), "CODE": options.get("code", "")}
        return subprocess.Popen(command, env=environment, stderr=subprocess.PIPE, text=True)

    def gate(self, name: str) -> str:
        return str(self.folder / name)

    def wait_for(self, *events: str) -> None:
        deadline = time.monotonic() + 20
        while self.events.read_text().split("\n")[:-1] != list(events):
            if time.monotonic() > deadline:
                raise AssertionError(f"wanted {list(events)}, got {self.events.read_text()!r}")
            time.sleep(0.05)

    def wait_for_message(self, process: subprocess.Popen) -> str:
        assert process.stderr is not None
        return process.stderr.readline()


class BuildSlotTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.machine = Machine(Path(folder.name))

    def finish(self, *processes: subprocess.Popen) -> list[int]:
        return [self.finished(process) for process in processes]

    def finished(self, process: subprocess.Popen) -> int:
        process.communicate(timeout=30)
        return process.returncode

    def test_a_fourth_build_waits_for_a_slot_while_light_commands_pass(self):
        machine = self.machine
        first = machine.start("first", "cargo", "test", gate=machine.gate("first"))
        machine.wait_for("start first")
        others = [machine.start("other", "cargo", "clippy", gate=machine.gate("others")) for _ in range(2)]
        machine.wait_for("start first", "start other", "start other")

        fourth = machine.start("fourth", "xcrun", "swift", "test", code="3")
        machine.wait_for_message(fourth)
        for light in ["cargo fmt", "cargo run -- build", "xcrun simctl list"]:
            self.assertEqual(self.finish(machine.start("light", *light.split())), [0])

        Path(machine.gate("first")).touch()
        self.assertEqual(self.finish(first, fourth), [0, 3])
        Path(machine.gate("others")).touch()
        self.assertEqual(self.finish(*others), [0, 0])

        events = machine.events.read_text().split()[1::2]
        expected = ["first", "other", "other", *["light"] * 6, "first", "fourth", "fourth", "other", "other"]
        self.assertEqual(events, expected)

    def test_a_second_gradle_build_waits_for_the_first_and_holds_up_nobody_else(self):
        machine = self.machine
        first = machine.start("first", "build-slot", "gradlew", "test", gate=machine.gate("first"))
        machine.wait_for("start first")

        second = machine.start("second", "build-slot", "gradlew", "test")
        self.assertIn("one runs at a time", machine.wait_for_message(second))
        self.assertEqual(self.finish(machine.start("cargo", "cargo", "test")), [0])

        Path(machine.gate("first")).touch()
        self.assertEqual(self.finish(first, second), [0, 0])
        events = machine.events.read_text().split()[1::2]
        self.assertEqual(events, ["first", "cargo", "cargo", "first", "second", "second"])

    def test_a_time_limit_counts_the_work_and_not_the_wait(self):
        machine = self.machine
        limited = [sys.executable, "-c", "import os, signal, sys; signal.alarm(2); os.execvp(sys.argv[1], sys.argv[1:])"]
        holders = [machine.start("holder", "cargo", "test", gate=machine.gate("holders")) for _ in range(3)]
        machine.wait_for(*["start holder"] * 3)

        patient = machine.start("patient", *limited, "cargo", "test")
        machine.wait_for_message(patient)
        time.sleep(3)
        Path(machine.gate("holders")).touch()
        self.assertEqual(self.finish(*holders, patient), [0] * 4)

        endless = machine.start("endless", *limited, "cargo", "test", gate=machine.gate("never"))
        self.assertEqual(self.finish(endless), [128 + signal.SIGALRM])

    def test_a_build_inside_a_slot_does_not_ask_for_another(self):
        machine = self.machine
        nested = ["build-slot", "bash", "-c", "sleep 0.5; cargo test"]
        outer = [machine.start("nested", *nested) for _ in range(3)]

        self.assertEqual(self.finish(*outer), [0] * 3)

    def test_two_copies_of_the_wrapper_on_path_do_not_start_each_other(self):
        machine = self.machine
        machine.add_second_copy()

        self.assertEqual(self.finish(machine.start("light", "cargo", "fmt")), [0])
        self.assertEqual(self.finish(machine.start("heavy", "cargo", "test")), [0])
        self.assertEqual(machine.events.read_text().split()[1::2], ["light", "light", "heavy", "heavy"])

    def test_a_stopped_wait_leaves_the_line_and_is_logged(self):
        machine = self.machine
        holders = [machine.start("holder", "cargo", "test", gate=machine.gate("holders")) for _ in range(3)]
        machine.wait_for(*["start holder"] * 3)

        stopped = machine.start("stopped", "cargo", "check")
        message = machine.wait_for_message(stopped)
        holder = f"cargo test in {os.getcwd()} (0 min so far)"
        self.assertEqual(message, f"build-slot: cargo check waits for a slot, behind: {holder}; {holder}; {holder}\n")

        stopped.terminate()
        self.assertEqual(self.finish(stopped), [128 + signal.SIGTERM])

        Path(machine.gate("holders")).touch()
        self.assertEqual(self.finish(*holders), [0] * 3)
        entries = [json.loads(line) for line in (machine.home / "waits.jsonl").read_text().splitlines()]
        gave_up = [entry["label"] for entry in entries if entry["ran"] is None]
        self.assertEqual(gave_up, ["cargo check"])

    @unittest.skipUnless(sys.platform == "darwin", "Linux wakes lock waiters in no promised order")
    def test_builds_run_in_the_order_they_asked(self):
        machine = self.machine
        busy = [machine.start("busy", "cargo", "test", gate=machine.gate("busy")) for _ in range(2)]
        machine.wait_for("start busy", "start busy")
        freed = machine.start("freed", "cargo", "test", gate=machine.gate("freed"))
        machine.wait_for("start busy", "start busy", "start freed")

        waiting = []
        for name in ["one", "two", "three", "four"]:
            waiting.append(machine.start(name, "cargo", "test"))
            machine.wait_for_message(waiting[-1])
            time.sleep(0.3)

        Path(machine.gate("freed")).touch()
        self.assertEqual(self.finish(freed, *waiting), [0] * 5)
        Path(machine.gate("busy")).touch()
        self.assertEqual(self.finish(*busy), [0, 0])

        starts = [line.split()[1] for line in machine.events.read_text().splitlines() if line.startswith("start")]
        self.assertEqual(starts, ["busy", "busy", "freed", "one", "two", "three", "four"])


class WorkersTest(unittest.TestCase):
    def test_no_command_gets_more_workers_than_a_slot_has(self):
        commands = [
            "cargo test -j 8 -p sync -- -j 8",
            "cargo mutants -j 1 --jobs=9",
            "cmake --build backend/build -j8",
            "cmake --build backend/build --parallel 2",
            "xcodebuild -scheme Windmill build-for-testing",
            "xcodebuild test -jobs 6",
            "xcodebuild -version",
            "swift test --filter Order",
            "swift run probe -- build",
        ]

        capped = []
        for command in commands:
            name, *args = command.split()
            capped.append(" ".join([name, *TOOLS[name].capped(args)]))

        self.assertEqual(
            capped,
            [
                "cargo test -j 3 -p sync -- -j 8",
                "cargo mutants -j 1 --jobs=3",
                "cmake --build backend/build -j3",
                "cmake --build backend/build --parallel 2",
                "xcodebuild -scheme Windmill build-for-testing -jobs 3",
                "xcodebuild test -jobs 3",
                "xcodebuild -version",
                "swift test -j 3 --filter Order",
                "swift run -j 3 probe -- build",
            ],
        )


    def test_gradle_gets_no_more_workers_either(self):
        self.assertEqual(gradle_command("./gradlew", ["test"]), ["./gradlew", "--max-workers=3", "test"])
        self.assertEqual(gradle_command("./gradlew", ["test", "--max-workers=8"]), ["./gradlew", "test", "--max-workers=3"])
        self.assertEqual(gradle_command("./gradlew", ["--max-workers", "2", "test"]), ["./gradlew", "--max-workers", "2", "test"])


class WaitLogTest(unittest.TestCase):
    def test_the_summary_puts_the_longest_total_wait_first(self):
        with tempfile.TemporaryDirectory() as folder:
            log = WaitLog(Path(folder, "waits.jsonl"))
            log.add("cargo test", asked_at=50, waited=6000, ran=3600)
            log.add("cargo test", asked_at=100, waited=60, ran=3600)
            log.add("cargo test", asked_at=200, waited=180, ran=1800)
            log.add("xcodebuild build", asked_at=300, waited=600, ran=7200)
            log.add("xcodebuild build", asked_at=400, waited=1200, ran=None)

            summary = log.summary(since=100)

        self.assertEqual(
            summary,
            "command                           asked  gave up  median wait  longest wait   ran for\n"
            "xcodebuild build                      2        1     15.0 min      20.0 min     2.0 h\n"
            "cargo test                            2        0      2.0 min       3.0 min     1.5 h",
        )


if __name__ == "__main__":
    unittest.main()
