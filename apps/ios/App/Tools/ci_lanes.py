import argparse
from collections import Counter
import json
from pathlib import Path
import re
import sys

# What each iOS CI run tests, one lane per simulator. A pull request and main run the App's unit tests in one lane and the smoke
# methods with SyncProbe's own tests in another; iOS nightly runs every standard UI class exactly once across three lanes balanced
# on measured class times: the unit tests in one, SyncProbe's tests in another, the nightly classes in the third. A pull request
# that changes only the App's own files skips iOS CI's packages job.

SMOKE = {
    "OnboardingFlowTests": ["testFirstLaunchFourScreensThenWhereToStart"],
    "ShellFlowTests": [
        "testRoomsSwitchAndTheLastRoomPersistsAcrossRelaunch",
        "testCompletingAndResettingAStepOnItsPageKeepThePage",
        "testAPhoneHoldingLearnToSailShowsItsBoardAndAgainWithNoNetwork",
    ],
    "GymWorkoutFlowTests": ["testPagerAndAssembly", "testSavingTwiceSavesOnce"],
    "GymCoachFlowTests": ["testFreshCanvasKeepsThePendingAnswerAndDraftInHistory"],
    "JournalFlowTests": [
        "testWritingPersistsAndErasingItRemovesTheDayAfterRelaunch",
        "testAnonymousKeepEmailBackupAndSignOutReturn",
    ],
    "JournalTalkFlowTests": ["testAPressWritesTheWordsOnTodaysPageAndStopKeepsThemForTypingAfter"],
    "RoadmapFlowTests": ["testTheBarShowsTheGraphATapSelectsAStepAndItsRowOpensItsPage"],
    "RoadmapCoachFlowTests": ["testAQuestionFromTheBoardStreamsItsAnswerIntoItsChat"],
}

# Minutes by the class times of 2026-12-27 on the xcode-27 image: gym-journal holds 51 of UI and the unit tests' 19, roadmap-shell
# 57 of UI and SyncProbe's build and tests' 4, nightly 41 of UI, the nightly classes' 22 among them.
FULL = {
    "gym-journal": [
        "GymWorkoutFlowTests", "GymIntegrationFlowTests", "GymCoachFlowTests", "GymAnonymousCoachFlowTests", "GymCoachIntegrationFlowTests",
        "GymRecoveryFlowTests", "WorkoutActivityFlowTests", "WorkoutOutsideFlowTests", "JournalFlowTests",
        "JournalIntegrationFlowTests", "JournalTalkFlowTests", "JournalTalkIntegrationFlowTests", "JournalEchoFlowTests",
    ],
    "roadmap-shell": [
        "AccountFlowTests", "OfflineFlowTests", "OnboardingFlowTests", "RoadmapFlowTests",
        "RoadmapNestedFlowTests", "RoadmapSharingFlowTests", "RoadmapProposalFlowTests", "RoadmapCoachFlowTests",
        "RoadmapLandingFlowTests", "RoadmapIntegrationFlowTests", "RoadmapCoachIntegrationFlowTests",
        "RoadmapSyncIntegrationFlowTests", "RoomsIntegrationFlowTests", "ReleaseFlowTests",
    ],
    "nightly": ["ShellFlowTests"],
}
UNIT_LANE = "gym-journal"
PROBE_LANE = "roadmap-shell"
NIGHTLY_LANE = "nightly"

# The opt-in classes skip unless the runner sees their variable: the design captures and the Graph's and the Board's benchmarks,
# which Tools/graph_bench.sh and Tools/board_bench.sh run, and the nightly classes, which iOS nightly runs.
OPT_IN = {
    "DesignCapture": ("DesignCapture/DesignCapture.swift", "WM_DESIGN_CAPTURE"),
    "NightlyFlowTests": ("NightlyFlowTests.swift", "WM_NIGHTLY_UI"),
    "GymNightlyFlowTests": ("GymNightlyFlowTests.swift", "WM_NIGHTLY_UI"),
    "RoadmapGraphBenchmarks": ("RoadmapGraphBenchmarks.swift", "WM_GRAPH_BENCH"),
    "RoadmapBoardBenchmarks": ("RoadmapBoardBenchmarks.swift", "WM_BOARD_BENCH"),
}
NIGHTLY = ["NightlyFlowTests", "GymNightlyFlowTests"]


def only_testing(classes=(), methods=None):
    selected = [f"-only-testing:WindmillUITests/{name}" for name in classes]
    selected += [f"-only-testing:WindmillUITests/{name}/{method}" for name, names in (methods or {}).items() for method in names]
    return " ".join(selected)


def lane(name, ui="", unit=False, probe=False, nightly=False):
    return {"lane": name, "ui": ui, "unit": unit, "probe": probe, "nightly": nightly}


