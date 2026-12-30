import pathlib, shutil, subprocess, sys
import xml.etree.ElementTree as xml

PAGE = "apps/android/journal/src/main/kotlin/works/windmill/journal/"
ROOM, WORDS, DAY = PAGE + "JournalPage.kt", PAGE + "PageWords.kt", PAGE + "EarlierPage.kt"

PAGE_TESTS = ("journal", ":journal:testDebugUnitTest")

PLANTS = {
    "focus": ([(PAGE_TESTS, ["*EchoSheetTest", "*WalkTest", "*JournalPageTest", "*PicturesTest"])], [
        ("nothing in the focus", []),
        ("every date line has a place for the focus", [(DAY, ".focusable(enabled = comesHere)", ".focusable()")]),
        ("no date line has a place for the focus", [(DAY, ".focusable(enabled = comesHere)", ".focusable(enabled = false)")]),
        ("a person arrives without the list moving", [(ROOM, "            list.animateScrollToItem(page,", "            if (page < 0) list.animateScrollToItem(page,")]),
        ("the lit words are not brought into sight", [(WORDS, "        place.bringIntoView(lines.inflate(around))\n", "        if (lines.isEmpty) place.bringIntoView(lines.inflate(around))\n")]),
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
