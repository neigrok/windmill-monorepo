from datetime import datetime, timezone
import hashlib
import itertools
import json
from pathlib import Path
import plistlib
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).parents[1]))
import prepare_simulator


class PrepareSimulatorTests(unittest.TestCase):
    def setUp(self):
        self.directory = TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.devices = Path(self.directory.name)

    def plist(self, domain):
        return plistlib.loads((self.devices / "SIM/data/Library/Preferences" / f"{domain}.plist").read_bytes())

    def verb(self, command):
        if command[:2] != self.simctl:
            return command[0]
        return command[4] if command[2] == "--set" else command[2]

    def answering(self, answers, failures=()):
        calls = []
        failing = list(failures)
        def run(command, **options):
            calls.append(command)
            verb = self.verb(command)
            if failing and verb == failing[0][0]:
                error = failing.pop(0)[1]
                raise error(command, options["timeout"]) if error is subprocess.TimeoutExpired else error
            if command[:2] == ["tar", "-xf"]:
                (Path(command[-1]) / "SETTLED").mkdir()
                (Path(command[-1]) / "SETTLED/device.plist").write_bytes(b"")
            stdout = answers.get(tuple(command[-2:]), "SIM" if verb in ("create", "clone") else "")
            return subprocess.CompletedProcess(command, 0, stdout=stdout + "\n", stderr="")
        return calls, patch.object(prepare_simulator.subprocess, "run", side_effect=run)

    def settled(self):
        archive = self.devices / "settled.tar.zst"
        archive.write_bytes(b"")
        return archive

    def test_first_boot_preferences_merge_over_what_the_device_holds(self):
        preferences = self.devices / "SIM/data/Library/Preferences"
        preferences.mkdir(parents=True)
        (preferences / ".GlobalPreferences.plist").write_bytes(plistlib.dumps({"AppleLocale": "fr_FR", "AppleKeyboards": ["fr_FR@sw=AZERTY"]}))
        now = datetime(2026, 10, 8, 12, 0, tzinfo=timezone.utc)
        prepare_simulator.seed(preferences, prepare_simulator.first_boot_preferences(now))
        self.assertEqual(self.plist(".GlobalPreferences"), {
            "AppleKeyboards": ["fr_FR@sw=AZERTY"], "AppleLanguages": ["en"], "AppleLocale": "en_US",
            "KeyboardAutocorrection": False, "KeyboardPrediction": False, "KeyboardContinuousPathEnabled": False,
        })
        self.assertEqual(self.plist("com.apple.Accessibility"), {"ApplicationAccessibilityEnabled": True, "AutomationEnabled": True})
        self.assertEqual(self.plist("com.apple.liveactivitiesd"), {
            "AppAuthorizationRecords": {"works.windmill.app": True},
            "FirstResponseRecords": ["works.windmill.app"], "SecondResponseRecords": ["works.windmill.app"],
        })
        self.assertEqual(self.plist("com.apple.generativeexperiences.corefollowup"), {
            "DateOfLastAppleIntelligenceReadinessCFU": datetime(2026, 10, 8, 12, 0),
            "DateOfLastNotificationAutoEnablement": 813153600.0,
        })

    kept = {("SIM", "TZ"): "UTC", ("NSGlobalDomain", "AppleLocale"): "en_US",
            ("com.apple.Accessibility", "ApplicationAccessibilityEnabled"): "1", ("com.apple.Accessibility", "AutomationEnabled"): "1"}
    simctl = ["xcrun", "simctl"]
    boot = [
        ["defaults", "write", "com.apple.iphonesimulator", "ConnectHardwareKeyboard", "-bool", "false"],
        simctl + ["boot", "SIM"],
        simctl + ["bootstatus", "SIM", "-b"],
    ]
    writes = [
        simctl + ["spawn", "SIM", "launchctl", "setenv", "TZ", "UTC"],
        simctl + ["spawn", "SIM", "defaults", "write", "NSGlobalDomain", "AppleLanguages", "-array", "en"],
        simctl + ["spawn", "SIM", "defaults", "write", "NSGlobalDomain", "AppleLocale", "-string", "en_US"],
        simctl + ["spawn", "SIM", "defaults", "write", "com.apple.Accessibility", "ApplicationAccessibilityEnabled", "-bool", "true"],
        simctl + ["spawn", "SIM", "defaults", "write", "com.apple.Accessibility", "AutomationEnabled", "-bool", "true"],
        simctl + ["ui", "SIM", "appearance", "light"],
        simctl + ["ui", "SIM", "content_size", "large"],
        simctl + ["status_bar", "SIM", "override", "--time", "9:41", "--dataNetwork", "wifi", "--wifiMode", "active",
                  "--wifiBars", "3", "--cellularMode", "active", "--cellularBars", "4", "--batteryState", "charged",
                  "--batteryLevel", "100"],
    ]
    reads = [
        simctl + ["getenv", "SIM", "TZ"],
        simctl + ["spawn", "SIM", "defaults", "read", "NSGlobalDomain", "AppleLocale"],
        simctl + ["spawn", "SIM", "defaults", "read", "com.apple.Accessibility", "ApplicationAccessibilityEnabled"],
        simctl + ["spawn", "SIM", "defaults", "read", "com.apple.Accessibility", "AutomationEnabled"],
    ]

    def assertPrepared(self, calls):
        self.assertEqual(calls, [*self.boot, *self.writes, *self.reads])

    def test_boots_then_writes_and_reads_back_what_the_tests_rely_on(self):
        calls, run = self.answering(self.kept)
        with run, patch("builtins.print") as printed:
            prepare_simulator.prepare("SIM", self.devices)
        self.assertPrepared(calls)
        printed.assert_called_once_with("Prepared SIM: {'TZ': 'UTC', 'AppleLocale': 'en_US', "
                                        "'ApplicationAccessibilityEnabled': '1', 'AutomationEnabled': '1'}", file=sys.stderr)
        self.assertEqual(self.plist("com.apple.Accessibility"), {"ApplicationAccessibilityEnabled": True, "AutomationEnabled": True})

    def test_a_boot_that_aborts_is_deleted_and_a_fresh_device_booted_once_more(self):
        aborted = subprocess.CalledProcessError(-6, ["xcrun", "simctl", "bootstatus"], stderr="bootstatus died")
        calls, run = self.answering(self.kept, failures=[("bootstatus", aborted)])
        with run, patch("builtins.print"):
            self.assertEqual("SIM", prepare_simulator.create("Windmill CI smoke", self.devices))
        create = self.simctl + ["create", "Windmill CI smoke", prepare_simulator.DEVICE_TYPE, prepare_simulator.RUNTIME]
        self.assertEqual(calls[:5], [create, *self.boot, self.simctl + ["delete", "SIM"]])
        self.assertEqual(calls[5], create)
        self.assertPrepared(calls[6:])

    def test_a_boot_that_outlasts_its_limit_twice_fails_and_leaves_no_device(self):
        calls, run = self.answering(self.kept, failures=[("bootstatus", subprocess.TimeoutExpired)] * 2)
        with run, patch("builtins.print"), self.assertRaises(SystemExit) as failure:
            prepare_simulator.create("Windmill CI smoke", self.devices)
        self.assertEqual(str(failure.exception), "No simulator named 'Windmill CI smoke' booted in 2 attempts.")
        self.assertEqual([call[2] for call in calls if call[:2] == self.simctl],
                         ["create", "boot", "bootstatus", "delete", "create", "boot", "bootstatus", "delete"])

    def test_a_create_that_fails_prints_its_error_and_makes_a_fresh_one(self):
        refused = subprocess.CalledProcessError(1, ["xcrun", "simctl", "create"], stderr="Invalid runtime: iOS-27-0")
        calls, run = self.answering(self.kept, failures=[("create", refused)])
        with run, patch("builtins.print") as printed:
            self.assertEqual("SIM", prepare_simulator.create("Windmill CI smoke", self.devices))
        failure = printed.call_args_list[0]
        self.assertIn("Attempt 1 at 'Windmill CI smoke' failed", failure.args[0])
        self.assertIn("Invalid runtime: iOS-27-0", failure.args[0])
        self.assertEqual([call[2:4] for call in calls if call[:2] == self.simctl][:3],
                         [["create", "Windmill CI smoke"], ["create", "Windmill CI smoke 2"], ["boot", "SIM"]])

    def test_a_delete_that_times_out_keeps_the_boot_s_error_and_the_retry_takes_a_fresh_name(self):
        aborted = subprocess.CalledProcessError(-6, ["xcrun", "simctl", "bootstatus"], stderr="bootstatus died")
        calls, run = self.answering(self.kept, failures=[("bootstatus", aborted), ("delete", subprocess.TimeoutExpired)])
        with run, patch("builtins.print") as printed:
            self.assertEqual("SIM", prepare_simulator.create("Windmill CI unit", self.devices))
        messages = [call.args[0] for call in printed.call_args_list]
        self.assertIn("bootstatus died", messages[0])
        self.assertIn("Could not delete SIM", messages[1])
        creates = [call[3] for call in calls if call[:3] == self.simctl + ["create"]]
        self.assertEqual(["Windmill CI unit", "Windmill CI unit 2"], creates)

    def test_a_settled_device_is_unpacked_into_a_set_of_its_own_and_cloned_into_the_default_set(self):
        calls, run = self.answering(self.kept)
        with run, patch("builtins.print"):
            self.assertEqual("SIM", prepare_simulator.create("Windmill CI unit", self.devices, self.settled()))
        shelf = calls[0][-1]
        self.assertEqual(calls[:2], [
            ["tar", "-xf", str(self.devices / "settled.tar.zst"), "-C", shelf],
            self.simctl + ["--set", shelf, "clone", "SETTLED", "Windmill CI unit", str(self.devices)],
        ])
        self.assertPrepared(calls[2:])
        self.assertFalse(Path(shelf).exists())

    def test_a_settled_device_that_aborts_its_boot_gives_way_to_a_fresh_one(self):
        aborted = subprocess.CalledProcessError(-6, ["xcrun", "simctl", "bootstatus"], stderr="bootstatus died")
        calls, run = self.answering(self.kept, failures=[("bootstatus", aborted)])
        with run, patch("builtins.print"):
            self.assertEqual("SIM", prepare_simulator.create("Windmill CI unit", self.devices, self.settled()))
        self.assertEqual([self.verb(call) for call in calls[:8]],
                         ["tar", "clone", "defaults", "boot", "bootstatus", "delete", "create", "defaults"])
        self.assertPrepared(calls[7:])

    def test_without_a_settled_device_a_fresh_one_is_made(self):
        calls, run = self.answering(self.kept)
        with run, patch("builtins.print"):
            prepare_simulator.create("Windmill CI unit", self.devices, self.devices / "settled.tar.zst")
        self.assertEqual(calls[0], self.simctl + ["create", "Windmill CI unit", prepare_simulator.DEVICE_TYPE, prepare_simulator.RUNTIME])
        self.assertPrepared(calls[1:])

    def sampled(self, minutes):
        samples = iter(range(1 + 12 * len(minutes)))
        def clock(seconds):
            return f"{int(seconds // 60)}:{seconds % 60:05.2f}"
        def ps(_):
            sample = next(samples)
            used = sum(minutes[:sample // 12]) + (sample % 12) * (minutes[sample // 12] / 12 if sample // 12 < len(minutes) else 0)
            return "\n".join([
                f"  90     1   0:01.00 launchd_sim {self.devices}/SIM/data/var/run/launchd_bootstrap.plist",
                f"  91    90   {clock(used)} /Library/Developer/CoreSimulator/Volumes/iOS/SpringBoard",
                f"  80     1   0:01.00 launchd_sim {self.devices}/OTHER/data/var/run/launchd_bootstrap.plist",
                f"  81    80   {clock(sample * 60.0)} /Library/Developer/CoreSimulator/Volumes/iOS/PosterBoard",
                f"  70     1   {clock(sample * 60.0)} /usr/libexec/mds",
            ])
        return ps

    def keeping(self, minutes, clock):
        calls, run = self.answering(self.kept)
        ps = self.sampled(minutes)
        def answer(command, **options):
            if command[0] == "ps":
                calls.append(command)
                return subprocess.CompletedProcess(command, 0, stdout=ps(command), stderr="")
            if command[:2] == ["tar", "--zstd"]:
                Path(command[3]).write_bytes(b"settled" * 2**18)
            return run.kwargs["side_effect"](command, **options)
        patches = [patch.object(prepare_simulator.subprocess, "run", side_effect=answer),
                   patch.object(prepare_simulator.time, "sleep"),
                   patch.object(prepare_simulator.time, "monotonic", side_effect=clock),
                   patch("builtins.print")]
        return calls, patches

    def test_a_device_is_archived_once_its_own_processes_stayed_quiet_for_three_straight_minutes(self):
        calls, patches = self.keeping([300, 60, 6, 6, 30, 6, 6, 6], clock=lambda: 0)
        with patches[0], patches[1], patches[2], patches[3] as printed:
            prepare_simulator.keep("Windmill CI settled", self.devices, self.devices / "kept/settled.tar.zst")
        self.assertEqual([call.args[0] for call in printed.call_args_list], [
            "Prepared SIM: {'TZ': 'UTC', 'AppleLocale': 'en_US', 'ApplicationAccessibilityEnabled': '1', 'AutomationEnabled': '1'}",
            *[f"Minute {minute}: SIM's processes used {used} CPU seconds"
              for minute, used in enumerate([300, 60, 6, 6, 30, 6, 6, 6], start=1)],
            f"Kept SIM in {self.devices / 'kept/settled.tar.zst'}: 1 MB",
        ])
        self.assertEqual([self.verb(call) for call in calls].count("ps"), 1 + 12 * 8)
        self.assertEqual(calls[-3:], [
            self.simctl + ["shutdown", "SIM"],
            ["tar", "--zstd", "-cf", str(self.devices / "kept/settled.tar.zst"),
             "--exclude", "SIM/data/private/var/MobileAsset/AssetsV2", "--exclude", "SIM/data/var/db/uuidtext",
             "--exclude", "SIM/data/var/db/diagnostics", "-C", str(self.devices), "SIM"],
            self.simctl + ["delete", "SIM"],
        ])

    def test_a_device_still_busy_at_its_limit_is_kept_as_it_is(self):
        clock = itertools.count(0, 600)
        calls, patches = self.keeping([300] * 5, clock=lambda: next(clock))
        with patches[0], patches[1], patches[2], patches[3] as printed:
            prepare_simulator.keep("Windmill CI settled", self.devices, self.devices / "settled.tar.zst")
        self.assertEqual([call.args[0] for call in printed.call_args_list][-2:], [
            "SIM is still busy after 40 minutes and is kept as it is.", f"Kept SIM in {self.devices / 'settled.tar.zst'}: 1 MB",
        ])
        self.assertEqual([self.verb(call) for call in calls][-4:], ["ps", "shutdown", "tar", "delete"])

    def test_the_cache_key_names_the_xcode_build_the_runtime_build_and_this_preparation(self):
        runtimes = {"runtimes": [{"identifier": "com.apple.CoreSimulator.SimRuntime.iOS-26-5", "buildversion": "23F77"},
                                 {"identifier": prepare_simulator.RUNTIME, "buildversion": "24A434"}]}
        _, run = self.answering({("xcodebuild", "-version"): "Xcode 27.1\nBuild version 27A9275",
                                 ("runtimes", "--json"): json.dumps(runtimes)})
        with run:
            key = prepare_simulator.cache_key()
        preparation = hashlib.sha256(Path(prepare_simulator.__file__).read_bytes()).hexdigest()[:12]
        self.assertEqual(key, f"ios-simulator-27A9275-24A434-{preparation}")

    def test_the_workflow_step_holds_every_attempt_at_its_longest(self):
        workflow = (Path(__file__).parents[5] / ".github/workflows/ios-app-tests.yml").read_text()
        step = workflow.split("- name: Create and prepare the simulator", 1)[1].split("- name:", 1)[0]
        limit = int(re.search(r"timeout-minutes: (\d+)", step)[1])
        self.assertGreaterEqual(limit * 60, prepare_simulator.UNPACK_SECONDS + prepare_simulator.ATTEMPTS * prepare_simulator.ATTEMPT_SECONDS)

    def test_the_workflow_step_that_keeps_a_device_holds_its_attempts_its_settling_and_its_archive(self):
        workflow = (Path(__file__).parents[5] / ".github/workflows/ios-app-tests.yml").read_text()
        step = workflow.split("- name: Settle a simulator", 1)[1].split("- name:", 1)[0]
        limit = int(re.search(r"timeout-minutes: (\d+)", step)[1])
        self.assertGreaterEqual(limit * 60, prepare_simulator.ATTEMPTS * prepare_simulator.ATTEMPT_SECONDS + prepare_simulator.SETTLE_SECONDS
                                + 2 * prepare_simulator.DEVICE_SECONDS + prepare_simulator.ARCHIVE_SECONDS)

    def test_the_writes_and_reads_share_one_limit(self):
        limits = []
        def run(command, **options):
            limits.append(options.get("timeout"))
            return subprocess.CompletedProcess(command, 0, stdout=self.kept.get(tuple(command[-2:]), "") + "\n", stderr="")
        clock = iter(range(0, 1000, 10))
        with patch.object(prepare_simulator.subprocess, "run", side_effect=run), \
                patch.object(prepare_simulator.time, "monotonic", side_effect=lambda: next(clock)), patch("builtins.print"):
            prepare_simulator.prepare("SIM", self.devices)
        settings = prepare_simulator.SETTINGS_SECONDS
        self.assertEqual(limits, [None, prepare_simulator.SIMCTL_SECONDS, prepare_simulator.BOOT_SECONDS,
                                  *[settings - 10 * step for step in range(1, 13)]])

    def test_a_device_that_kept_another_setting_fails_the_preparation(self):
        _, run = self.answering(self.kept | {("com.apple.Accessibility", "ApplicationAccessibilityEnabled"): "0"})
        with run, self.assertRaises(SystemExit) as failure:
            prepare_simulator.prepare("SIM", self.devices)
        self.assertEqual(str(failure.exception),
                         "The simulator kept {'TZ': 'UTC', 'AppleLocale': 'en_US', 'ApplicationAccessibilityEnabled': '0', "
                         "'AutomationEnabled': '1'}; UI tests need {'TZ': 'UTC', 'AppleLocale': 'en_US', "
                         "'ApplicationAccessibilityEnabled': '1', 'AutomationEnabled': '1'}.")


if __name__ == "__main__":
    unittest.main()
