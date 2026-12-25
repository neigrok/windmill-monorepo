import json
import os
import subprocess
import sys
from pathlib import Path


# Ends red unless every result named in RUNS is there, ran at least as many tests as it names, and all of them passed.
out = Path(sys.argv[1])
wrong = []
rows = []
for line in (out / "named.tsv").read_text().splitlines():
    name, named = line.split("\t")
    bundle = out / "results" / f"{name}.xcresult"
    try:
        summary = json.loads(subprocess.run(["xcrun", "xcresulttool", "get", "test-results", "summary", "--path", str(bundle)],
                                            check=True, capture_output=True, text=True).stdout)
    except (subprocess.CalledProcessError, ValueError):
        summary = {}
    passed, failed, skipped = (summary.get(key, 0) for key in ("passedTests", "failedTests", "skippedTests"))
    fine = passed >= int(named) and failed == 0
    rows.append(f"| {name} | {named} | {passed} | {failed} | {skipped} | {'passed' if fine else 'RED'} |")
    if not fine:
        wrong.append(name)
table = "\n".join(["| Result | Named | Passed | Failed | Skipped | Verdict |", "| --- | --- | --- | --- | --- | --- |", *rows])
print(table)
with open(os.environ.get("GITHUB_STEP_SUMMARY", os.devnull), "a") as page:
    page.write(table + "\n")
sys.exit(f"Not all as named: {', '.join(wrong)}" if wrong else 0)
