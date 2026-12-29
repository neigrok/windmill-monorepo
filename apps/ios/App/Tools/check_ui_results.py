from collections import Counter
from pathlib import Path
import os
import re


# The skips a lane may hold, each with its one reason: a stack the lane does not run. What its variables are the skip says after it.
EXPECTED_SKIPS = {
    ("GymIntegrationFlowTests", "testFiniteLoadsKeepTheirValueOnThePadAndSyncBeyondTheOldLimitIncludingZero"):
        "requires tools/gym-e2e/drive_stack.py",
    ("GymIntegrationFlowTests", "testAConnectedToolsProposalAppliesFromItsRoutinesRow"):
        "requires tools/gym-e2e/drive_stack.py",
    ("GymIntegrationFlowTests", "testAConnectedToolsRemovalAsksThenRemovesItsRoutine"):
        "requires tools/gym-e2e/drive_stack.py",
    ("JournalIntegrationFlowTests", "testAPageBacksUpWaitsWhileTheServerIsAwayAndBacksUpWhenItAnswers"):
        "requires tools/local-stack/local_stack.py",
    ("RoadmapIntegrationFlowTests", "testARoadmapMadePublicIsExportedAndAnotherAccountForksItFromItsLink"):
        "requires tools/roadmap-e2e/drive_stack.py",
    ("RoadmapCoachIntegrationFlowTests", "testAConversationBegunInABrowserOpensAndATurnRunsAgainstTheStack"):
        "requires tools/coach-e2e/room_stack.py",
    ("RoadmapCoachIntegrationFlowTests", "testAProposalMintedInABrowserAppliesOnThePhone"):
        "requires tools/coach-e2e/room_stack.py",
    ("ReleaseFlowTests", "testAGrownAccountSignsInOpensAgainSignsOutAndSignsInAgain"): "requires tools/release-e2e/drive_stack.py",
    ("ReleaseFlowTests", "testAnUpdateKeepsWhatTheOlderAppHeldAndSendsItOnce"): "requires tools/release-e2e/drive_stack.py --older",
    **{(suite, case): "requires tools/roadmap-e2e/drive_stack.py" for suite, case in (
        ("RoadmapIntegrationFlowTests", "testASharedLinkOpensOnACoverInTheAppSignedOut"),
        ("RoadmapIntegrationFlowTests", "testARoadmapMadePublicOnThePhoneOpensInABrowserSignedOut"),
        ("RoadmapCoachIntegrationFlowTests", "testCoachsDirectWriteReachesABrowser"),
        ("RoadmapCoachIntegrationFlowTests", "testAProposalAppliedAwayFromTheServerLandsOnceThePhoneIsBack"),
        ("RoadmapCoachIntegrationFlowTests", "testASignedOutConversationJoinsTheAccountAtSignIn"),
        ("RoadmapSyncIntegrationFlowTests", "testARoadmapMadeSignedOutJoinsTheAccountAtSignIn"),
        ("RoadmapSyncIntegrationFlowTests", "testABrowserAndThePhoneEditOneRoadmapAtOnce"),
        ("RoadmapSyncIntegrationFlowTests", "testChangesMadeAwayToARoadmapDeletedElsewhereAreSetAside"),
        ("RoadmapSyncIntegrationFlowTests", "testADeleteLandsThoughTheAppLeavesAtOnce"),
        ("RoadmapSyncIntegrationFlowTests", "testAPlanPastedIntoNewRoadmapIsPlanted"),
        ("RoadmapSyncIntegrationFlowTests", "testStepsPastedIntoARoadmapReachABrowser"),
        ("RoadmapSyncIntegrationFlowTests", "testActivityShowsACompletionMadeInABrowserOnceItHasSynced"),
        ("RoadmapSyncIntegrationFlowTests", "testAPageHoldingWordsStaysWhenABrowserDeletesItsStep"),
        ("RoadmapSyncIntegrationFlowTests", "testASharedLinkSaysItNeedsAConnectionWhileTheServerDoesNotAnswer"),
        ("RoadmapSyncIntegrationFlowTests", "testFoldersPassBetweenThePhoneAndABrowser"),
        ("RoomsIntegrationFlowTests", "testWriteTonightAsksEachChangedFormOfGymBeforeItClosesIt"),
        ("RoomsIntegrationFlowTests", "testWriteTonightAsksAChangedRoutineUnderAMovementNotChanged"),
        ("RoomsIntegrationFlowTests", "testADoorAsksANewRoadmapWithANameBeforeItClosesIt"),
        ("RoomsIntegrationFlowTests", "testWriteTonightAsksAChangedGuideBeforeItClosesIt"),
        ("RoomsIntegrationFlowTests", "testWordsTypedToCoachAndDiscardedAtTheSignInStayOutOfTheAccount"),
        ("RoomsIntegrationFlowTests", "testTwoWorkoutsTheAccountRefusesStandOnThisPhoneAfterTheSecondSignIn"),
        ("RoomsIntegrationFlowTests", "testJournalAndRoadmapSyncWhileGymAsksForAnUpdateAndWhileItIsGone"),
    )},
    **{("GymCoachIntegrationFlowTests", case): "requires tools/coach-e2e/gym_stack.py" for case in (
        "testAQuestionIsAnsweredAndItsCallsWriteOnThePhone",
        "testAPictureIsSeenAndStopEndsTheTurn",
        "testAConnectionLostMidRoundIsFoundAgain",
        "testAnAppEndedInItsLastRoundReadsItsAnswerBack",
        "testAnAppEndedAsAQuestionIsTypedKeepsItAndItsPhoto",
        "testTheAllowanceUsedUpGivesTheQuestionBack",
    )},
    **{("JournalTalkIntegrationFlowTests", case): "requires tools/talk-e2e/talk_stack.py" for case in (
        "testATakeEndsWithItsWordsOnThePage",
        "testATakeTheAllowanceCutsKeepsItsWords",
        "testACutConnectionsTakeGoesOnInANewSession",
        "testAConnectionThatDiesSilentlyIsBridged",
        "testATakeTheAppWasEndedDuringIsRecoveredFromTheService",
    )},
}