def lanes(run):
    if run in ("pull-request", "main"):
        return [lane("unit", unit=True), lane("smoke", ui=only_testing(methods=SMOKE), probe=True)]
    if run == "nightly":
        return [lane(name, ui=only_testing(classes + NIGHTLY if name == NIGHTLY_LANE else classes), unit=name == UNIT_LANE,
                     probe=name == PROBE_LANE, nightly=name == NIGHTLY_LANE) for name, classes in FULL.items()]
    raise SystemExit(f"Unknown run {run!r}: pull-request, main or nightly.")


# The packages job reads three kinds of App file: the layering test judges the App's project, the domain kit's tests run the
# App's tools, and the SyncProbe build compiles the App folders SyncProbe's project names. A list shorter than the pull
# request's count of changed files is cut off, so it runs the job.
def needs_packages(changed, expected, probe_project):
    probe = [f"apps/ios/App/{folder}/" for folder in re.findall(r"path: \.\./App/(\S+)", probe_project)]
    read = ("apps/ios/App/project.yml", "apps/ios/App/Tools/", *probe)
    return len(changed) != expected or any(not path.startswith("apps/ios/App/") or path.startswith(read) for path in changed)


def differences(expected, actual):
    missing, extra = sorted(set(expected) - set(actual)), sorted(set(actual) - set(expected))
    twice = sorted(name for name, count in Counter(actual).items() if count > 1)
    return f"missing {missing}, not expected {extra}, named twice {twice}"


def check(tests):
    sources = {path: path.read_text() for path in tests.rglob("*.swift")}
    declared = Counter(name for text in sources.values() for name in re.findall(r"\bclass\s+(\w+)\s*:\s*XCTestCase", text))
    for name, (file, variable) in OPT_IN.items():
        guard = f'try XCTSkipUnless(ProcessInfo.processInfo.environment["{variable}"] == "1"'
        assert declared.pop(name, 0) == 1 and guard in (tests / file).read_text(), f"{name} must stay opt-in behind {variable}"
    full = [name for classes in FULL.values() for name in classes]
    assert declared and Counter(full) == declared, \
        f"FULL in apps/ios/App/Tools/ci_lanes.py must name each standard UI class once: {differences(declared, full)}"
    absent = sorted({UNIT_LANE, PROBE_LANE, NIGHTLY_LANE} - set(FULL))
    assert not absent, f"The unit tests, SyncProbe's tests or the nightly classes run in {absent}, which the full run does not name"
    assert set(NIGHTLY) == {name for name, (_, variable) in OPT_IN.items() if variable == "WM_NIGHTLY_UI"}, f"Nightly runs {NIGHTLY}"
    for name, methods in SMOKE.items():
        assert name in declared, f"SMOKE in apps/ios/App/Tools/ci_lanes.py names {name}, which is not a standard UI class"
        text = next((text for text in sources.values() if re.search(rf"\bclass\s+{name}\s*:\s*XCTestCase", text)), "")
        undeclared = [method for method in methods if not re.search(rf"\bfunc\s+{method}\s*\(", text)]
        twice = sorted(method for method, count in Counter(methods).items() if count > 1)
        assert not undeclared and not twice, \
            f"SMOKE in apps/ios/App/Tools/ci_lanes.py names {name} methods it does not declare {undeclared}, or names {twice} twice"


def main():
    parser = argparse.ArgumentParser(description="The lanes of the App's iOS CI test runs, and the check that they cover every UI class.")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check", help="Every standard UI class runs once each night, the opt-in ones keep their guards, every smoke method exists.")
    listing = commands.add_parser("lanes", help="The run's lanes as JSON, for a workflow matrix.")
    listing.add_argument("run", choices=["pull-request", "main", "nightly"])
    packages = commands.add_parser("packages", help="Whether a pull request needs the packages job: true or false.")
    packages.add_argument("--changed-files", type=int, required=True, help="The pull request's count of changed files.")
    arguments = parser.parse_args()
    if arguments.command == "check":
        check(Path(__file__).resolve().parents[1] / "UITests")
        print(f"UI lanes: {sum(map(len, FULL.values()))} classes run once each night, {sum(map(len, SMOKE.values()))} smoke methods exist.")
    elif arguments.command == "packages":
        probe_project = (Path(__file__).resolve().parents[2] / "SyncProbe/project.yml").read_text()
        changed = [line.strip() for line in sys.stdin if line.strip()]
        print("true" if needs_packages(changed, arguments.changed_files, probe_project) else "false")
    else:
        json.dump(lanes(arguments.run), sys.stdout)
        print()


if __name__ == "__main__":
    main()
