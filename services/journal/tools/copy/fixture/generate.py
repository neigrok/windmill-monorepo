#!/usr/bin/env python3
# Seeds a throwaway C++ backend with a journal as production holds it, then writes the copy's fixture from it:
# pulls.jsonl, each account's journal scope as the server's own pull answers it (gym's old_server/pull.py), and
# source.sql, the tables the copy reads by SQL. Everything is written through the server's doors: /v1/sync as a device,
# and the settings' door for the answer about Echoes. A refused write stops the run.
#
# From the repository root of a commit whose backend/ still builds that server, such as ccb7ca72e:
#
#   cmake -S backend -B <build> && cmake --build <build> --target windmill_server -j6
#   createdb -h /tmp wm_copy_fixture
#   psql 'postgresql:///wm_copy_fixture?host=/tmp' -v ON_ERROR_STOP=1 -f backend/db/schema.sql
#   PORT=8397 DATABASE_URL='postgresql:///wm_copy_fixture?host=/tmp' <build>/windmill_server &
#   python3 services/journal/tools/copy/fixture/generate.py --origin http://127.0.0.1:8397 \
#     --database 'postgresql:///wm_copy_fixture?host=/tmp' --out services/journal/tools/copy/fixture
#   kill %1; dropdb -h /tmp wm_copy_fixture

import argparse
import hashlib
import json
import os
import secrets
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path

SERVICES = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(SERVICES / "roadmap/tools/copy/cpp_answers"))
sys.path.insert(0, str(SERVICES / "gym/tools/copy/old_server"))
from doors import Refused, Server  # noqa: E402
from pull import SCHEMA, OldServer  # noqa: E402

SCOPE = "self/journal"

DAY = 24 * 60 * 60_000

# What the copy reads: the accounts, their answers about Echoes, their scopes' heads, their pages and the invitations.
DUMPED_TABLES = ["users", "ai_consent", "sync_scopes", "journal_page", "journal_sync_state"]


def now_ms() -> int:
    return int(time.time() * 1000)


def psql(database: str, sql: str):
    subprocess.run(["psql", database, "-X", "-q", "-v", "ON_ERROR_STOP=1", "-c", sql], check=True, capture_output=True)


# A person and the device they write on.
@dataclass
class Person:
    id: str
    name: str
    device: str
    session: str = ""
    pushed: int = 0

    def sign_in(self, database: str):
        self.session = secrets.token_hex(24)
        token_hash = hashlib.sha256(self.session.encode()).hexdigest()
        psql(database, f"insert into users (id, email, name, created_at) values "
                       f"('{self.id}', '{self.device}@example.com', '{self.name}', '2026-01-01T00:00:00Z');"
                       f"insert into sessions (token_hash, user_id, expires_ms) values "
                       f"('{token_hash}', '{self.id}', {now_ms() + DAY})")

    def push(self, server: Server, intent: dict):
        self.pushed += 1
        body = {"replica": "rp_" + self.id[-1] * 32, "account": self.id, "ackThrough": 0,
                "intents": [{"n": self.pushed, "scope": SCOPE, **intent}]}
        _, _, reply = server.request("POST", "/v1/sync/push", self.session, body, {"Sync-Schema": str(SCHEMA)})
        [result] = reply["results"]
        if result["s"] != "ok":
            raise Refused(f"the push of {json.dumps(intent)} was refused: {json.dumps(result)}")

    # The page as it stands on the device, whole, which replaces the account's.
    def save(self, server: Server, day: str, body: str, mood: int | None = None, energy: int | None = None,
             source: str = "typed"):
        stamp = {"ms": now_ms(), "counter": self.pushed, "actor": self.device}
        self.push(server, {"cmd": {"name": "journal.savePage", "args": {
            "day": day, "body": body, "mood": mood, "energy": energy, "source": source, "stamp": stamp}}})

    # A page written before the sign-in, which joins the account's own.
    def claim(self, server: Server, day: str, body: str, mood: int | None, energy: int | None, source: str):
        self.push(server, {"cmd": {"name": "journal.claimPage", "args": {
            "day": day, "body": body, "mood": mood, "energy": energy, "source": source, "claimId": f"claim-{day}"}}})

    # Invitations of the first run that were taken, and are not made again.
    def retire(self, server: Server, *invitations: str):
        stamp = f"{now_ms()}:0:r_{self.device}"
        fields = {invitation: ["retired", stamp] for invitation in invitations}
        self.push(server, {"d": [{"t": "journalState", "id": "journalState", "f": fields}]})

    def answer_echoes(self, server: Server, answer: str):
        server.request("PUT", "/v1/me/ai-services/echoes", self.session, {"answer": answer, "answeredAt": now_ms()})


