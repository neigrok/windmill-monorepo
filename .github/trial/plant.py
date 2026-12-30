import subprocess, sys

QUOTE = "packages/products/crates/journal/src/quote.rs"
ECHOES = "packages/device/crates/journal/src/echoes.rs"
CALL = "packages/device/crates/journal/src/echo_call.rs"
BINDING = "packages/device/crates/android/src/echoes.rs"
WORDS = [("packages/products", ["-p", "product_journal", "-p", "product_vectors"])]
ROOM = [("packages/device", ["-p", "device_journal"])]
CROSSING = [("packages/device", ["-p", "device_android"])]

PLANTS = {
    "quote": [
        ("nothing in the quote", WORDS, []),
        ("the words are not taken apart into their signs", WORDS, [(QUOTE, "let spelling: Vec<char> = self.words.nfd().collect();", "let spelling: Vec<char> = self.words.chars().collect();")]),
        ("the page is not taken apart into its signs", WORDS, [(QUOTE, "!letter.nfd().all(|sign| spelled.next() == Some(&sign))", "!letter.chars().all(|sign| spelled.next() == Some(&sign))")]),
        ("the first sign of the page is not taken apart", WORDS, [(QUOTE, "sign.nfd().next() != Some(first)", "Some(sign) != Some(first)")]),
        ("a place may lie in the one before it", WORDS, [(QUOTE, "is_passed || sign", "(is_passed && false) || sign")]),
        ("a place that begins where one ends is passed over", WORDS, [(QUOTE, "from < place.end", "from <= place.end")]),
        ("a quote may begin with an accent of the letter before", WORDS, [(QUOTE, "from == 0 || canonical_combining_class(sign) == 0", "true || from == 0 || canonical_combining_class(sign) == 0")]),
        ("a page may not begin with an accent", WORDS, [(QUOTE, "from == 0 || canonical_combining_class(sign) == 0", "canonical_combining_class(sign) == 0")]),
        ("a quote may end before an accent", WORDS, [(QUOTE, "signs.find(|(_, sign)| canonical_combining_class(*sign) == 0)", "signs.next()")]),
        ("always the first place", WORDS, [(QUOTE, "places.get(self.occurrence)", "places.get(0 * self.occurrence)")]),
        ("a place too far is none", WORDS, [(QUOTE, "places.get(self.occurrence).or(places.first()).cloned()", "places.get(self.occurrence).cloned()")]),
        ("a place too far is the last", WORDS, [(QUOTE, ".or(places.first())", ".or(places.last())")]),
        ("no place named is the second", WORDS, [(QUOTE, "named.unwrap_or(0)", "named.unwrap_or(1)")]),
        ("a place named below nought is a far one", WORDS, [(QUOTE, "usize::try_from(place).ok()", "Some(place as usize)")]),
    ],
    "echoes": [
        ("nothing in the echoes", ROOM, []),
        ("the status is not looked at", ROOM, [(ECHOES, "if status != call.done_status() {", "if false && status != call.done_status() {")]),
        ("each call is done with 200", ROOM, [(CALL, "{ 200 } else { 204 }", "{ 200 } else { 200 }")]),
        ("a list of all is added to what was known", ROOM, [(ECHOES, "pages = Echoes::parse(body)?,", "pages.extend(Echoes::parse(body)?),")]),
        ("a page read anew stays beside its older self", ROOM, [(ECHOES, "                pages.retain(|page| page.day != day);\n                pages.extend(", "                let _ = day;\n                pages.extend(")]),
        ("a page read by itself takes the others away", ROOM, [(ECHOES, "                pages.retain(|page| page.day != day);\n                pages.extend(", "                pages.retain(|page| page.day != day && false);\n                pages.extend(")]),
        ("useful is said of every page", ROOM, [(ECHOES, "pages.iter_mut().filter(|page| page.day == day)", "pages.iter_mut().filter(|page| page.day == day || true)")]),
        ("useful is said of every echo on a page", ROOM, [(ECHOES, "echo.is_useful |= echo.day == earlier;", "echo.is_useful |= echo.day == earlier || true;")]),
        ("useful takes the word back from the others", ROOM, [(ECHOES, "echo.is_useful |= echo.day == earlier;", "echo.is_useful = echo.day == earlier;")]),
        ("a dismissal changes nothing", ROOM, [(ECHOES, "EchoCall::Dismiss { page: day } => pages.retain(|page| page.day != day),", "EchoCall::Dismiss { page: day } => pages.retain(|page| page.day != day || true),")]),
        ("a dismissal takes every page", ROOM, [(ECHOES, "EchoCall::Dismiss { page: day } => pages.retain(|page| page.day != day),", "EchoCall::Dismiss { page: day } => pages.retain(|page| page.day != day && false),")]),
        ("another account sees them", ROOM, [(ECHOES, "if !is_theirs || !has_writing {", "if (!is_theirs && false) || !has_writing {")]),
        ("a page without writing shows them", ROOM, [(ECHOES, "if !is_theirs || !has_writing {", "if !is_theirs || (!has_writing && false) {")]),
        ("they stand on every page", ROOM, [(ECHOES, "self.pages.iter().filter(|page| page.day == day)", "self.pages.iter().filter(|page| page.day == day || true)")]),
        ("the place is told in bytes", ROOM, [(ECHOES, "earlier.body()[..bytes].encode_utf16().count()", "earlier.body()[..bytes].len()")]),
        ("the place is told in characters", ROOM, [(ECHOES, "earlier.body()[..bytes].encode_utf16().count()", "earlier.body()[..bytes].chars().count()")]),
        ("twenty pages are too few", ROOM, [(ECHOES, "written_count < Echoes", "written_count <= Echoes")]),
        ("nineteen pages are enough", ROOM, [(ECHOES, "WRITTEN_PAGES_NEEDED: i64 = 20", "WRITTEN_PAGES_NEEDED: i64 = 19")]),
        ("nobody's floor is waived", ROOM, [(ECHOES, "&& !is_floor_waived", "&& (!is_floor_waived || true)")]),
        ("a day may echo itself, or be there twice", ROOM, [(ECHOES, "echo.day < before", "echo.day <= before")]),
        ("only the page's own day bounds them", ROOM, [(ECHOES, "before = before.min(echo.day);", "before = before.min(day);")]),
        ("one out of its order lets the later ones in", ROOM, [(ECHOES, "before = before.min(echo.day);", "before = echo.day;")]),
        ("what somebody else said counts as the person's own", ROOM, [(ECHOES, "(false, true | false) => EchoOrigin::Copied", "(false, true | false) => EchoOrigin::Typed")]),
        ("the place that is named is passed over", ROOM, [(ECHOES, "get(\"occurrenceHint\")", "get(\"occurrence\")")]),
        ("a list is read up to every day", ROOM, [(CALL, "echoes?to={}", "echoes?from={}")]),
    ],
    "crossing": [
        ("nothing in the crossing", CROSSING, []),
        ("a call that is done has failed too", CROSSING, [(BINDING, "after.is_none().then(", "true.then(")]),
        ("a call that failed is not told", CROSSING, [(BINDING, "after.is_none().then(", "false.then(")]),
        ("the place ends where it starts", CROSSING, [(BINDING, "end: place.end as u32", "end: place.start as u32")]),
        ("every echo is typed", CROSSING, [(BINDING, "EchoOrigin::Copied => EchoOriginOut::Copied", "EchoOrigin::Copied => EchoOriginOut::Typed")]),
        ("no echo was useful", CROSSING, [(BINDING, "is_useful: echo.is_useful()", "is_useful: false && echo.is_useful()")]),
        ("useful goes for opened", CROSSING, [(BINDING, "EchoCallIn::MarkUseful { page, earlier } => EchoCall::MarkUseful {", "EchoCallIn::MarkUseful { page, earlier } => EchoCall::Open {")]),
        ("a mark is asked for with GET", CROSSING, [(BINDING, "(CallMethodOut::Post, ApiOperation::MarkEchoes)", "(CallMethodOut::Get, ApiOperation::MarkEchoes)")]),
    ],
}


