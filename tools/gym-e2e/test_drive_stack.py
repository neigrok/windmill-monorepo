# What gym's drive makes of the reports a run sent. No program runs, so CI runs this.
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from drive_stack import UNDELIVERED, DriveStack  # noqa: E402
from idle_stack import idle_stack  # noqa: E402


class DriveStackTest(unittest.TestCase):
    def test_a_run_owes_the_report_of_each_mail_turned_away_and_no_other(self):
        stack = idle_stack(self, DriveStack)
        silent = stack.evidence()["misreported"]

        stack.turned_away = 1
        unsent = stack.evidence()["misreported"]

        stack.reports = [UNDELIVERED]
        sent = stack.evidence()["misreported"]

        stack.reports = [UNDELIVERED, {"operation": "Fatal App Hang Fully Blocked", "kind": ""}]
        stack.unreadable = 1
        frozen = stack.evidence()["misreported"]

        self.assertEqual((silent, unsent, sent), ([], ["a report named and not sent: auth_request_code"], []))
        self.assertEqual(frozen, ["a report no case names: Fatal App Hang Fully Blocked", "1 Sentry envelope(s) the stack could not read"])


if __name__ == "__main__":
    unittest.main()