# Every way a page comes to stand: written over, joined, spoken, emptied, on a leap day, in any script.
def seed_john(server: Server, john: Person):
    john.answer_echoes(server, "off")
    john.answer_echoes(server, "on")
    john.retire(server, "placeholder", "firstPage")

    john.save(server, "2026-01-05", "A first draft of the day.", mood=4)
    john.save(server, "2026-01-05", "Slept well.\n\nWalked to the river before work, and it was still dark.", mood=7,
              energy=3)
    john.save(server, "2026-01-06", "Lunch with Jane.", mood=6, energy=6, source="spoken")
    john.claim(server, "2026-01-06", "The train was late again.", mood=None, energy=2, source="typed")
    john.save(server, "2026-01-07", "Nothing worth keeping.", mood=1, energy=1)
    john.save(server, "2026-01-07", "")
    john.save(server, "2024-02-29", "  “Naïve” café — 東京 👩‍👩‍👧\r\n\ta tab, a quote \" and a slash \\\u00a0\n\n", mood=0, energy=10)


# Byte for byte, since a page's text may hold any line; only the lines psql alone reads are left out.
def dump_source(database: str, out: Path):
    tables = [argument for table in DUMPED_TABLES for argument in ("--table", f"public.{table}")]
    dumped = subprocess.run(["pg_dump", "--data-only", "--column-inserts", "--no-owner", "--no-privileges", *tables,
                             database], check=True, capture_output=True, env={**os.environ, "PGTZ": "UTC"})

    lines = dumped.stdout.splitlines(keepends=True)
    out.write_bytes(b"".join(line for line in lines if not line.startswith((b"\\restrict", b"\\unrestrict"))))


def main() -> int:
    parser = argparse.ArgumentParser(description="Seed a C++ backend and write the journal copy tool's fixture.")
    parser.add_argument("--origin", required=True)
    parser.add_argument("--database", required=True)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()

    john = Person("00000000-0000-4000-8000-00000000000a", "John Doe", "johndoephone")
    jane = Person("00000000-0000-4000-8000-00000000000b", "Jane Doe", "janedoephone")
    nameless = Person("00000000-0000-4000-8000-00000000000c", "", "nonamephone")
    jack = Person("00000000-0000-4000-8000-00000000000d", "Jack Doe", "jackdoephone")
    for person in (john, jane, nameless, jack):
        person.sign_in(args.database)

    server = Server(args.origin)
    seed_john(server, john)
    jane.answer_echoes(server, "off")
    jane.save(server, "2026-01-05", "Lunch with John.", mood=8)
    nameless.save(server, "2026-01-05", "Nobody asked me about Echoes.")
    # Jack said yes and has written nothing yet.
    jack.answer_echoes(server, "on")

    old_server = OldServer(args.origin)
    answers = [answer for person in (john, jane, nameless) for answer in old_server.pull(person.session, SCOPE)]
    (args.out / "pulls.jsonl").write_bytes(b"".join(answer + b"\n" for answer in answers))
    dump_source(args.database, args.out / "source.sql")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Refused as refusal:
        print(f"generate.py: {refusal}", file=sys.stderr)
        sys.exit(1)
