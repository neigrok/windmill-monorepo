import argparse
import os
import re
import subprocess
import sys
import time

# A build that starts from a cached one says on the run page what the cache gave it: the entry it restored, the Swift files
# it compiled and how long it took. A restored build that still compiled hundreds of files has stopped helping.
COMPILED = re.compile(r"^SwiftCompile normal \S+ (/\S+\.swift) ")
WARN_ABOVE = 300


def compiled(lines):
    return len({match[1] for line in lines if (match := COMPILED.match(line))})


def report(label, cache, files, seconds):
    duration = f"{int(seconds // 60)} min {int(seconds % 60)} s"
    line = f"{label}: cache {cache or 'miss'}, {files} Swift files compiled, {duration}"
    notes = [f"::notice title={label}::{line}"]
    if cache and files > WARN_ABOVE:
        notes.append(f"::warning title={label}::{files} Swift files compiled over the cached build {cache}")
    return line, notes


def main():
    parser = argparse.ArgumentParser(description="Run a build and report what its cache gave it.")
    parser.add_argument("--label", required=True)
    parser.add_argument("--cache", default="", help="The cache key the build's restore matched; empty for a miss.")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    arguments = parser.parse_args()
    command = arguments.command[1:] if arguments.command[:1] == ["--"] else arguments.command
    started = time.monotonic()
    lines = []
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace") as build:
        for output in build.stdout:
            sys.stdout.write(output)
            lines.append(output)
    line, notes = report(arguments.label, arguments.cache, compiled(lines), time.monotonic() - started)
    print("\n".join(notes))
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as handle:
            handle.write(line + "\n\n")
    sys.exit(build.returncode)


if __name__ == "__main__":
    main()
