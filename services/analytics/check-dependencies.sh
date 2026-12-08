#!/usr/bin/env bash
set -euo pipefail
cd "${1:-$(dirname "${BASH_SOURCE[0]}")}"
metadata=$(mktemp)
trap 'rm -f "$metadata"' EXIT
cargo metadata --format-version 1 --no-deps > "$metadata"
python3 - "$metadata" <<'PY'
import json
import os
import sys
import tomllib

metadata = json.load(open(sys.argv[1]))
packages = metadata["packages"]
workspace = os.path.realpath(metadata["workspace_root"])
names = {package["name"] for package in packages}
manifest = tomllib.load(open(os.path.join(workspace, "Cargo.toml"), "rb"))
lock = tomllib.load(open(os.path.join(workspace, "Cargo.lock"), "rb"))
required = {"analytics-domain", "analytics-sources", "analytics-telegram", "analytics-storage", "analytics-service"}
if not required <= names:
    raise SystemExit("FAIL analytics dependency rule: the workspace is incomplete")
allowed = {
    ("analytics-sources", "analytics-domain"), ("analytics-telegram", "analytics-domain"),
    ("analytics-storage", "analytics-domain"),
    ("analytics-service", "analytics-domain"), ("analytics-service", "analytics-sources"),
    ("analytics-service", "analytics-telegram"), ("analytics-service", "analytics-storage"),
}
failures = [f"[{table}] in Cargo.toml" for table in ("patch", "replace") if table in manifest]
for locked in lock["package"]:
    source = locked.get("source", "")
    if source.startswith("git+"):
        failures.append(f"{locked['name']} (a git dependency)")
    if not source and locked["name"] not in names:
        failures.append(f"{locked['name']} (a local crate outside the workspace)")
for package in packages:
    for dependency in package["dependencies"]:
        source, target = package["name"], dependency["name"]
        path = dependency.get("path")
        if path and os.path.commonpath([workspace, os.path.realpath(path)]) != workspace:
            failures.append(f"{source} -> {target} (outside the workspace)")
        if dependency["kind"] == "dev":
            continue
        if source == "analytics-domain" or (target in names and (source, target) not in allowed):
            failures.append(f"{source} -> {target}")
if failures:
    raise SystemExit("FAIL analytics dependency rule: " + ", ".join(sorted(set(failures))))
print("PASS analytics dependency rule")
PY
