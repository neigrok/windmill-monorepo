from collections import Counter
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).parents[1]))
import ci_lanes


class CILaneChecks(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.tests = Path(self.directory.name)
        for name, (file, variable) in ci_lanes.OPT_IN.items():
            self.write(file, f'final class {name}: XCTestCase {{ func testOptIn() throws {{\n'
                             f'  try XCTSkipUnless(ProcessInfo.processInfo.environment["{variable}"] == "1", "Opt in.") }} }}')
        self.full = {"gym": ["GymTests", "JournalTests"], "roadmap": ["RoadmapTests"]}
        self.smoke = {"GymTests": ["testLogsASet"], "RoadmapTests": ["testOpensTheBoard"]}
        self.write("GymTests.swift", "final class GymTests: XCTestCase { func testLogsASet() {} func testSavesOnce() {} }")
        self.write("JournalTests.swift", "final class JournalTests: XCTestCase { func testWrites() {} }")
        self.write("RoadmapTests.swift", "final class RoadmapTests: XCTestCase { func testOpensTheBoard() {} }")

    def write(self, file, text):
        path = self.tests / file
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def check(self, full=None, smoke=None, unit_lane="gym", probe_lane="roadmap", nightly_lane="roadmap"):
        with patch.object(ci_lanes, "FULL", full or self.full), patch.object(ci_lanes, "SMOKE", smoke or self.smoke), \
             patch.object(ci_lanes, "UNIT_LANE", unit_lane), patch.object(ci_lanes, "PROBE_LANE", probe_lane), \
             patch.object(ci_lanes, "NIGHTLY_LANE", nightly_lane):
            ci_lanes.check(self.tests)

    def test_the_selection_in_this_file_covers_the_apps_ui_classes(self):
        ci_lanes.check(Path(__file__).parents[2] / "UITests")

    def test_every_class_runs_once_on_main_and_every_smoke_method_exists(self):
        self.check()
        invalid = [
            {"full": {"gym": ["GymTests"], "roadmap": ["RoadmapTests"]}},
            {"full": {"gym": ["GymTests", "JournalTests"], "roadmap": ["RoadmapTests", "GymTests"]}},
            {"full": {**self.full, "nightly": ["NightlyFlowTests"]}},
            {"unit_lane": "smoke"},
            {"probe_lane": "nightly"},
            {"nightly_lane": "smoke"},
            {"smoke": {"GymTests": ["testLogsASetRenamed"]}},
            {"smoke": {"GymTests": ["testLogsASet", "testLogsASet"]}},
            {"smoke": {"JournalTests": ["testLogsASet"]}},
            {"smoke": {"NightlyFlowTests": ["testOptIn"]}},
        ]
        for change in invalid:
            with self.subTest(change=change), self.assertRaises(AssertionError):
                self.check(**change)

    def test_an_opt_in_class_without_its_guard_fails(self):
        self.write("NightlyFlowTests.swift", "final class NightlyFlowTests: XCTestCase { func testOptIn() {} }")
        with self.assertRaises(AssertionError):
            self.check()

    def test_each_run_selects_its_lanes(self):
        smoke = ci_lanes.lanes("pull-request")
        self.assertEqual(["unit", "smoke"], [lane["lane"] for lane in smoke])
        self.assertEqual({"lane": "unit", "ui": "", "unit": True, "probe": False, "nightly": False}, smoke[0])
        self.assertEqual((False, True), (smoke[1]["unit"], smoke[1]["probe"]))
        self.assertIn("-only-testing:WindmillUITests/ShellFlowTests/testRoomsSwitchAndTheLastRoomPersistsAcrossRelaunch", smoke[1]["ui"])
        self.assertEqual(sum(map(len, ci_lanes.SMOKE.values())), smoke[1]["ui"].count("-only-testing:"))
        self.assertEqual(smoke, ci_lanes.lanes("main"))
        nightly = ci_lanes.lanes("nightly")
        self.assertEqual(list(ci_lanes.FULL), [lane["lane"] for lane in nightly])
        self.assertEqual([ci_lanes.UNIT_LANE], [lane["lane"] for lane in nightly if lane["unit"]])
        self.assertEqual([ci_lanes.PROBE_LANE], [lane["lane"] for lane in nightly if lane["probe"]])
        selected = Counter(test.rsplit("/", 1)[1] for lane in nightly for test in lane["ui"].split())
        self.assertEqual(Counter([name for classes in ci_lanes.FULL.values() for name in classes] + ci_lanes.NIGHTLY), selected)
        self.assertEqual({"lane": "nightly", "ui": "-only-testing:WindmillUITests/ShellFlowTests "
                          "-only-testing:WindmillUITests/NightlyFlowTests -only-testing:WindmillUITests/GymNightlyFlowTests",
                          "unit": False, "probe": False, "nightly": True}, nightly[-1])
        with self.assertRaises(SystemExit):
            ci_lanes.lanes("push")

    def test_a_pull_request_skips_the_packages_job_when_it_changes_only_the_app_s_own_files(self):
        probe = (Path(__file__).parents[3] / "SyncProbe/project.yml").read_text()
        def needs(*changed, expected=None):
            return ci_lanes.needs_packages(list(changed), len(changed) if expected is None else expected, probe)
        self.assertFalse(needs("apps/ios/App/Sources/Gym/WorkoutView.swift", "apps/ios/App/UITests/ShellFlowTests.swift",
                               "apps/ios/App/Resources/Localizable.xcstrings", "apps/ios/App/README.md"))
        for read in ["apps/ios/App/project.yml", "apps/ios/App/Tools/warning_gate.py",
                     "apps/ios/App/Sources/Journal/Talk/MicrophoneCapture.swift", "apps/ios/Sync/Sources/SyncCore/Clock.swift",
                     "packages/api-contract/sync/probe.registry.json", ".github/workflows/ios.yml"]:
            with self.subTest(read=read):
                self.assertTrue(needs("apps/ios/App/Sources/Gym/WorkoutView.swift", read))
        self.assertTrue(needs("apps/ios/App/Sources/Gym/WorkoutView.swift", expected=3000))
        self.assertTrue(needs(expected=4))


if __name__ == "__main__":
    unittest.main()
