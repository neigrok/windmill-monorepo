# What gym's Coach stack asks of a run: the evidence of the stories its cases asked, and none of a story they did not. No
# program runs, so CI runs these.
from pathlib import Path
import signal
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from gym_stack import LOST, PICTURE, SETUP, SHARE, SWAP, GymStack  # noqa: E402
from local_stack import PROGRAMS, STOPPING, LocalStack  # noqa: E402


class GymStackTest(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix="gym-stack-")
        self.addCleanup(scratch.cleanup)
        folder = Path(scratch.name)
        for built in PROGRAMS.values():
            (folder / Path(built).name).touch()
        for program in PROGRAMS:
            (folder / (program + ".log")).write_text("ai.pass.sign\n" if program == "server" else "")
        for number in STOPPING:
            self.addCleanup(signal.signal, number, signal.getsignal(number))

        arguments = ["--programs", scratch.name, "--scratch", scratch.name, "--first-port", "18680"]
        self.stack = GymStack(LocalStack.arguments("wm_stack_test_", 60).parse_args(arguments))
        self.addCleanup(self.stack.close)
        self.stack.events = [{"session": "", "name": "coach_turn", "props": {}, "clientMs": 0}]

    def test_the_signed_out_suite_alone_passes_since_its_stories_share_nothing_and_read_nothing_again(self):
        self.stack.asked = {SETUP, SWAP}

        evidence = self.stack.evidence()

        self.assertEqual((evidence["missing"], GymStack.fails(evidence)), ([], False))

    def test_a_story_asked_that_left_nothing_fails_the_run_until_it_leaves_what_it_does(self):
        self.stack.asked = {SETUP, SHARE, LOST}
        unmet = self.stack.evidence()

        self.stack.requests = ["POST /gym/v1/sessions/{id}/share", "GET /v1/calls/{callId}/result"]
        met = self.stack.evidence()

        self.assertEqual((unmet["missing"], GymStack.fails(unmet)), (["resultReads", "shares"], True))
        self.assertEqual((met["missing"], GymStack.fails(met)), ([], False))

    def test_a_question_about_a_picture_that_came_without_one_and_a_run_that_told_no_turn_fail(self):
        self.stack.asked = {PICTURE}
        self.stack.pictured = [False]
        blind = self.stack.evidence()

        self.stack.pictured = [True]
        self.stack.events = []
        silent = self.stack.evidence()

        self.assertEqual([GymStack.fails(blind), GymStack.fails(silent)], [True, True])


if __name__ == "__main__":
    unittest.main()
