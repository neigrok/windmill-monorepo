#!/usr/bin/env python3
# Seeds a throwaway C++ backend with gym as production holds it, then writes the copy's fixture from it: pulls.jsonl, each
# account's gym scope as the server's own pull answers it (tools/products-copy), and source.sql, the tables the copy
# reads by SQL. Every gym record is written through the server's doors: /v1/sync as a phone, MCP as an agent, and the log's
# share route; only a routine creation, whose one writer was the server's own Coach, and the age of a link that ran out
# are written by SQL. A refused write stops the run.
#
# From the repository root of a commit whose backend/ still builds that server, such as ccb7ca72e:
#
#   cmake -S backend -B <build> && cmake --build <build> --target windmill_server -j6
#   createdb -h /tmp wm_copy_fixture
#   psql 'postgresql:///wm_copy_fixture?host=/tmp' -v ON_ERROR_STOP=1 -f backend/db/schema.sql
#   PORT=8397 DATABASE_URL='postgresql:///wm_copy_fixture?host=/tmp' <build>/windmill_server &
#   python3 services/gym/tools/copy/fixture/generate.py --origin http://127.0.0.1:8397 \
#     --database 'postgresql:///wm_copy_fixture?host=/tmp' --out services/gym/tools/copy/fixture
#   kill %1; dropdb -h /tmp wm_copy_fixture

import argparse
import hashlib
import json
import os
import secrets
import subprocess
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(REPOSITORY / "tools/products-copy/old_server"))
from doors import Mcp, Refused, Server  # noqa: E402
from pull import SCHEMA, OldServer  # noqa: E402

SCOPE = "self/gym"

MINUTE = 60_000
HOUR = 60 * MINUTE
DAY = 24 * HOUR

DUMPED_TABLES = [
    "users",
    "sync_scopes",
    "sync_spent",
    "gym_exercises",
    "gym_exercise_names",
    "gym_routines",
    "gym_routine_creations",
    "gym_sessions",
    "gym_sets",
    "gym_notes",
    "gym_bodyweight",
    "gym_preferences",
    "gym_proposals",
    "gym_workout_proposals",
    "gym_threads",
    "gym_messages",
    "gym_session_shares",
    "gym_log_shares",
    "gym_log_share_sessions",
]


@dataclass
class Account:
    id: str
    email: str
    name: str
    replica: str
    actor: str
    session: str = ""
    mcp: Mcp | None = None
    phone: "Phone | None" = None


JOHN = Account(
    id="00000000-0000-4000-8000-00000000000a",
    email="john.doe@example.com",
    name="John Doe",
    replica="rp_0000000000000000000000000000000a",
    actor="r_johndoephone",
)
JANE = Account(
    id="00000000-0000-4000-8000-00000000000b",
    email="jane.doe@example.com",
    name="Jane Doe",
    replica="rp_0000000000000000000000000000000b",
    actor="r_janedoephone",
)
NAMELESS = Account(
    id="00000000-0000-4000-8000-00000000000c",
    email="no.name@example.com",
    name="",
    replica="rp_0000000000000000000000000000000c",
    actor="r_nonamephone",
)


def now_ms() -> int:
    return int(time.time() * 1000)