def expected_tests(selection, sources):
    selected = re.findall(r"-only-testing:WindmillUITests/(\w+)(?:/(\w+))?(?=\s|$)", selection)
    classes = Counter(name for name, _ in selected)
    whole = {name for name, method in selected if not method}
    assert selected and len(set(selected)) == len(selected) and all(classes[name] == 1 for name in whole), \
        "Select each UI class or method exactly once, and a class either whole or by its methods."
    found = set()
    expected = Counter()
    for source in sources.rglob("*.swift"):
        text = source.read_text()
        declared = re.findall(r"\bclass\s+(\w+)\s*:\s*XCTestCase", text)
        if not declared or declared[0] not in classes:
            continue
        assert len(declared) == 1, f"Expected one UI test class in {source}"
        assert declared[0] not in found, f"Duplicate UI class: {declared[0]}"
        found.add(declared[0])
        methods = re.findall(r"\bfunc\s+(test\w+)\s*\(", text)
        named = [method for name, method in selected if name == declared[0] and method]
        assert set(named) <= set(methods), f"Selected methods missing from {declared[0]}: {set(named) - set(methods)}"
        expected.update((declared[0], method) for method in (named or methods))
    assert found == set(classes), f"Missing UI classes: {set(classes) - found}"
    assert expected and all(count == 1 for count in expected.values()), f"Duplicate or missing UI methods: {expected}"
    return expected


def differences(expected, observed):
    missing, extra = sorted((expected - observed).elements()), sorted((observed - expected).elements())
    return f"missing {missing}, not selected or repeated {extra}"


def check_results(log, expected, *, load_fixture_requested=False):
    prefix = r"Test Case '-\[WindmillUITests\.(\w+) (test\w+)\]' "
    started = Counter(re.findall(prefix + r"started\.", log))
    passed = Counter(re.findall(prefix + r"passed ", log))
    skipped = Counter(re.findall(prefix + r"skipped ", log))
    failed = Counter(re.findall(prefix + r"failed ", log))
    reasons = Counter(re.findall(r"-\[WindmillUITests\.(\w+) (test\w+)\] : Test skipped - ([^\r\n]+?)(?: for WM_[\w, ]+)?[\r\n]", log))
    assert started == expected, f"UI tests started differ from the selection: {differences(expected, started)}"
    assert not failed, f"UI failures: {failed}"
    assert passed + skipped == expected, f"UI tests passed or skipped differ from the selection: {differences(expected, passed + skipped)}"
    assert all(test in EXPECTED_SKIPS for test in skipped), f"Unexpected skipped UI tests: {skipped}"
    assert not load_fixture_requested or not skipped, "The requested finite-load fixture must pass, never skip."
    allowed_reasons = Counter({(*test, EXPECTED_SKIPS[test]): count for test, count in skipped.items()})
    assert reasons == allowed_reasons, f"UI skip reasons differ: expected={allowed_reasons}, observed={reasons}"
    return passed, skipped


if __name__ == "__main__":
    expected = expected_tests(os.environ["UI_TEST_SELECTION"], Path(__file__).resolve().parent.parent / "UITests")
    passed, skipped = check_results(Path(os.environ["UI_TEST_LOG"]).read_text(), expected,
        load_fixture_requested=bool(os.environ.get("WM_GYM_LOAD_CASES")))
    print(f"UI results: {sum(passed.values())} passed, {sum(skipped.values())} expected skips; every selected test ran exactly once.")
