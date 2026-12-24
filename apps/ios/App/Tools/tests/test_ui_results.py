from collections import Counter
import importlib.util
import re
from pathlib import Path
import tempfile
import unittest


spec = importlib.util.spec_from_file_location("check_ui_results", Path(__file__).parents[1] / "check_ui_results.py")
results = importlib.util.module_from_spec(spec)
spec.loader.exec_module(results)


class UIResultChecks(unittest.TestCase):
    mandatory = ("GymIntegrationFlowTests", "testMandatoryFlow")
    fixture = next(iter(results.EXPECTED_SKIPS))
    expected = Counter({mandatory: 1, fixture: 1})

    def entry(self, test, status):
        return f"Test Case '-[WindmillUITests.{test[0]} {test[1]}]' {status} (0.1 seconds).\n"

    def started(self, test):
        return f"Test Case '-[WindmillUITests.{test[0]} {test[1]}]' started.\n"

    def skipped(self, reason=None):
        reason = results.EXPECTED_SKIPS[self.fixture] if reason is None else reason
        return (f"fixture.swift:51: -[WindmillUITests.{self.fixture[0]} {self.fixture[1]}] : Test skipped - {reason} for WM_STACK_ORIGIN, WM_STACK_SESSION\n"
                + self.entry(self.fixture, "skipped"))

    def complete(self, fixture=None):
        return self.started(self.mandatory) + self.entry(self.mandatory, "passed") + self.started(self.fixture) + (
            self.skipped() if fixture is None else fixture)

    def test_exact_fixture_skip_retains_every_mandatory_pass(self):
        passed, skipped = results.check_results(self.complete(), self.expected)
        self.assertEqual(Counter({self.mandatory: 1}), passed)
        self.assertEqual(Counter({self.fixture: 1}), skipped)

    def test_live_fixture_must_pass_when_it_runs(self):
        passed, skipped = results.check_results(self.complete(self.entry(self.fixture, "passed")), self.expected,
            load_fixture_requested=True)
        self.assertEqual(self.expected, passed)
        self.assertEqual(Counter(), skipped)
        with self.assertRaises(AssertionError):
            results.check_results(self.complete(), self.expected, load_fixture_requested=True)

    def test_unexpected_missing_failed_duplicate_and_unexplained_results_fail(self):
        complete = self.complete()
        invalid = [
            complete.replace(self.entry(self.mandatory, "passed"), self.entry(self.mandatory, "skipped")),
            complete.replace(self.entry(self.mandatory, "passed"), self.entry(self.mandatory, "failed")),
            complete.replace(self.started(self.fixture), ""),
            complete.replace(self.skipped(), ""),
            complete + self.started(self.mandatory),
            complete + self.entry(self.mandatory, "passed"),
            complete + self.skipped(),
            complete + self.entry(("UnexpectedTests", "testOther"), "skipped"),
            complete.replace(self.skipped(), self.entry(self.fixture, "skipped")),
            complete.replace(self.skipped(), self.skipped("some other reason")),
            complete + self.entry(self.fixture, "passed"),
            complete + self.entry(self.fixture, "failed"),
        ]
        for log in invalid:
            with self.subTest(log=log), self.assertRaises(AssertionError):
                results.check_results(log, self.expected)

    def test_selected_classes_and_methods_are_declared_once(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "UI.swift").write_text("final class SampleTests: XCTestCase { func testOne() {} func testTwo() {} }")
            selection = "-only-testing:WindmillUITests/SampleTests"
            self.assertEqual(Counter({("SampleTests", "testOne"): 1, ("SampleTests", "testTwo"): 1}), results.expected_tests(selection, root))
            for invalid in ("", selection + " " + selection, "-only-testing:WindmillUITests/MissingTests"):
                with self.subTest(selection=invalid), self.assertRaises(AssertionError):
                    results.expected_tests(invalid, root)
            (root / "Duplicate.swift").write_text("final class SampleTests: XCTestCase { func testOne() {} }")
            with self.assertRaises(AssertionError):
                results.expected_tests(selection, root)

    def test_a_selected_method_runs_alone_and_a_renamed_one_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "UI.swift").write_text("final class SampleTests: XCTestCase { func testOne() {} func testTwo() {} }")
            (root / "Other.swift").write_text("final class OtherTests: XCTestCase { func testThree() {} }")
            selection = "-only-testing:WindmillUITests/SampleTests/testTwo -only-testing:WindmillUITests/OtherTests"
            self.assertEqual(Counter({("SampleTests", "testTwo"): 1, ("OtherTests", "testThree"): 1}), results.expected_tests(selection, root))
            for invalid in ("-only-testing:WindmillUITests/SampleTests/testRenamed",
                            "-only-testing:WindmillUITests/SampleTests/testTwo -only-testing:WindmillUITests/SampleTests/testTwo",
                            "-only-testing:WindmillUITests/SampleTests/testTwo -only-testing:WindmillUITests/SampleTests"):
                with self.subTest(selection=invalid), self.assertRaises(AssertionError):
                    results.expected_tests(invalid, root)
            log = self.started(("SampleTests", "testTwo")) + self.entry(("SampleTests", "testTwo"), "passed")
            with self.assertRaises(AssertionError):
                results.check_results(log, results.expected_tests(selection, root))

    def test_every_case_that_reaches_a_skip_is_listed_with_its_reason(self):
        # A skip is thrown in a case itself, in a helper its file calls, or in a fixture type's init any case constructs, there
        # by `stackVariables`, which names the stack it wants them from.
        sources = {path: path.read_text() for path in sorted((Path(__file__).parents[2] / "UITests").rglob("*.swift"))}
        starts = r"(?<![.\w])(?:func\s+(\w+)|init)\s*\("
        direct, gates = {}, {}
        for path, text in sources.items():
            owners = list(re.finditer(starts, text))
            for skip in re.finditer(r'XCTSkip\("([^"]+)"\)|stackVariables\([^)]*from: "([^"]+)"\)', text):
                owner = [start for start in owners if start.start() < skip.start()][-1]
                reason = skip.group(1) or "requires " + skip.group(2)
                if owner.group(1) and owner.group(1).startswith("test"):
                    direct[(path, owner.group(1))] = reason
                elif owner.group(1):
                    gates[(path, rf"(?<![.\w]){owner.group(1)}\(")] = reason
                else:
                    kind = re.findall(r"^(?:@\w+\s+)*(?:final\s+)?(?:struct|class)\s+(\w+)", text[:owner.start()], re.M)[-1]
                    gates[(None, rf"(?<![.\w]){kind}\(")] = reason
        reached = {}
        for path, text in sources.items():
            declared = re.findall(r"\bclass\s+(\w+)\s*:\s*XCTestCase", text)
            owners = list(re.finditer(starts, text))
            for index, start in enumerate(owners):
                if not declared or not (start.group(1) or "").startswith("test"):
                    continue
                body = text[start.end():owners[index + 1].start() if index + 1 < len(owners) else len(text)]
                reasons = {reason for (where, call), reason in gates.items() if where in (None, path) and re.search(call, body)}
                reasons |= {direct[(path, start.group(1))]} if (path, start.group(1)) in direct else set()
                self.assertLessEqual(len(reasons), 1, f"{declared[0]}.{start.group(1)} reaches {reasons}")
                if reasons:
                    reached[(declared[0], start.group(1))] = reasons.pop()
        self.assertEqual(reached, results.EXPECTED_SKIPS)