# A phone's replica: what it writes goes through /v1/sync, stamped by its own clock.
@dataclass
class Phone:
    server: Server
    account: Account
    n: int = 0
    last: tuple[int, int] = field(default=(0, 0))

    def stamp(self) -> str:
        now = now_ms()
        ms, counter = self.last
        self.last = (now, 0) if now > ms else (ms, counter + 1)
        return f"{self.last[0]}:{self.last[1]}:{self.account.actor}"

    def push(self, intent: dict):
        self.n += 1
        body = {"replica": self.account.replica, "account": self.account.id, "ackThrough": 0,
                "intents": [{"n": self.n, "scope": SCOPE, **intent}]}
        _, _, reply = self.server.request("POST", "/v1/sync/push", self.account.session, body,
                                          {"Sync-Schema": str(SCHEMA)})
        [result] = reply["results"]
        if result["s"] != "ok":
            raise Refused(f"the push of {json.dumps(intent)} was refused: {json.dumps(result)}")

    def command(self, name: str, args: dict):
        self.push({"cmd": {"name": name, "args": args}})

    # New records in one intent, each a (type, id, fields), whole at one stamp.
    def create(self, *records: tuple[str, str, dict], guard: list | None = None):
        stamp = self.stamp()
        deltas = [{"t": type_name, "id": record_id, "born": stamp, "life": ["alive", stamp], "f": stamped(fields, stamp)}
                  for type_name, record_id, fields in records]
        self.push({"d": deltas, **({"guard": guard} if guard else {})})

    # Fields of a standing record. A keyed one or a singleton, which was never minted, has no `born`.
    def write(self, type_name: str, record_id: str, fields: dict, born: str | None = None, guard: list | None = None):
        delta = {"t": type_name, "id": record_id, "f": stamped(fields, self.stamp())}
        if born:
            delta["born"] = born
        self.push({"d": [delta], **({"guard": guard} if guard else {})})

    def weigh_in(self, day: str, kg: float):
        stamp = self.stamp()
        self.push({"d": [{"t": "weighin", "id": day, "life": ["alive", stamp],
                          "f": stamped({"kg": kg, "recordedAt": now_ms()}, stamp)}]})

    def delete(self, type_name: str, record_id: str, born: str | None = None):
        delta = {"t": type_name, "id": record_id, "life": ["dead", self.stamp()]}
        if born:
            delta["born"] = born
        self.push({"d": [delta]})


def stamped(fields: dict, stamp: str) -> dict:
    return {name: [value, stamp] for name, value in fields.items()}


def psql(database: str, sql: str) -> str:
    finished = subprocess.run(["psql", database, "-X", "-q", "-At", "-v", "ON_ERROR_STOP=1", "-c", sql],
                              check=True, capture_output=True, text=True)
    return finished.stdout.strip()


def sign_in(server: Server, database: str, account: Account):
    account.session = secrets.token_hex(24)
    token_hash = hashlib.sha256(account.session.encode()).hexdigest()
    psql(database, f"insert into users (id, email, name, created_at) values "
                   f"('{account.id}', '{account.email}', '{account.name}', '2026-01-01T00:00:00Z');"
                   f"insert into sessions (token_hash, user_id, expires_ms) values "
                   f"('{token_hash}', '{account.id}', {now_ms() + DAY})")
    account.mcp = Mcp.new_key(server, account.session, "Copy fixture", "copy-fixture")
    account.phone = Phone(server, account)


# The stored stamp of one register, which a guard names, or a record's `born`.
def stored_stamp(database: str, table: str, column: str, record_id: str) -> str:
    return psql(database, f"select {column} from {table} where id = '{record_id}'")


# ── John: a year of training in small, every type and every way a record ends ─────────────────────────────────────────


def seed_movements(john: Account):
    john.phone.create(("exercise", "sledPush00000001", {"name": "Sled push", "pattern": "carry", "equipment": "machine",
                                                        "stepKg": 5}))
    john.mcp.call("gym_update_exercise", {"exerciseId": "sledPush00000001", "name": "Prowler push"})
    john.phone.write("exerciseName", "back-squat", {"name": "Squat"})
    john.phone.write("exerciseName", "dumbbell-bench-press", {"loadCount": 1})


def seed_routines(john: Account, database: str):
    ramp = [{"reps": 5, "weightKg": 60}, {"reps": 5, "weightKg": 82.5}, {"weightKg": 90}, {"reps": 8}, {}]
    john.phone.create(
        ("routine", "lowerDay00000001", {"name": "Lower day", "position": 0, "entries": [
            {"exerciseId": "back-squat", "restSeconds": 180, "sets": ramp},
            {"exerciseId": "sledPush00000001"}]}),
        ("routine", "restDay000000001", {"name": "Rest day", "position": 3, "entries": [{"exerciseId": "plank"}]}))
    john.mcp.call("gym_create_routine", {"id": "upperDay00000001", "name": "Upper day", "position": 1, "entries": [
        {"exerciseId": "bench-press", "sets": [{"reps": 5, "weightKg": 70.25}] * 3},
        {"exerciseId": "dip", "sets": [{"reps": 8, "weightKg": -10}]}]})
    john.mcp.call("gym_create_routine", {"id": "oldDay0000000001", "name": "Old day", "position": 2,
                                         "entries": [{"exerciseId": "deadlift"}]})
    john.phone.delete("routine", "restDay000000001",
                      stored_stamp(database, "gym_routines", "born", "restDay000000001"))


