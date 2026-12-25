import os
import subprocess
import sys
import time
from pathlib import Path


# Runs each line of RUNS, a result's name, how many tests it holds and which, one after the other: a result and a log of its own each.
# What was named is noted beside them for verdict.py.
deadline = int(os.environ["JOB_STARTED"]) + 150 * 60
out = Path(sys.argv[1])
(out / "results").mkdir(parents=True)
(out / "logs").mkdir()
xctestrun = next(Path(os.environ["RUNNER_TEMP"], "app-build/Build/Products").glob("*.xctestrun"))
runs = [line.split() for line in os.environ["RUNS"].splitlines() if line.strip()]
(out / "named.tsv").write_text("".join(f"{name}\t{count}\n" for name, count, *_ in runs))
for number, (name, count, *tests) in enumerate(runs, 1):
    left = int(deadline - time.time())
    if left < 120:
        print("::warning::Not run, no time left:", *[later for later, *_ in runs[number - 1:]])
        break
    command = ["perl", "-e", "alarm shift; exec @ARGV", str(min(left, 40 * 60)), "xcodebuild", "test-without-building",
               "-xctestrun", str(xctestrun), "-destination", f"platform=iOS Simulator,id={os.environ['SIMULATOR']}",
               "-parallel-testing-enabled", "NO", "-testLanguage", "en", "-testRegion", "US",
               "-test-timeouts-enabled", "YES", "-default-test-execution-time-allowance", "600",
               "-maximum-test-execution-time-allowance", "1200", "-resultBundlePath", str(out / "results" / f"{name}.xcresult"),
               *[f"-only-testing:{test}" for test in tests]]
    started = time.time()
    with open(out / "logs" / f"{name}.log", "w") as log:
        process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, text=True)
        for line in process.stdout:
            log.write(line)
            if any(word in line for word in ("Test Case", "error:", "Executed", "recorded an issue", "✘", "↳", "Test run with", "PRESS", "CARET", "WAYUP", "TOLD ", "Failed to load")):
                sys.stdout.write(line)
                sys.stdout.flush()
        print(f"{name} ended with {process.wait()} after {time.time() - started:.0f} s.", flush=True)
