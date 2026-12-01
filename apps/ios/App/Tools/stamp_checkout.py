import argparse
import os
from pathlib import Path
import subprocess
import time

# A checkout writes every file at the moment it lands, and Swift Build reruns a task whose input's modification time
# differs from the one its build database recorded, so a build restored from the cache would compile everything again.
# Each tracked file's time becomes a function of its content, its git blob id, the same on every runner: an unchanged file
# keeps the time the cached build recorded, and a changed one differs from it. Clang instead rebuilds what includes a
# header or module map only when that file is newer than the build, so those take the stamp's own time, newer than any
# cached build.
EPOCH_NS = 946_684_800 * 10**9
SPAN_NS = 25 * 365 * 86_400 * 10**9
CHECKOUT_TIME = (".h", ".hpp", ".modulemap", ".inc")


def moment(blob):
    return EPOCH_NS + int(blob[:15], 16) % SPAN_NS


def stamp(root):
    changed = subprocess.run(["git", "-C", str(root), "diff", "--name-only"], check=True, capture_output=True, text=True).stdout
    if changed:
        raise SystemExit(f"Files that differ from their index entry cannot be stamped by their blobs:\n{changed}")
    listing = subprocess.run(["git", "-C", str(root), "ls-files", "--stage", "-z"], check=True, capture_output=True).stdout
    now = time.time_ns()
    stamped = 0
    for entry in filter(None, listing.split(b"\0")):
        fields, path = entry.split(b"\t", 1)
        mode, blob, _ = fields.split()
        if mode in (b"120000", b"160000"):
            continue
        name = os.fsdecode(path)
        at = now if name.endswith(CHECKOUT_TIME) else moment(blob.decode())
        os.utime(root / name, ns=(at, at))
        stamped += 1
    return stamped


def main():
    parser = argparse.ArgumentParser(description="Set each tracked file's modification time from its git blob id, so a "
                                                 "build restored from the cache recompiles only what changed.")
    parser.add_argument("root", type=Path, help="The root of a clean git checkout.")
    print(f"Stamped {stamp(parser.parse_args().root)} tracked files by their content.")


if __name__ == "__main__":
    main()