def seed_finished_workouts(john: Account, database: str, start: int):
    def logged(prefix: str, count: int, movement: str, first: int, kg: float) -> list[dict]:
        return [{"id": f"{prefix}{number:08d}", "exerciseId": movement, "weightKg": kg, "reps": 5,
                 "completedAt": first + number * MINUTE} for number in range(1, count + 1)]

    first_day = start - 30 * DAY
    john.mcp.call("gym_import_session", {
        "id": "importedWorkout1", "routineId": "lowerDay00000001", "startedAt": first_day, "finishedAt": first_day + HOUR,
        "sets": logged("squatOne", 3, "back-squat", first_day, 82.5)
        + [{"id": "sledSet000000001", "exerciseId": "sledPush00000001", "weightKg": 120.01, "reps": 12,
            "note": "Pushed “hard” — naïve pace, 40 m\nthen walked", "completedAt": first_day + 30 * MINUTE},
           {"id": "oneBell000000001", "exerciseId": "dumbbell-bench-press", "weightKg": 30, "reps": 10,
            "completedAt": first_day + 40 * MINUTE},
           {"id": "twoBells00000001", "exerciseId": "lateral-raise", "weightKg": 10, "reps": 15,
            "completedAt": first_day + 50 * MINUTE}]})

    second_day = start - 20 * DAY
    john.phone.command("gym.importSession", {
        "id": "correctedWorkout", "startedAt": second_day, "finishedAt": second_day + HOUR,
        "sets": logged("benchOne", 3, "bench-press", second_day, 70)})
    john.phone.command("gym.correctSession", {
        "sessionId": "correctedWorkout", "requestId": "correction000001", "startedAt": second_day,
        "finishedAt": second_day + HOUR + MINUTE, "routineName": "Bench day", "sets": [
            {"id": "benchOne00000001", "exerciseId": "bench-press", "setNumber": 1, "weightKg": 72.5, "reps": 4,
             "completedAt": second_day + MINUTE},
            {"id": "benchNew00000001", "exerciseId": "dip", "setNumber": 1, "weightKg": 0, "reps": 10, "note": "",
             "completedAt": second_day + 2 * MINUTE}]})

    third_day = start - 10 * DAY
    john.phone.command("gym.importSession", {
        "id": "deletedWorkout01", "startedAt": third_day, "finishedAt": third_day + HOUR,
        "sets": logged("goneSet0", 2, "deadlift", third_day, 140)})
    john.mcp.call("gym_share_session", {"sessionId": "deletedWorkout01"})
    john.phone.delete("session", "deletedWorkout01",
                      stored_stamp(database, "gym_sessions", "born", "deletedWorkout01"))

    fourth_day = start - 9 * DAY
    john.mcp.call("gym_import_session", {"id": "discardedWorkout", "startedAt": fourth_day,
                                         "finishedAt": fourth_day + HOUR,
                                         "sets": logged("lostSet0", 1, "deadlift", fourth_day, 100)})
    john.mcp.call("gym_discard_session", {"sessionId": "discardedWorkout"})

    fifth_day = start - 5 * DAY
    john.mcp.call("gym_import_session", {"id": "oldDayWorkout001", "routineId": "oldDay0000000001",
                                         "startedAt": fifth_day, "finishedAt": fifth_day + HOUR, "sets": []})


