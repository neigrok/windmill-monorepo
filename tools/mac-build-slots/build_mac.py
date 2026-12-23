#!/usr/bin/env python3
from __future__ import annotations

import hashlib
import os
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from build_slot import WEEK, Slots, WaitLog, run_in_slot

HOST = "build-mac"
LANES = ("build", "unit", "ui", "smoke", "run")
JOB_SECONDS = 2 * 3600
RESULTS = "build-mac-out"
USAGE = """\
build-mac build                                    build the iOS app's tests, then check its warnings
build-mac unit [WindmillTests/Suite …]             build, then run the unit tests, all or the named suites
build-mac ui WindmillUITests/Class[/method] …      build, then run the named UI tests
build-mac smoke                                    build, then run the pull request's UI tests
build-mac run <command …>                          run a command in this folder's copy
build-mac --waits                                  show how long jobs waited over the last seven days"""


class Refused(Exception):
    pass


class Checkout:
    def __init__(self, folder: Path):
        self.folder = folder
        self.root = Path(self.git("rev-parse", "--show-toplevel"))

    def git(self, *args: str, **environment: str) -> str:
        done = subprocess.run(
            ["git", *args], cwd=self.folder, env=os.environ | environment, stdout=subprocess.PIPE, text=True
        )
        if done.returncode != 0:
            raise Refused(f"git {args[0]} failed in {self.folder}")
        return done.stdout.strip()

    def name(self) -> str:
        return f"{self.root.name}-{hashlib.sha256(str(self.root).encode()).hexdigest()[:6]}"

    # The files as they are now, new ones included, without touching the caller's own index or branch.
    def snapshot(self) -> str:
        index = Path(self.folder, self.git("rev-parse", "--git-path", "index"))
        with tempfile.TemporaryDirectory() as scratch:
            own_index = str(shutil.copy(index, scratch))
            self.git("-C", str(self.root), "add", "--all", GIT_INDEX_FILE=own_index)
            tree = self.git("write-tree", GIT_INDEX_FILE=own_index)

        if tree == self.git("rev-parse", "HEAD^{tree}"):
            return self.git("rev-parse", "HEAD")

        # The same files give the same commit, so a second lane over them does not build again.
        date = self.git("show", "--no-patch", "--format=%cI", "HEAD")
        message = "build-mac snapshot"
        dates = {"GIT_AUTHOR_DATE": date, "GIT_COMMITTER_DATE": date}
        return self.git("commit-tree", tree, "-p", "HEAD", "-m", message, **dates)

    def send(self, commit: str) -> None:
        branch = f"refs/heads/{self.name()}"
        try:
            self.git("push", "--quiet", "--force", "--no-verify", f"{HOST}:windmill/repo.git", f"{commit}:{branch}")
        except Refused:
            raise Refused("the build Mac did not take the files; if it cannot be reached, ask the owner to wake it")


def run_job(checkout: Checkout, commit: str, lane: str, names: list[str]) -> int:
    script = Path(__file__).resolve().with_name("ios_job.sh").read_text()
    folder = checkout.git("rev-parse", "--show-prefix")
    job = ["bash", "-c", script, "ios-job", checkout.name(), commit, folder, lane, *names]
    remote = ["exec", "caffeinate", "-i", "/usr/bin/lockf", "-k", "windmill/job.lock", *job]

    # The job over there ends when its input does, so it never outlives this process, however this one ends.
    ssh = subprocess.Popen(["ssh", HOST, shlex.join(remote)], stdin=subprocess.PIPE)
    try:
        code = ssh.wait(timeout=JOB_SECONDS)
    except subprocess.TimeoutExpired:
        print(f"build-mac: {lane} stopped after {JOB_SECONDS // 3600} h", file=sys.stderr)
        ssh.stdin.close()
        ssh.wait()
        code = 124

    results = checkout.root / RESULTS / lane
    results.mkdir(parents=True, exist_ok=True)
    fetched = subprocess.run(["rsync", "-a", "--delete", f"{HOST}:windmill/out/", f"{results}/"], stdin=subprocess.DEVNULL)
    if fetched.returncode != 0:
        print("build-mac: the logs did not come back", file=sys.stderr)
        return code or 1

    print(f"build-mac: {lane} ends with {code}; logs and results are in {results}", file=sys.stderr)
    return code


def main() -> int:
    slots = Slots(Path(os.environ.get("BUILD_MAC_HOME") or Path.home() / ".local/state/build-mac"), count=1)
    held = sys.argv[1:2] == ["--held"]
    commit = sys.argv[2] if held else ""
    lane, *names = sys.argv[3:] if held else sys.argv[1:] or [""]

    if lane == "--waits":
        print(WaitLog(slots.home / "waits.jsonl").summary(since=time.time() - WEEK))
        return 0
    if lane not in LANES or (lane in ("ui", "run") and not names):
        print(USAGE, file=sys.stderr)
        return 64

    try:
        checkout = Checkout(Path.cwd())
        if held:
            return run_job(checkout, commit, lane, names)

        commit = checkout.snapshot()
        checkout.send(commit)
    except Refused as refusal:
        print(f"build-mac: {refusal}", file=sys.stderr)
        return 75

    again = [sys.executable, str(Path(__file__).resolve()), "--held", commit, lane, *names]
    return run_in_slot(slots, f"build-mac {lane}", again, dict(os.environ))


if __name__ == "__main__":
    sys.exit(main())
