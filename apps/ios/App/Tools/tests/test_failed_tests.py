import json
from pathlib import Path
import subprocess
import sys
import unittest


sys.path.insert(0, str(Path(__file__).parents[1]))
import failed_tests


class FailedTestsTests(unittest.TestCase):
    def test_each_failed_test_is_named_by_an_error_with_its_first_line(self):
        summary = {"testFailures": [
            {"testIdentifierString": "WorkoutStateTests/drainTimeout()", "failureText": "Expectation failed: 2 == 3\nmore"},
            {"testIdentifierString": "WorkoutStateTests/drainTimeout()", "failureText": "a second issue"},
            {"testIdentifierString": "ShellFlowTests/testRooms", "failureText": "XCTAssertTrue failed, 50% of a: b"},
        ]}
        def run(command, **options):
            return subprocess.CompletedProcess(command, 0, stdout=json.dumps(summary), stderr="")
        found = failed_tests.failures(Path("unit.xcresult"), run=run)
        self.assertEqual({"WorkoutStateTests/drainTimeout()": ["Expectation failed: 2 == 3\nmore", "a second issue"],
                          "ShellFlowTests/testRooms": ["XCTAssertTrue failed, 50% of a: b"]}, found)
        self.assertEqual("::error title=WorkoutStateTests/drainTimeout()::Expectation failed: 2 == 3",
                         failed_tests.annotation("WorkoutStateTests/drainTimeout()", found["WorkoutStateTests/drainTimeout()"][0]))
        self.assertEqual("::error title=Shell%3A%2Ctests::XCTAssertTrue failed, 50%25 of a: b",
                         failed_tests.annotation("Shell:,tests", "XCTAssertTrue failed, 50% of a: b"))
        self.assertEqual("::error title=T::failed", failed_tests.annotation("T", "\n"))


if __name__ == "__main__":
    unittest.main()