# A workout walked away from, closed by the next start; then one finished; then one still open, which a second start
# joined, so that start's id is spent without ever having been a record.
def seed_live_workouts(john: Account, database: str, start: int):
    stale = start - 9 * HOUR
    john.mcp.call("gym_start_session", {"id": "staleWorkout0001", "startedAt": stale})
    john.mcp.call("gym_log_set", {"sessionId": "staleWorkout0001", "id": "staleSet00000001", "exerciseId": "deadlift",
                                  "weightKg": 142.5, "reps": 3, "completedAt": stale + 5 * MINUTE})

    finished = start - 2 * HOUR
    john.phone.command("gym.start", {"id": "finishedWorkout1", "startedAt": finished, "joinOpenSession": False})
    john.phone.create(("set", "pullUpSet0000001", {"sessionId": "finishedWorkout1", "exerciseId": "pull-up",
                                                   "weightKg": 0, "reps": 10, "note": "", "completedAt": finished + MINUTE}),
                      ("set", "pullUpSet0000002", {"sessionId": "finishedWorkout1", "exerciseId": "pull-up",
                                                   "weightKg": -12.5, "reps": 12, "note": "With a band",
                                                   "completedAt": finished + 4 * MINUTE}),
                      ("set", "pullUpSet0000003", {"sessionId": "finishedWorkout1", "exerciseId": "pull-up",
                                                   "weightKg": 0, "reps": 6, "note": "",
                                                   "completedAt": finished + 8 * MINUTE}))
    john.phone.delete("set", "pullUpSet0000002", stored_stamp(database, "gym_sets", "born", "pullUpSet0000002"))
    john.phone.command("gym.finish", {"sessionId": "finishedWorkout1", "finishedAt": finished + HOUR})
    john.phone.write("set", "pullUpSet0000003", {"reps": 7, "note": "Counted again"},
                     stored_stamp(database, "gym_sets", "born", "pullUpSet0000003"))

    opened = start - 30 * MINUTE
    john.phone.command("gym.start", {"id": "openWorkout00001", "routineId": "lowerDay00000001", "startedAt": opened,
                                     "joinOpenSession": False})
    john.mcp.call("gym_start_session", {"id": "joinedStart00001", "startedAt": opened + MINUTE, "joinOpenSession": True})
    john.mcp.call("gym_log_sets", {"sessionId": "openWorkout00001", "sets": [
        {"id": "openSet000000001", "exerciseId": "back-squat", "weightKg": 60, "reps": 5,
         "completedAt": opened + 2 * MINUTE},
        {"id": "openSet000000002", "exerciseId": "back-squat", "weightKg": 82.5, "reps": 5,
         "completedAt": opened + 6 * MINUTE}]})


def seed_notes(john: Account, database: str):
    john.mcp.call("gym_save_note", {"id": "noteKnee00000001", "title": "Knee", "body": "Left knee clicks below parallel."})
    john.mcp.call("gym_save_note", {"id": "noteKneeAgain001", "title": "Knee", "body": "Left knee clicks below parallel."})
    john.phone.create(("note", "noteGoal00000001", {"title": "Goal", "body": "Squat 140 kg by June.", "ord": "a0"}))
    john.phone.create(("note", "noteOld000000001", {"title": "Old", "body": "", "ord": "a1"}))
    john.phone.write("note", "noteGoal00000001", {"body": "Squat 150 kg by June 🎯"},
                     stored_stamp(database, "gym_notes", "born", "noteGoal00000001"))
    john.phone.delete("note", "noteOld000000001", stored_stamp(database, "gym_notes", "born", "noteOld000000001"))


def seed_body(john: Account):
    for day, kg in (("2026-01-05", 82.4), ("2026-01-06", 82), ("2026-01-07", 81.95)):
        john.phone.weigh_in(day, kg)
    john.phone.weigh_in("2026-01-06", 82.15)
    john.phone.delete("weighin", "2026-01-05")
    john.phone.write("prefs", "prefs", {"units": "kg", "restSeconds": None, "confirmSound": True})


def seed_routine_proposals(john: Account):
    def revision(name: str, kg: float) -> dict:
        return {"routineId": "upperDay00000001", "name": name, "summary": f"Bench at {kg} kg",
                "entries": [{"exerciseId": "bench-press", "sets": [{"reps": 5, "weightKg": kg}] * 3},
                            {"exerciseId": "pull-up"}]}

    john.mcp.call("gym_propose_routine_change", {"id": "proposal00000001", **revision("Upper day", 71)})
    john.phone.command("gym.dismissProposal", {"proposalId": "proposal00000001"})
    john.mcp.call("gym_propose_routine_change", {"id": "proposal00000002", **revision("Upper day", 72)})
    john.mcp.call("gym_propose_routine_change", {"id": "proposal00000003", **revision("Upper day two", 72.5)})
    john.phone.command("gym.applyProposal", {"proposalId": "proposal00000003"})
    john.mcp.call("gym_propose_routine_change", {"id": "proposal00000004", **revision("Upper day two", 75)})
    john.mcp.call("gym_propose_routine_removal", {"id": "proposal00000005", "routineId": "oldDay0000000001",
                                                  "summary": "Nobody trains it."})
    john.phone.command("gym.applyProposal", {"proposalId": "proposal00000005"})


