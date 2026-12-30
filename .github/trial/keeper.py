import pathlib, shutil, subprocess, sys
import xml.etree.ElementTree as xml

APP = "apps/android/app/src/main/kotlin/works/windmill/app/"
ROOM = "apps/android/journal/src/main/kotlin/works/windmill/journal/"
KEEPER, LINE, HANDS = APP + "talk/TalkKeeper.kt", APP + "talk/TalkLine.kt", APP + "talk/JournalTalk.kt"
BEHIND, WHOLE = APP + "behind/WorkBehind.kt", APP + "WindmillApplication.kt"
NET = "apps/android/system/src/main/kotlin/works/windmill/system/OkHttpNetwork.kt"
PAGE, FINGER, KEY, FOOT = ROOM + "JournalPage.kt", ROOM + "talk/TalkFinger.kt", ROOM + "talk/TalkKey.kt", ROOM + "talk/TalkFoot.kt"
SAYS, SHOWN, TALK = ROOM + "talk/TalkAnswers.kt", ROOM + "talk/TalkLine.kt", ROOM + "talk/Talk.kt"

APP_TESTS = ("app", ":app:testProbeUnitTest")
NET_TESTS = ("system", ":system:testDebugUnitTest")
ROOM_TESTS = ("journal", ":journal:testDebugUnitTest")

