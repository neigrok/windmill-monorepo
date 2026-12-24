#!/usr/bin/env python3
# Refuses a rendered .env that leaves a product service without its three secrets, holds a malformed or repeated one, or
# a malformed admin token of journal's: python3 product_settings.py rendered.env. It names each variable at fault and
# never a value. The deploy workflow asks before anything reaches the host, and deploy-production.sh again before it
# changes anything there (README.md, "The product services").
import re
import sys

PRODUCTS = ("ROADMAP", "GYM", "JOURNAL")
SECRETS = [product + secret for product in PRODUCTS for secret in ("_DB_PASSWORD", "_PLATFORM_SECRET", "_INTERNAL_SECRET")]
ADMIN_TOKEN = "JOURNAL_ADMIN_TOKEN"


def faults(values):
    # Each sits as it is in .env, and the password in a postgres:// URL.
    for name in SECRETS:
        if not re.fullmatch(r"[0-9a-f]{64}", values.get(name, "")):
            yield name + " must be 64 lowercase hex characters (openssl rand -hex 32)"

    # Compose would read a `$` in it as a variable, and the token would open nothing without a word.
    if values.get(ADMIN_TOKEN) and not re.fullmatch(r"[0-9a-f]{64}", values[ADMIN_TOKEN]):
        yield ADMIN_TOKEN + " must be empty or 64 lowercase hex characters (openssl rand -hex 32)"

    given = [values[name] for name in SECRETS if values.get(name)]
    if len(set(given)) < len(given):
        yield "each of " + ", ".join(SECRETS) + " must be a value of its own"


def main():
    with open(sys.argv[1], newline="") as rendered:
        lines = rendered.read().split("\n")
    values = dict(line.split("=", 1) for line in lines if "=" in line)

    found = list(faults(values))
    for fault in found:
        print("FAIL product services: " + fault, file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