# Two conversations, one deleted after a proposal came of it, and the workout proposals of the open workout.
def seed_conversations(john: Account, database: str):
    def turn(thread: str, question: str) -> tuple:
        return (("thread", f"thread{thread}00001", {"title": question}),
                ("message", f"question{thread}001", {"threadId": f"thread{thread}00001", "role": "lifter",
                                                     "text": question, "at": now_ms()}),
                ("message", f"answer{thread}00001", {"threadId": f"thread{thread}00001", "role": "coach",
                                                     "replica": john.replica, "state": "running", "at": now_ms()}))

    def workout_proposal(number: int, kg: float) -> tuple:
        kept = {"sets": [{"reps": 5, "weightKg": 60}, {"reps": 5, "weightKg": 82.5}, {"weightKg": 90}, {"reps": 8}, {}],
                "restSeconds": 180}
        return ("workoutProposal", f"workoutProposal{number}", {
            "sessionId": "openWorkout00001", "summary": f"Push the sled at {kg} kg", "door": "ask",
            "connection": "", "agent": "", "changes": [
                {"kind": "kept", "exerciseId": "back-squat", "before": kept, "after": kept},
                {"kind": "retargeted", "exerciseId": "sledPush00000001", "before": {},
                 "after": {"sets": [{"reps": 10, "weightKg": kg}]}}]})

    def plan_guard() -> list:
        return [{"t": "session", "id": "openWorkout00001", "field": "plan",
                 "stamp": stored_stamp(database, "gym_sessions", "plan_stamp", "openWorkout00001")}]

    john.phone.create(*turn("Heavy", "How heavy today?"))
    john.phone.write("message", "answerHeavy00001", {
        "state": "completed", "text": "Add **2.5 kg** to the squat.",
        "receipt": {"read": {"sets": 5, "sessions": 3, "weeks": 2}, "results": [], "truncated": True},
        "calls": [{"callId": "context-list_sessions", "name": "list_sessions", "input": {}, "outcome": "ok",
                   "created": [], "read": {"sessions": ["finishedWorkout1"], "sets": [], "weeks": [1759708800000]}}]},
        stored_stamp(database, "gym_messages", "born", "answerHeavy00001"))

    john.phone.create(workout_proposal(1, 100), guard=plan_guard())
    john.phone.command("gym.dismissWorkoutProposal", {"proposalId": "workoutProposal1"})
    john.phone.create(workout_proposal(2, 110), guard=plan_guard())
    john.phone.command("gym.applyWorkoutProposal", {"proposalId": "workoutProposal2"})

    john.phone.create(*turn("Gone", "Should I drop this day?"))
    john.phone.delete("thread", "threadGone00001", stored_stamp(database, "gym_threads", "born", "threadGone00001"))


# The routine as Coach made it. The server took it from its own Coach alone, which is gone, so it is stored here as that
# server stored one: its row, the next seq, and its hash added to the scope's digest.
def seed_routine_creation(john: Account, database: str):
    scope = f"acct:{john.id}/gym"
    seq = int(psql(database, f"select seq + 1 from sync_scopes where key = '{scope}'"))
    at = now_ms()
    snapshot = {"id": "upperDay00000001", "name": "Upper day", "position": 1, "revision": 1,
                "entries": [{"exerciseId": "bench-press", "position": 1, "sets": [{"reps": 5, "weightKg": 70.25}]}]}
    row = {"t": "routineCreation", "id": "upperDay00000001", "f": {"snapshot": [snapshot, f"{at}:0:srv"]}, "seq": seq,
           "rc": at, "ru": at}

    canonical = json.dumps(row, sort_keys=True, separators=(",", ":"))
    held = int(psql(database, f"select encode(digest, 'hex') from sync_scopes where key = '{scope}'"), 16)
    digest = (held + int(hashlib.sha256(canonical.encode()).hexdigest(), 16)) % 2**256
    psql(database, f"insert into gym_routine_creations (routine_id, user_id, routine, seq, rc, ru, snapshot_stamp) values "
                   f"('upperDay00000001', '{john.id}', '{json.dumps(snapshot)}', {seq}, {at}, {at}, '{at}:0:srv');"
                   f"update sync_scopes set seq = {seq}, digest = decode('{digest:064x}', 'hex') where key = '{scope}'")