def suite(folder, crates):
    limited = "ulimit -v 6000000; exec timeout --kill-after=10 600 cargo test --locked --no-fail-fast " + " ".join(crates)
    ran = subprocess.run(["bash", "-c", limited], cwd=folder, capture_output=True, text=True, errors="replace")
    lines = ran.stdout.splitlines()
    failed = sorted({line.split()[1] for line in lines if line.startswith("test ") and line.endswith("FAILED")})
    passed = sum(line.startswith("test ") and line.endswith("ok") for line in lines)
    return ran.returncode, passed, failed


def run(part):
    broken = False
    for name, suites, changes in PLANTS[part]:
        kept = {file: open(file).read() for file, _, _ in changes}
        for file, old, new in changes:
            text = open(file).read()
            assert text.count(old) == 1, (name, file)
            open(file, "w").write(text.replace(old, new))
        code, passed, failed = 0, 0, []
        for folder, crates in suites:
            built = subprocess.run(["cargo", "test", "--locked", "--no-run", *crates], cwd=folder, capture_output=True, text=True)
            if built.returncode:
                print(f"PLANT {name} -> DOES NOT BUILD\n{built.stderr[-1500:]}", flush=True)
                broken = True
            one_code, one_passed, one_failed = suite(folder, crates)
            code, passed, failed = code or one_code, passed + one_passed, failed + one_failed
        verdict = f"lived, {passed} passed" if code == 0 else f"caught, exit {code}, {len(failed)} failed: {', '.join(failed[:4])}"
        print(f"PLANT {name} -> {verdict}", flush=True)
        broken |= name.startswith("nothing") and code != 0
        for file, text in kept.items():
            open(file, "w").write(text)
    sys.exit(broken)


if __name__ == "__main__":
    run(sys.argv[1])
