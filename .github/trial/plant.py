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
        ("a place that begins where one ends is passed over", WORDS, [(QUOTE, "from < place.end", "from <= place.end")]),
    ],
    "echoes": [
        ("nothing in the echoes", ROOM, []),
        ("a list of all is added to what was known", ROOM, [(ECHOES, "pages = Echoes::parse(body)?,", "pages.extend(Echoes::parse(body)?),")]),
        ("useful takes the word back from the others", ROOM, [(ECHOES, "echo.is_useful |= echo.day == earlier;", "echo.is_useful = echo.day == earlier;")]),
        ("one out of its order lets the later ones in", ROOM, [(ECHOES, "before = before.min(echo.day);", "before = echo.day;")]),
    ],
    "crossing": [
        ("nothing in the crossing", CROSSING, []),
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