# Links to workouts and to the log: some open, some revoked, and one of each made so long ago that it ran out.
def seed_shares(server: Server, john: Account, database: str, start: int):
    for workout in ("importedWorkout1", "correctedWorkout", "finishedWorkout1"):
        john.mcp.call("gym_share_session", {"sessionId": workout})
    john.mcp.call("gym_revoke_share", {"sessionId": "correctedWorkout"})

    recent = {"scope": "range", "from": start - 25 * DAY, "until": start}
    for share in ({"id": "logShareSnapshot", "mode": "snapshot", "scope": "all"},
                  {"id": "logShareLive0001", "mode": "live", **recent},
                  {"id": "logShareRevoked1", "mode": "live", "scope": "all"},
                  {"id": "logShareRanOut01", "mode": "snapshot", **recent}):
        server.request("POST", "/v1/gym/log-shares", john.session, share, {"Sync-Schema": str(SCHEMA)})
    server.request("DELETE", "/v1/gym/log-shares/logShareRevoked1", john.session, headers={"Sync-Schema": str(SCHEMA)})

    psql(database, f"update gym_session_shares set created_at = created_at - interval '40 days', "
                   f"expires_at = expires_at - interval '40 days' where session_id = 'finishedWorkout1';"
                   f"update gym_log_shares set created_ms = created_ms - {40 * DAY}, "
                   f"expires_ms = expires_ms - {40 * DAY} where id = 'logShareRanOut01'")


# ── Jane trains in pounds and walked away from a workout nobody has closed yet, so the pull itself closes it ──────────


def seed_jane(server: Server, jane: Account, start: int):
    jane.phone.write("prefs", "prefs", {"units": "lb"})
    jane.phone.command("gym.start", {"id": "janeWorkout00001", "startedAt": start - 8 * HOUR, "joinOpenSession": False})
    jane.phone.create(("set", "janeSet000000001", {
        "sessionId": "janeWorkout00001", "exerciseId": "deadlift", "weightKg": 100, "reps": 5, "note": "",
        "completedAt": start - 7 * HOUR}))


# The tables' rows alone: neither the lines only psql reads, nor the seed movements, which the schema brings itself.
def dump_source(database: str, out: Path):
    tables = [argument for table in DUMPED_TABLES for argument in ("--table", f"public.{table}")]
    dumped = subprocess.run(["pg_dump", "--data-only", "--column-inserts", "--no-owner", "--no-privileges", *tables,
                             database], check=True, capture_output=True, text=True, env={**os.environ, "PGTZ": "UTC"})

    kept = []
    for line in dumped.stdout.splitlines(keepends=True):
        is_seed = line.startswith("INSERT INTO public.gym_exercises ") and JOHN.id not in line
        if line.strip() and not is_seed and not line.startswith(("--", "\\")):
            kept.append(line)
    out.write_text("".join(kept))


def main() -> int:
    parser = argparse.ArgumentParser(description="Seed a C++ backend and write the gym copy tool's fixture.")
    parser.add_argument("--origin", required=True)
    parser.add_argument("--database", required=True)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()

    server = Server(args.origin)
    for account in (JOHN, JANE, NAMELESS):
        sign_in(server, args.database, account)

    start = now_ms()
    seed_movements(JOHN)
    seed_routines(JOHN, args.database)
    seed_finished_workouts(JOHN, args.database, start)
    seed_live_workouts(JOHN, args.database, start)
    seed_notes(JOHN, args.database)
    seed_body(JOHN)
    seed_routine_proposals(JOHN)
    seed_conversations(JOHN, args.database)
    seed_routine_creation(JOHN, args.database)
    seed_shares(server, JOHN, args.database, start)
    seed_jane(server, JANE, start)
    NAMELESS.phone.weigh_in("2026-01-07", 70)

    old_server = OldServer(args.origin)
    answers = [answer for account in (JOHN, JANE, NAMELESS) for answer in old_server.pull(account.session, SCOPE)]
    (args.out / "pulls.jsonl").write_bytes(b"".join(answer + b"\n" for answer in answers))
    dump_source(args.database, args.out / "source.sql")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Refused as refusal:
        print(f"generate.py: {refusal}", file=sys.stderr)
        sys.exit(1)
