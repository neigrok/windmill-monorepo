import pathlib, shutil, subprocess, sys
import xml.etree.ElementTree as xml

APP = "apps/android/app/src/main/kotlin/works/windmill/app/"
PAGE = "apps/android/journal/src/main/kotlin/works/windmill/journal/"
KEEPER, STORED, WHOLE = APP + "EchoKeeper.kt", APP + "StoredJournal.kt", APP + "WindmillApplication.kt"
TALK, HANDS = APP + "talk/TalkKeeper.kt", APP + "talk/JournalTalk.kt"
BACK, SHEET, ROOM = PAGE + "LookingBack.kt", PAGE + "EchoSheet.kt", PAGE + "JournalPage.kt"

APP_TESTS = ("app", ":app:testProbeUnitTest")
PAGE_TESTS = ("journal", ":journal:testDebugUnitTest")

PLANTS = {
    "keeper": ([(APP_TESTS, ["*EchoKeeperTest"])], [
        ("nothing in the keeper", []),
        ("what is awaited is looked up for anybody", [(KEEPER, "words?.leftTo(account)?.let { lookFor", "words?.let { lookFor")]),
        ("what is awaited is nobody's", [(KEEPER, "Awaited(journal.noEchoes()?.account(), day", "Awaited(null, day")]),
        ("what somebody else wrote is left to anybody", [(KEEPER, "            else -> null\n", "            else -> this\n")]),
        ("what was written signed out is left to nobody", [(KEEPER, "null -> copy(account = account)", "null -> null")]),
        ("what was written signed out is left to everybody", [(KEEPER, "null -> copy(account = account)", "null -> this")]),
        ("whoever leaves keeps what is awaited", [(KEEPER, "        awaited.update { it?.leftTo(journal.noEchoes()?.account()) }\n", "")]),
        ("what is new is measured against another's echoes", [(KEEPER, "known?.takeIf { it.account() == account }?.let { on(page) }", "known?.let { on(page) }")]),
        ("what was found for whoever left is held on to", [(KEEPER, "            known = null\n            arrivedOn = null\n", "            arrivedOn = null\n")]),
        ("what was new for whoever left is new for the next", [(KEEPER, "            known = null\n            arrivedOn = null\n", "            known = null\n")]),
        ("whoever left leaves their failure", [(BACK, "        introduces = false\n        hasFailed = false\n        answers.clear()", "        introduces = false\n        answers.clear()")]),
        ("whoever left leaves their day", [(BACK, "        letDown()\n        day = null\n", "        letDown()\n")]),
        ("the page hears of nobody who left", [(KEEPER, "            arrivedOn = null\n            return true\n", "            arrivedOn = null\n            return false\n")]),
        ("calls go side by side", [(KEEPER, "account: String): Boolean = carrying.withLock {", "account: String): Boolean = run {")]),
        ("the first list is said to be new", [(KEEPER, "before?.map(Echo::day) ?: return true", "before.orEmpty().map(Echo::day)")]),
        ("useful is said again of what was useful", [(KEEPER, "on(day).filterNot(Echo::isUseful).all", "on(day).all")]),
        ("the words of an echo end one later", [(STORED, "echo.start.toInt() until echo.end.toInt()", "echo.start.toInt()..echo.end.toInt()")]),
    ]),
    "sheet": ([(PAGE_TESTS, ["*LookingBackTest", "*EchoSheetTest"])], [
        ("nothing in the sheet", []),
        ("opening them does not count as seeing them", [(BACK, "            echoes.arrivalSeen()\n            echoes.tell(EchoStep.Opened)", "            echoes.tell(EchoStep.Opened)")]),
        ("a sheet without echoes stays", [(SHEET, "if (echoes.isEmpty()) lookingBack.letDown()", "if (echoes.isEmpty() && day.year < 0) lookingBack.letDown()")]),
        ("the answers do not rest while one is on its way", [(SHEET, "isResting = lookingBack.isAnswering(day)", "isResting = false")]),
        ("the answers rest for good", [(SHEET, "isResting = lookingBack.isAnswering(day)", "isResting = held.any(Echo::isUseful) || lookingBack.isAnswering(day)")]),
        ("whoever writes is still on the walk", [(ROOM, "            lookingBack.close()\n            walk.end()\n", "            lookingBack.close()\n")]),
        ("a count opened leaves the walk on", [(ROOM, "                    walk.end()\n                    lookingBack.pressCount(", "                    lookingBack.pressCount(")]),
    ]),
    "talk": ([(APP_TESTS, ["*TalkKeeperTest", "*TalkInAppTest"])], [
        ("nothing in Talk", []),
        ("Talk hears of nobody who left", [(WHOLE, "        talk?.hear(TalkHeard.Woke)\n", "")]),
        ("whoever left is heard on", [(TALK, "            TalkOrder.LetGoOfAll -> {\n                listening?.cancel()\n", "            TalkOrder.LetGoOfAll -> {\n")]),
        ("what whoever left waits for comes to the next", [(TALK, "                carried.values.forEach(Job::cancel)\n                carried.clear()\n", "")]),
        ("a press that is owed goes on for anybody", [(HANDS, "isOwed && account.whose is Whose.Persons && account.progress", "isOwed && account.progress")]),
        ("a press that is owed is owed whoever answers", [(HANDS, "isOwed = it == OfferTurn.SignedIn", "isOwed = true")]),
    ]),
}


def changed(changes):
    texts = {}
    for file, old, new in changes:
        text = texts.get(file) or pathlib.Path(file).read_text()
        assert text.count(old) == 1, (file, old, text.count(old))
        texts[file] = text.replace(old, new)
    return texts


def ran(suites):
    passed, failed, output = 0, [], ""
    for (module, task), tests in suites:
        results = pathlib.Path("apps/android", module, "build/test-results")
        shutil.rmtree(results, ignore_errors=True)
        chosen = " ".join(f"--tests '{test}'" for test in tests)
        limited = f"ulimit -v 60000000; exec timeout --kill-after=10 900 ./gradlew --no-daemon -q {task} {chosen} --continue"
        output += subprocess.run(["bash", "-c", limited], cwd="apps/android", capture_output=True, text=True, errors="replace").stderr
        for file in results.rglob("*.xml"):
            for case in xml.parse(file).getroot().iter("testcase"):
                if case.find("failure") is None and case.find("error") is None:
                    passed += 1
                else:
                    failed.append(case.get("name"))
    return passed, failed, output


def run(part):
    suites, plants = PLANTS[part]
    broken = False
    for name, changes in plants:
        kept = {file: pathlib.Path(file).read_text() for file, _, _ in changes}
        for file, text in changed(changes).items():
            pathlib.Path(file).write_text(text)
        passed, failed, output = ran(suites)
        for file, text in kept.items():
            pathlib.Path(file).write_text(text)

        if passed + len(failed) == 0:
            errors = [line for line in output.splitlines() if line.startswith("e: ")] or output.splitlines()[-8:]
            print(f"PLANT {name} -> DOES NOT BUILD, OR RAN TOO LONG\n" + "\n".join(errors[:8]), flush=True)
            broken = True
            continue
        verdict = f"caught, {len(failed)} of {passed + len(failed)} failed: {'; '.join(failed[:3])}" if failed else f"lived, {passed} passed"
        print(f"PLANT {name} -> {verdict}", flush=True)
        broken |= not changes and bool(failed)
    sys.exit(broken)


if __name__ == "__main__":
    if sys.argv[1] == "check":
        for part, (_, plants) in PLANTS.items():
            for name, changes in plants:
                changed(changes)
            print(part, len(plants) - 1)
    else:
        run(sys.argv[1])
