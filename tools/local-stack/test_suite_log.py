# What a suite's log tells a stack, and the exit code a stack gives a suite by it. No program runs, so CI runs these.
import contextlib
import io
from pathlib import Path
import signal
import tempfile
import unittest

from local_stack import PROGRAMS, STOPPING, LocalStack
from suite_log import SuiteLog


def begun(suite, case):
    return "Test Case '-[WindmillUITests." + suite + " " + case + "]' started.\n"


def ended(suite, case, state):
    return "Test Case '-[WindmillUITests." + suite + " " + case + "]' " + state + " (1.000 seconds).\n"


def skipped(suite, case, reason):
    why = "/checkout/UITests/" + suite + ".swift:10: -[WindmillUITests." + suite + " " + case + "] : Test skipped - " + reason + "\n"
    return begun(suite, case) + why + ended(suite, case, "skipped")


class SuiteLogTest(unittest.TestCase):
    def test_a_named_suite_whose_every_case_skipped_is_named_with_what_was_missing(self):
        command = ["xcodebuild", "test-without-building", "-only-testing:WindmillUITests/PageTests", "-only-testing:WindmillUITests/RoutineTests"]
        missing = "requires tools/local-stack/local_stack.py for WM_STACK_ORIGIN, WM_STACK_SESSION"
        text = skipped("PageTests", "testAPage", missing) + skipped("PageTests", "testTwoPages", missing)
        text += begun("RoutineTests", "testARoutine") + ended("RoutineTests", "testARoutine", "passed")

        told = SuiteLog(command, text)

        self.assertEqual(told.summary(), "1 run, 0 failed, 2 skipped")
        self.assertEqual(told.unrun(), ["PageTests ran no case: " + missing])

    def test_a_named_case_that_never_began_is_named(self):
        command = ["xcodebuild", "-only-testing:WindmillUITests/PageTests/testAPage", "-only-testing:WindmillUITests/PageTests/testRenamed()"]
        text = begun("PageTests", "testAPage") + ended("PageTests", "testAPage", "passed")

        told = SuiteLog(command, text)

        self.assertEqual(told.summary(), "1 run, 0 failed, 0 skipped")
        self.assertEqual(told.unrun(), ["PageTests/testRenamed ran no case"])

    def test_a_retried_case_counts_by_its_last_end_and_one_that_never_ended_failed(self):
        command = ["xcodebuild", "-only-testing:WindmillUITests/PageTests"]
        text = begun("PageTests", "testAPage") + ended("PageTests", "testAPage", "failed")
        text += begun("PageTests", "testAPage") + ended("PageTests", "testAPage", "passed") + begun("PageTests", "testTwoPages")

        told = SuiteLog(command, text)

        self.assertEqual(told.summary(), "2 run, 1 failed, 0 skipped")
        self.assertEqual(told.unrun(), [])

    def test_nodes_counts_are_read_from_either_of_its_reporters(self):
        lines = SuiteLog(["node", "--test", "page.mjs"], "ok 1 - a page\n# tests 6\n# suites 0\n# pass 3\n# fail 1\n# cancelled 1\n# skipped 1\n# todo 0\n")
        signs = SuiteLog(["node", "--test", "page.mjs"], "﹣ a page\nℹ tests 2\nℹ suites 0\nℹ pass 0\nℹ fail 0\nℹ cancelled 0\nℹ skipped 2\nℹ todo 0\n")

        self.assertEqual((lines.summary(), lines.unrun()), ("5 run, 2 failed, 1 skipped", []))
        self.assertEqual((signs.summary(), signs.unrun()), ("0 run, 0 failed, 2 skipped", ["the suite ran no case"]))


class RunSuiteTest(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix="local-stack-")
        self.addCleanup(scratch.cleanup)
        self.folder = Path(scratch.name)
        for built in PROGRAMS.values():
            (self.folder / Path(built).name).touch()
        for number in STOPPING:
            self.addCleanup(signal.signal, number, signal.getsignal(number))

        arguments = ["--programs", scratch.name, "--scratch", scratch.name, "--first-port", "18680"]
        self.stack = LocalStack(LocalStack.arguments("wm_stack_test_", 60).parse_args(arguments))
        self.addCleanup(self.stack.close)

    # The code a stack ends with and what it prints for a suite that writes `text` and exits with `code`.
    def run_suite(self, text, code):
        (self.folder / "written.txt").write_text(text)
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            answered = self.stack.run_suite(["sh", "-c", "cat written.txt; exit " + str(code), "-only-testing:WindmillUITests/PageTests"], self.folder, {})
        return answered, printed.getvalue()

    def test_a_suite_that_ran_nothing_ends_red_and_any_other_with_its_own_code(self):
        missing = "requires tools/local-stack/local_stack.py for WM_STACK_ORIGIN"
        passed = begun("PageTests", "testAPage") + ended("PageTests", "testAPage", "passed")

        runs = [self.run_suite(skipped("PageTests", "testAPage", missing), 0), self.run_suite(passed, 0), self.run_suite("", 65)]

        self.assertEqual(runs, [(1, "suite exit 0: 0 run, 0 failed, 1 skipped\nPageTests ran no case: " + missing + "\n"),
                                (0, "suite exit 0: 1 run, 0 failed, 0 skipped\n"),
                                (65, "suite exit 65: 0 run, 0 failed, 0 skipped\n")])


if __name__ == "__main__":
    unittest.main()
