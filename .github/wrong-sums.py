import re, subprocess, sys

LIST = "gradle/verification-metadata.xml"
whole = open(LIST).read()

# What is wrong, the file it is about, and the build that needs that file.
CASES = [
    ("nothing", None, ["help"]),
    ("a library's sum", "okhttp.aar", [":system:compileDebugKotlin"]),
    ("a plugin's sum", "gradle-9.4.1.jar", ["help"]),
    ("a tool's sum", "aapt2-9.4.1-15978811-linux.jar", [":app:mergeDebugResources"]),
    ("the sum of what a library brings along", "okhttp-android-5.5.1.module", [":system:compileDebugKotlin"]),
    ("a library without a line", "-jna-5.19.1.aar", [":core:mergeDebugJniLibFolders", ":core:checkDebugAarMetadata", ":app:checkDebugAarMetadata"]),
]
missed = 0
for name, file, tasks in CASES:
    text = whole
    if file and file.startswith("-"):
        file = file[1:]
        found = re.search(r' *<artifact name="%s">.*?</artifact>\n' % re.escape(file), text, re.S)
        text = text.replace(found[0], "", 1)
    elif file:
        found = re.search(r'<artifact name="%s">\s*<sha256 value="(\w)' % re.escape(file), text)
        at = found.start(1)
        text = text[:at] + ("0" if text[at] != "0" else "1") + text[at + 1:]
    open(LIST, "w").write(text)
    ran = subprocess.run(["timeout", "900", "./gradlew", *tasks], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    said = [line for line in ran.stdout.splitlines() if re.search("verification|FAILED|BUILD|artifact", line)]
    stopped = ran.returncode != 0 and "Dependency verification failed" in ran.stdout and file is not None and file in ran.stdout
    as_expected = stopped if file else ran.returncode == 0
    missed += not as_expected
    print(("AS EXPECTED" if as_expected else "NOT AS EXPECTED"), "|", name, "|", file, "| exit", ran.returncode)
    print("   " + "\n   ".join(line[:220] for line in said[:8]), flush=True)
open(LIST, "w").write(whole)
sys.exit(1 if missed else 0)
