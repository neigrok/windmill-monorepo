#!/usr/bin/env python3
# One product scope of each account, pulled whole from the C++ server's own sync address: what a copy reads in place of
# that server's typed tables.
#
#   python3 pull.py --origin http://<server>:8080 --scope self/gym --out <file> < sessions.json
#
# sessions.json is an array of session tokens, one for each account that holds the scope. The first cursor is a live one
# at seq 0 (engine.md §9.4), so the pages carry every row and, thin, every spent id; a boot's leave the dead out. The file
# holds each answer on a line of its own, byte for byte as the server sent it, and each answer names its account in `as`.

import argparse
import base64
import json
import sys
import urllib.error
import urllib.request
from pathlib import Path

# The one version of every registry that server's last build serves.
SCHEMA = 16


class Refused(Exception):
    pass


class OldServer:
    def __init__(self, origin: str):
        self.origin = origin.rstrip("/")

    def answer(self, method: str, path: str, session: str, body: dict | None = None) -> bytes:
        headers = {"Authorization": "Bearer " + session, "Sync-Schema": str(SCHEMA), "Content-Type": "application/json"}
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(self.origin + path, data=data, headers=headers, method=method)
        try:
            with urllib.request.urlopen(request, timeout=60) as reply:
                return reply.read()
        except urllib.error.HTTPError as error:
            raise Refused(f"{method} {path} answered {error.code}") from None

    # A live cursor at seq 0 of the server's epoch, in the one text the server reads back.
    def first_cursor(self, session: str) -> str:
        epoch = json.loads(self.answer("GET", "/v1/sync/hello", session))["epoch"]
        cursor = json.dumps({"e": epoch, "m": "live", "s": 0}, separators=(",", ":"))
        return base64.urlsafe_b64encode(cursor.encode()).decode().rstrip("=")

    def pull(self, session: str, scope: str) -> list[bytes]:
        answers = []
        cursor = self.first_cursor(session)
        more = True
        while more:
            body = {"scopes": [{"scope": scope, "cursor": cursor}]}
            answers.append(self.answer("POST", "/v1/sync/pull", session, body))
            [page] = json.loads(answers[-1])["pages"]
            if page["kind"] != "rows":
                raise Refused(f"the pull of {scope} answered {page['kind']}")
            cursor = page["cursor"]
            more = page["more"]
        return answers


def main() -> int:
    parser = argparse.ArgumentParser(description="Pull one product scope of each account from the C++ server.")
    parser.add_argument("--origin", required=True)
    parser.add_argument("--scope", required=True)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()

    server = OldServer(args.origin)
    with args.out.open("wb") as out:
        for session in json.load(sys.stdin):
            for answer in server.pull(session, args.scope):
                out.write(answer + b"\n")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Refused as refusal:
        print(f"pull.py: {refusal}", file=sys.stderr)
        sys.exit(1)