PLANTS = {
    "keeper": ([(APP_TESTS, ["*TalkKeeperTest", "*TalkInAppTest", "*WorkBehindTest"]), (NET_TESTS, ["*OkHttpNetworkTest"])], [
        ("nothing in the keeper", []),
        ("the microphone stays open", [(KEEPER, "TalkOrder.CloseMicrophone -> listening?.cancel()", "TalkOrder.CloseMicrophone -> listening?.start()")]),
        ("a take that is let go of whole keeps its microphone", [(KEEPER, "                listening?.cancel()\n                carried.values", "                carried.values")]),
        ("a take that is let go of whole keeps its door", [(KEEPER, "                carried.values.forEach(Job::cancel)\n", "")]),
        ("a request that is let go of goes on", [(KEEPER, "carried.remove(order.number)?.cancel()", "carried.remove(order.number)")]),
        ("a sound passes what happened before it", [(KEEPER, "                    happened.onReceive { it }\n                    sounds.onReceive { TalkHeard.Frame(it) }", "                    sounds.onReceive { TalkHeard.Frame(it) }\n                    happened.onReceive { it }")]),
        ("the microphone does not wait for the one before", [(KEEPER, "            before?.join()\n\n", "")]),
        ("a sound does not wait for the one before to leave", [(LINE, "                socket.untilTaken()\n", "")]),
        ("a sound that left is told of nobody", [(LINE, "                hear(TalkHeard.Sent(number))\n", "")]),
        ("the network never says that it is full", [(NET, "while (socket.queueSize() > 0) delay(BETWEEN_LOOKS)", "while (socket.queueSize() < 0) delay(BETWEEN_LOOKS)")]),
        ("the door stays open after its call", [(LINE, "                    opening.socket.close()\n", "                    opening.socket.said\n")]),
        ("another protocol is spoken", [(LINE, 'PROTOCOL = "wm-live.v1"', 'PROTOCOL = "wm-live.v2"')]),
        ("the protocol is not named", [(NET, '.header("Sec-WebSocket-Protocol", request.protocol)', "")]),
        ("a silent service is waited for", [(NET, "pingInterval(request.longestSilence.toJavaDuration())", "pingInterval(request.longestSilence.toJavaDuration().multipliedBy(100))")]),
        ("a service that is silent counts as broken", [(NET, "if (t is SocketTimeoutException) SocketEnd.Unanswered else SocketEnd.Broken", "if (t is SocketTimeoutException) SocketEnd.Broken else SocketEnd.Broken")]),
        ("a door that is refused says no status", [(NET, "Opening.Refused(response?.code)", "Opening.Refused(response?.code?.takeIf { it < 0 })")]),
        ("the question for the microphone is taken twice", [(KEEPER, "asksMicrophone.compareAndSet(expect = true, update = false)", "asksMicrophone.value")]),
        ("the question stays without its press", [(KEEPER, "        if (!turn.shown.isChecking) asksMicrophone.value = false\n", "")]),
        ("the room does not read what was written", [(KEEPER, "if (LaneName.JOURNAL in turn.turn.changed) onWritten()", "if (turn.turn.changed.isEmpty()) onWritten()")]),
        ("Talk does not wake", [(KEEPER, "scope.launch { wakeAfter(it) }", "scope.launch { wakeAfter(it * 1000UL) }")]),
        ("the process may end while words still come", [(KEEPER, "if (isNeeded) staying.begin() else staying.end()", "if (!isNeeded) staying.end()")]),
        ("the process is held for good", [(KEEPER, "if (isNeeded) staying.begin() else staying.end()", "if (isNeeded) staying.begin()")]),
        ("the end of a take lets go of Coach too", [(BEHIND, "        wanted.value -= by\n", "        wanted.value = emptySet()\n")]),
        ("the job does not wait for the second work", [(BEHIND, "            wanted.first { it.isEmpty() }\n", "")]),
        ("whoever leaves the app is still heard", [(WHOLE, "                    journalTalk?.leaveFront()\n", "")]),
        ("only the take hears that the app was left", [(WHOLE, "journalTalk?.leaveFront()", "talk?.hear(works.windmill.core.TalkHeard.LeftFront)")]),
        ("a press comes before what was typed is kept", [(HANDS, "if (writing?.handsOver() == true && isOnItsWay)", "if (writing?.handsOver() != null && isOnItsWay)")]),
        ("a press writes on yesterday's page", [(HANDS, "                if (writing.given.day != journal.today()) journal.comeToToday()\n", "")]),
        ("a press that is owed does not wait for the account", [(HANDS, " && account.progress == AccountProgress.Rests && !aiAnswers.isReading", "")]),
        ("a press that is owed goes on for nobody", [(HANDS, "return isOwed && account.whose is Whose.Persons && ", "return isOwed && ")]),
        ("a press is owed for good", [(HANDS, "    override fun press() {\n        isOwed = false\n", "    override fun press() {\n")]),
        ("an end leaves a press owed", [(HANDS, "    override fun end() {\n        isOwed = false\n", "    override fun end() {\n")]),
        ("a press is owed after the app was left", [(HANDS, "    fun leaveFront() {\n        isOwed = false\n", "    fun leaveFront() {\n")]),
        ("a press on its way outlives the app", [(HANDS, "    fun leaveFront() {\n        isOwed = false\n        isOnItsWay = false\n", "    fun leaveFront() {\n        isOwed = false\n")]),
        ("a press asks nobody whether the app was left", [(HANDS, "writing?.handsOver() == true && isOnItsWay", "writing?.handsOver() == true")]),
        ("the app is left in the line of acts", [(HANDS, "        isOnItsWay = false\n        keeper.hear(TalkHeard.LeftFront)", "        isOnItsWay = false\n        tellKeeper(TalkHeard.LeftFront)")]),
        ("nothing is owed after a sign-in", [(HANDS, "onSignedIn = { isOwed = true }", "onSignedIn = { isOwed = false }")]),
        ("whoever is signed in already is asked in as somebody new", [(HANDS, "is Whose.Persons -> SignInOffer.Again", "is Whose.Persons -> SignInOffer.Talk")]),
    ]),
    "room": ([(ROOM_TESTS, ["*TalkTest", "*JournalPageTest"])], [
        ("nothing in the room", []),
        ("a press that is owed goes on under a question", [(PAGE, "if (talk.goesOn && !isCovered) pressTalk()", "if (talk.goesOn) pressTalk()")]),
        ("a press that is owed is forgotten", [(PAGE, "if (talk.goesOn && !isCovered) pressTalk()", "if (talk.goesOn && isCovered) pressTalk()")]),
        ("a take goes on under a question", [(PAGE, "    LaunchedEffect(isCovered) { if (isCovered) talk.end() }\n", "")]),
        ("a take goes on without its room", [(PAGE, "            if (activity?.isChangingConfigurations != true) {\n                talk.end()\n", "            if (activity?.isChangingConfigurations != true) {\n")]),
        ("an answer outlives its room", [(PAGE, "                talk.end()\n                talk.dismiss()\n", "                talk.end()\n")]),
        ("Talk is pressed while a question stands", [(PAGE, "canPress = take == TalkStage.Rests && !isWaiting", "canPress = take == TalkStage.Rests")]),
        ("somebody types while a take runs", [(PAGE, "val isSpoken = take != TalkStage.Rests", "val isSpoken = take == TalkStage.Ends")]),
        ("whoever writes leaves the answer standing", [(PAGE, "            walk.end()\n            talk?.dismiss()\n", "            walk.end()\n")]),
        ("the note stays while somebody speaks", [(PAGE, "            writing.began()\n            writing.ended()\n", "            writing.ended()\n")]),
        ("a word that was left unsaid is lit", [(PAGE, "is TalkAnswer.Says -> answer.isLit", "is TalkAnswer.Says -> true")]),
        ("a tap ends the take as it lifts", [(FINGER, "val held = stand == Stand.Holds", "val held = stand != Stand.Locked")]),
        ("a hold goes on without its finger", [(FINGER, "val held = stand == Stand.Holds", "val held = stand == Stand.Away")]),
        ("a finger that rises never locks", [(FINGER, "if (risen == 1f) stand = Stand.Locked", "if (risen > 1f) stand = Stand.Locked")]),
        ("a finger locks before it has held", [(FINGER, "if (stand != Stand.Holds) return", "if (stand == Stand.Away) return")]),
        ("a finger locks half way", [(KEY, "LockTravel = 64.dp", "LockTravel = 32.dp")]),
        ("a hold begins too late", [(KEY, "HOLD_AFTER_MS = 500L", "HOLD_AFTER_MS = 700L")]),
        ("the rules do not hear of a hold", [(KEY, "        talk.held()\n", "")]),
        ("the rules do not hear of the lock", [(KEY, "if (!isLocked && finger.stand == TalkFinger.Stand.Locked) talk.locked()", "if (isLocked && finger.stand == TalkFinger.Stand.Away) talk.locked()")]),
        ("the system's question ends a hold", [(KEY, "if (finger.lift() && !talk.isAsking) talk.end()", "if (finger.lift()) talk.end()")]),
        ("a finger presses as it lifts too", [(KEY, "    down.consume()\n", "")]),
        ("TalkBack cannot press", [(KEY, "role = Role.Button, onClick = onPress)", "role = Role.Button, onClick = { })")]),
        ("Stop comes under a finger that holds", [(FOOT, "if (runs && !isTouched)", "if (runs)")]),
        ("Talk stays while a take runs", [(FOOT, "if (runs && !isTouched)", "if (runs && isTouched)")]),
        ("a take that opens has no Stop", [(FOOT, "TalkStage.Opens, TalkStage.Listens, TalkStage.Bridges -> true\n        TalkStage.Rests, TalkStage.Ends -> false", "TalkStage.Listens, TalkStage.Bridges -> true\n        TalkStage.Opens, TalkStage.Rests, TalkStage.Ends -> false")]),
        ("a question comes over the finger", [(SAYS, "        if (isTouched) return@LaunchedEffect\n\n", "")]),
        ("a question comes again and again", [(SAYS, "        talk.open(door)\n        talk.dismiss()\n", "        talk.open(door)\n")]),
        ("the way to the settings leads nowhere", [(SAYS, "if (left == SnackbarResult.ActionPerformed && act != null) talk.open(act.door)", "if (left == SnackbarResult.Dismissed && act != null) talk.open(act.door)")]),
        ("a sentence goes by itself", [(SAYS, "SnackbarDuration.Indefinite", "SnackbarDuration.Short")]),
        ("nobody is told that words were added", [(SAYS, "        TalkAnswer.Added -> SaysAdded()\n", "        TalkAnswer.Added -> Unit\n")]),
        ("a press that is looked into rests", [(TALK, "if (isChecking) TalkStage.Opens else TalkStage.Rests", "TalkStage.Rests")]),
        ("the time is said each second", [(SHOWN, "if (time == null) contentDescription = state else text = AnnotatedString(\"$state, ${left ?: time.spoken(language)}\")", "contentDescription = if (time == null) state else \"$state, ${left ?: time.spoken(language)}\"")]),
        ("what is left is read as what has gone", [(SHOWN, "${left ?: time.spoken(language)}", "${time.spoken(language)}")]),
        ("the last minute counts up", [(SHOWN, "if (now < listening.lastMinuteAtMs)", "if (now < listening.endsAtMs)")]),
        ("what is left is rounded down", [(SHOWN, "(left.toLong() + 999) / 1_000", "left.toLong() / 1_000")]),
        ("a minute has a zeroth second", [(SHOWN, "takeIf { seconds % 60 > 0 || minutes == null }", "takeIf { seconds >= 0 }")]),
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
        try:
            planted = changed(changes)
        except (AssertionError, FileNotFoundError):
            print(f"PLANT {name} -> NOT HERE YET, it comes with the room", flush=True)
            continue
        kept = {file: pathlib.Path(file).read_text() for file, _, _ in changes}
        for file, text in planted.items():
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
