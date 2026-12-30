import pathlib, shutil, subprocess, sys
import xml.etree.ElementTree as xml

APP = "apps/android/app/src/main/kotlin/works/windmill/app/"
PAGE = "apps/android/journal/src/main/kotlin/works/windmill/journal/"
KEEPER, KEPT = APP + "EchoKeeper.kt", APP + "KeptJournal.kt"
ASK, ANSWERS, STORED = APP + "KeptAiServices.kt", APP + "ai/AiAnswersKeeper.kt", APP + "StoredJournal.kt"
BACK, SHEET, ROOM = PAGE + "LookingBack.kt", PAGE + "EchoSheet.kt", PAGE + "JournalPage.kt"
WALK, WORDS, DATE, DAY = PAGE + "Walk.kt", PAGE + "PageWords.kt", PAGE + "DateLine.kt", PAGE + "EarlierPage.kt"

APP_TESTS = ("app", ":app:testProbeUnitTest")
PAGE_TESTS = ("journal", ":journal:testDebugUnitTest")

PLANTS = {
    "keeper": ([(APP_TESTS, ["*EchoKeeperTest"])], [
        ("nothing in the keeper", []),
        ("the account of an answer is dropped, and it goes for whoever is there", [(KEEPER, "journal.noEchoes()?.takeIf { it.account() == account } ?: return false", "journal.noEchoes() ?: return false"), (KEEPER, "vault.holding(account)", "vault.holding(none.account())")]),
        ("nobody who left is let go of", [(KEEPER, "if (left.account() == journal.noEchoes()?.account()) return false", "if (left.account().isNotEmpty()) return false")]),
        ("what is awaited outlives its person", [(KEEPER, "        arrivedOn = null\n        awaited.value = null\n", "        arrivedOn = null\n")]),
        ("calls go side by side", [(KEEPER, "account: String): Boolean = carrying.withLock {", "account: String): Boolean = run {")]),
        ("asked before the person said it may be", [(KEEPER, "if (!now.isOnline || aiAnswers.ask(AiUse.OPEN_JOURNAL) != null) return@collectLatest", "if (!now.isOnline) return@collectLatest")]),
        ("asked without a network", [(KEEPER, "if (!now.isOnline || aiAnswers.ask(AiUse.OPEN_JOURNAL) != null) return@collectLatest", "if (aiAnswers.ask(AiUse.OPEN_JOURNAL) != null) return@collectLatest")]),
        ("new ones are looked for where echoes are off", [(KEEPER, "if (now.isEchoesOn == true)", "if (now.isEchoesOn != null)")]),
        ("a silent service is asked as often as ever", [(KEEPER, "(pause * 2).coerceAtMost(LONGEST_PAUSE)", "pause")]),
        ("the pauses grow without an end", [(KEEPER, "(pause * 2).coerceAtMost(LONGEST_PAUSE)", "pause * 2")]),
        ("ten minutes too long", [(KEEPER, "LONGEST_COMING = 70.minutes", "LONGEST_COMING = 80.minutes")]),
        ("new ones come unsaid", [(KEEPER, "if (on(page).any { it.day !in days }) arrivedOn = page", "if (on(page).none { it.day !in days }) arrivedOn = page")]),
        ("the first list is said to be new", [(KEEPER, "before?.map(Echo::day) ?: return true", "before.orEmpty().map(Echo::day)")]),
        ("the network's return begins no wait", [(KEEPER, "it?.copy(since = it.since ?: clock.markNow())", "it")]),
        ("a save without a network begins its wait", [(KEEPER, "clock.markNow().takeIf { isOnline }", "clock.markNow()")]),
        ("useful is said again of what was useful", [(KEEPER, "on(day).filterNot(Echo::isUseful).all", "on(day).all")]),
        ("a failure is not told", [(KEEPER, "        heard.failure?.let { tell(AppEvent.ApiRequestFailed(asked.operation, it, status, took)) }\n", "")]),
        ("a call that failed passes for one that was done", [(KEEPER, "known = heard.echoes ?: return false", "known = heard.echoes ?: known")]),
        ("nobody hears of an echo that was followed", [(KEEPER, "carry(EchoCall.Open(from.toString(), echo.day.toString()), account)", "account.length")]),
        ("the page and the echo change places", [(KEEPER, "EchoCall.Open(from.toString(), echo.day.toString())", "EchoCall.Open(echo.day.toString(), from.toString())")]),
        ("the words of an echo end one later", [(STORED, "echo.start.toInt() until echo.end.toInt()", "echo.start.toInt()..echo.end.toInt()")]),
    ]),
    "sheet": ([(PAGE_TESTS, ["*LookingBackTest", "*EchoSheetTest"])], [
        ("nothing in the sheet", []),
        ("the count never closes", [(BACK, "if (day == this.day && height != SheetHeight.Down) return close()", "if (day != this.day && height == SheetHeight.Down) this.day = day")]),
        ("the echoes of any page are introduced", [(BACK, "introduces = day == tonight && echoes.areFirst()", "introduces = echoes.areFirst()")]),
        ("no echoes are introduced", [(BACK, "introduces = day == tonight && echoes.areFirst()", "introduces = day != tonight && echoes.areFirst()")]),
        ("opening them does not count as seeing them", [(BACK, "            echoes.arrivalSeen()\n            echoes.tell(EchoStep.Opened)", "            echoes.tell(EchoStep.Opened)")]),
        ("useful is said twice", [(BACK, "verdict == Verdict.Useful && on(day).all(Echo::isUseful)", "verdict == Verdict.Useful && on(day).isEmpty()")]),
        ("a page takes a second answer", [(BACK, "if (isAnswering(day) || isSaid) return", "if (isSaid) return")]),
        ("the sheet stays though nothing is useful", [(BACK, "            hasFailed = false\n            letDown()\n        }\n\n        scope.launch {", "            hasFailed = false\n        }\n\n        scope.launch {")]),
        ("an answer that failed is told of nobody", [(BACK, "hasFailed = !isTaken", "hasFailed = isTaken && !isTaken")]),
        ("a useful that failed is told as well", [(BACK, "if (answers.remove(day) == Verdict.NotUseful)", "if (answers.remove(day) != null)")]),
        ("whoever left leaves their day", [(BACK, "        letDown()\n        day = null\n", "        letDown()\n")]),
        ("whoever left leaves the sheet up", [(BACK, "        letDown()\n        day = null\n", "        day = null\n")]),
        ("whoever left leaves their failure", [(BACK, "        introduces = false\n        hasFailed = false\n        answers.clear()", "        introduces = false\n        answers.clear()")]),
        ("whoever left leaves their answer", [(BACK, "        answers.clear()\n", "")]),
        ("an echo is told of each time", [(BACK, "if (shown.add(day to echo.day)) echoes.tell(EchoStep.Shown)", "echoes.tell(EchoStep.Shown)")]),
        ("an echo is told of once for good", [(BACK, "        shown.clear()\n        echoes.watch()", "        echoes.watch()")]),
        ("a sheet that is down is closed again", [(BACK, "        if (height == SheetHeight.Down) return\n\n        letDown()", "        letDown()")]),
        ("a sheet without echoes stays", [(SHEET, "if (echoes.isEmpty()) lookingBack.letDown()", "if (echoes.isEmpty() && day.year < 0) lookingBack.letDown()")]),
        ("the answers do not rest while one is on its way", [(SHEET, "isResting = lookingBack.isAnswering(day)", "isResting = false")]),
        ("the sheet stays before the keyboard", [(ROOM, "            lookingBack.close()\n            walk.end()\n", "            walk.end()\n")]),
        ("the page under the sheet does not rise", [(ROOM, "if (isUnderSheet) list.standClear(", "if (isUnderSheet && read == null) list.standClear(")]),
    ]),
    "asks": ([(APP_TESTS, ["*KeptJournalTest", "*KeptAiServicesTest"])], [
        ("nothing in the question", []),
        ("the page does not wait", [(KEPT, "isWaiting = ask != null", "isWaiting = false")]),
        ("the wish to write does not wait", [(KEPT, "asksToWrite = asksToWrite && isAskKnown", "asksToWrite = asksToWrite")]),
        ("the question does not wait for the account", [(KEPT, "        if (ask != null) withTimeoutOrNull(LongestSilence) { snapshotFlow { aiAnswers.isReading }.first { !it } }\n", "")]),
        ("the question waits for the account for good", [(KEPT, "withTimeoutOrNull(LongestSilence) { snapshotFlow", "run { snapshotFlow")]),
        ("answers that come later change nothing", [(KEPT, "LaunchedEffect(aiAnswers?.answers, aiAnswers?.isReading)", "LaunchedEffect(aiAnswers?.answers != null)")]),
        ("only other answers are looked at", [(KEPT, "LaunchedEffect(aiAnswers?.answers, aiAnswers?.isReading)", "LaunchedEffect(aiAnswers?.answers)")]),
        ("an answer does not free the page", [(KEPT, "onAnswered = { ask = null }", "onAnswered = { }")]),
        ("a second question goes down at once", [(ASK, "        asked = ask\n        choosing = Choosing.Not\n", "        asked = ask\n")]),
        ("a question stays without what waited for it", [(ASK, "isOpen = ask != null && choosing != Choosing.Kept", "isOpen = choosing != Choosing.Kept")]),
        ("a reading never ends", [(ANSWERS, "            readings -= 1\n", "")]),
        ("a reading is never under way", [(ANSWERS, "val isReading get() = readings > 0", "val isReading get() = readings > 99")]),
    ]),
    "walk": ([(PAGE_TESTS, ["*WalkTest", "*EchoSheetTest", "*PicturesTest.the page that an echo led to", "*JournalPageTest"])], [
        ("nothing in the walk", []),
        ("Back closes the app", [(ROOM, "BackHandler(enabled = walk.isOn,", "BackHandler(enabled = walk.isOn && field.isWritten,")]),
        ("the page that was left is no stop", [(WALK, "if (from == tonight) listOf(echo.day) else listOf(from, echo.day)", "listOf(echo.day).filter { from <= tonight }")]),
        ("tonight is a stop of its own", [(WALK, "if (from == tonight) listOf(echo.day) else listOf(from, echo.day)", "listOf(from, echo.day).filter { from <= tonight }")]),
        ("words are lit for a person who went elsewhere", [(WALK, "if (!isOn || at != stops.last()) return", "if (!isOn) return")]),
        ("a walk without pages goes on", [(WALK, "if (left.isEmpty()) end() else stops = left", "if (left.isNotEmpty()) stops = left")]),
        ("a page that is gone stays on the way", [(WALK, "if (left.isEmpty()) end() else stops = left", "if (left.isEmpty()) end()")]),
        ("a walk that is over is kept", [(WALK, "if (walk.isOn) listOfNotNull", "if (walk.stops.isNotEmpty()) listOfNotNull")]),
        ("a stop led back to keeps those after it", [(WALK, "stops.take(stops.indexOf(stop) + 1)", "stops.take(stops.size)")]),
        ("half a month is none", [(DATE, "if (sinceThen >= untilNext)", "if (sinceThen > untilNext + 1)")]),
        ("a year is twelve months", [(DATE, "if (months >= 12)", "if (months > 12)")]),
        ("less than half a week is no week", [(DATE, "weeks.coerceAtLeast(1)", "weeks")]),
        ("the words are lit for too short", [(WORDS, "2_600.milliseconds", "2_000.milliseconds")]),
        ("the words stay lit", [(WORDS, "        light.animateTo(0f, tween(TURNS_IN_MS))\n        dim()\n", "        light.animateTo(0f, tween(TURNS_IN_MS))\n")]),
        ("the light begins in the wrong place", [(WORDS, "val passage = text.getPathForRange(lit.first, lit.last + 1)", "val passage = text.getPathForRange(0, lit.last + 1)")]),
        ("the page's line is not where TalkBack goes on", [(DAY, "if (comesHere) focus.requestFocus()", "if (comesHere && page.words.isEmpty()) focus.requestFocus()")]),
        ("whoever writes is still on the walk", [(ROOM, "            lookingBack.close()\n            walk.end()\n", "            lookingBack.close()\n")]),
        ("a count opened leaves the walk on", [(ROOM, "                    walk.end()\n                    lookingBack.pressCount(", "                    lookingBack.pressCount(")]),
        ("nobody hears of the way back", [(ROOM, "        walk.end()\n        lookingBack.goBack()\n        scope.launch { list.animateScrollToFoot", "        walk.end()\n        scope.launch { list.animateScrollToFoot")]),
        ("the sheet comes back full", [(BACK, "    fun reopen(day: LocalDate) {\n        this.day = day\n        height = SheetHeight.Half", "    fun reopen(day: LocalDate) {\n        this.day = day\n        height = SheetHeight.Full")]),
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
