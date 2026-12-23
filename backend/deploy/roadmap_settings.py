#!/usr/bin/env python3
# Decides from a rendered .env whether the deploy runs the roadmap service: python3 roadmap_settings.py rendered.env.
# It prints `deploy` where the service's three secrets are set and `leave-out` where none is, and refuses any other set
# of its settings, naming each variable at fault and never a value. The deploy workflow asks before anything reaches the
# host, and deploy-production.sh again before it changes anything there (README.md, "The roadmap service").
import re
import sys

SECRETS = ("ROADMAP_DB_PASSWORD", "ROADMAP_PLATFORM_SECRET", "ROADMAP_INTERNAL_SECRET")


def faults(values):
    unset = [name for name in SECRETS if not values.get(name)]
    routes = values.get("ROADMAP_ROUTES") or "off"
    if routes not in ("on", "off"):
        yield "ROADMAP_ROUTES must be on or off"
    if routes == "on" and len(unset) == len(SECRETS):
        yield "ROADMAP_ROUTES is on and the service it routes to is not deployed: " + ", ".join(unset) + " are not set"
    if 0 < len(unset) < len(SECRETS):
        yield "its secrets are set together or not at all, and " + " and ".join(unset) + \
              (" is not set" if len(unset) == 1 else " are not set")

    # Each sits as it is in .env, and the password in a postgres:// URL.
    given = [name for name in SECRETS if values.get(name)]
    for name in given:
        if not re.fullmatch(r"[0-9a-f]{64}", values[name]):
            yield name + " must be 64 lowercase hex characters (openssl rand -hex 32)"
    if len({values[name] for name in given}) < len(given):
        yield "each of " + ", ".join(SECRETS) + " must be a value of its own"


def main():
    with open(sys.argv[1], newline="") as rendered:
        lines = rendered.read().split("\n")
    values = dict(line.split("=", 1) for line in lines if "=" in line)

    found = list(faults(values))
    for fault in found:
        print("FAIL roadmap service: " + fault, file=sys.stderr)
    if found:
        sys.exit(1)
    print("deploy" if values.get(SECRETS[0]) else "leave-out")


if __name__ == "__main__":
    main()
