import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest


TOOL = sys.argv.pop(1)
SCHEMA = sys.argv.pop(1)
WRITE = re.compile(rb'write (\{[^\n]*\}) - ')
FAILED = b"The subtree inventory could not be read.\n"
NOT_TAKEN = b"The subtree inventory was counted, and stdout did not take the counts.\n"
UNCONFIGURED = b"The subtree inventory needs DATABASE_URL.\n"

MINE = "aaaaaaaa-0000-4000-8000-00000000000a"
THEIRS = "bbbbbbbb-0000-4000-8000-00000000000b"


def literal(value):
    if value is None:
        return "NULL"
    if isinstance(value, bool):
        return "true" if value else "false"
    return "'" + value.replace("'", "''") + "'"


def psql(url, *arguments, sql=None):
    return subprocess.run(["psql", url, "-XAtq", "-v", "ON_ERROR_STOP=1", *arguments], input=sql, text=True,
                          capture_output=True, check=True, timeout=120).stdout


# The tool reads the whole database, so each class runs it on one of its own that holds `sql` alone.
def own_database(test_class, name, sql):
    maintenance = os.environ.get("DATABASE_URL")
    if not maintenance:
        raise unittest.SkipTest("WM_PG_TEST requires DATABASE_URL")
    database = f"wm_subtree_inventory_{name}_{os.getpid()}"
    psql(maintenance, "-c", f'DROP DATABASE IF EXISTS "{database}"')
    psql(maintenance, "-c", f'CREATE DATABASE "{database}"')
    test_class.addClassCleanup(psql, maintenance, "-c", f'DROP DATABASE IF EXISTS "{database}" WITH (FORCE)')
    url = re.sub(r"^(postgres(?:ql)?://[^/?]*)/[^?]*", rf"\1/{database}", maintenance)
    if url == maintenance:
        raise AssertionError("DATABASE_URL names no database to replace")
    psql(url, "-f", SCHEMA)
    psql(url, sql=sql)
    return url


class ToolTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="subtree-inventory-")
        self.addCleanup(directory.cleanup)
        self.env = {**os.environ, "SENTRY_DSN": "", "PGCONNECT_TIMEOUT": "1",
                    "WINDMILL_LOG_EMERGENCY_FILE": str(Path(directory.name) / "emergency.log")}

    def invoke(self, env):
        return subprocess.run([TOOL], capture_output=True, env=env, timeout=60)

    def completion(self, result, outcome):
        records = [json.loads(match) for match in WRITE.findall(result.stderr)]
        self.assertEqual(len(records), 1, result.stderr.decode())
        record = records[0]
        self.assertEqual((record["operation"], record["product"], record["door"], record["outcome"]),
                         ("roadmap.subtree.inventory", "roadmap", "tool", outcome))


class FailureTest(ToolTest):
    def test_without_a_database_url_it_says_so_in_one_fixed_sentence_and_prints_nothing(self):
        for value in (None, ""):
            env = dict(self.env)
            env.pop("DATABASE_URL", None)
            if value is not None:
                env["DATABASE_URL"] = value
            with self.subTest(value=value):
                result = self.invoke(env)
                self.assertEqual(result.returncode, 2, result.stderr.decode())
                self.assertEqual(result.stdout, b"")
                self.assertIn(UNCONFIGURED, result.stderr)
                self.completion(result, "configuration-unavailable")

    def test_an_unreachable_database_fails_in_one_fixed_sentence_without_its_credentials(self):
        env = {**self.env, "DATABASE_URL": "postgresql://PRIVATE_USER:PRIVATE_PASSWORD@/PRIVATE_DATABASE"
               "?host=/nonexistent/private-socket"}
        result = self.invoke(env)
        self.assertEqual(result.returncode, 1, result.stderr.decode())
        self.assertEqual(result.stdout, b"")
        self.assertIn(FAILED, result.stderr)
        self.completion(result, "failed")
        for private in ("PRIVATE_USER", "PRIVATE_PASSWORD", "PRIVATE_DATABASE", "private-socket"):
            self.assertNotIn(private.encode(), result.stderr)


# The engine's roadmap tables alone: each filled bucket holds a number no other bucket of its object holds, and the
# house's differ from people's bucket by bucket, so none can be read for another. An unlisted visibility or reach counts
# as other, as every value admission refuses does. Rows the tool leaves out stand beside.
@unittest.skipUnless(os.environ.get("WM_PG_TEST"), "SKIP: set WM_PG_TEST and DATABASE_URL for Postgres cases")
class EngineCountsTest(ToolTest):
    @classmethod
    def setUpClass(cls):
        house = "00000000-0000-4000-8000-00000000d3e0"
        client = "r_a1b2c3d4e5f6"
        client_ending_in_srv = "r_a1b2c3d4esrv"
        # (count, owner, alive, subtree, meta): `count` roadmaps alike, a subtree under its owner's first roadmap;
        # meta is (visibility, reach), None where the roadmap's tree scope holds none.
        groups = [
            (2, MINE, True, False, ("private", "private")),
            (1, MINE, True, False, ("private", "public")),
            (1, MINE, True, False, ("unlisted", "unlisted")),
            (1, THEIRS, True, False, ("unlisted", "unlisted")),
            (4, MINE, True, False, ("public", "public")),
            (1, MINE, True, False, None),
            (4, MINE, True, False, (None, None)),
            (5, MINE, True, False, ("secret", "secret")),
            (2, MINE, True, True, (None, "private")),
            (3, MINE, True, True, (None, "unlisted")),
            (1, THEIRS, True, True, (None, "public")),
            (2, house, True, False, ("private", "private")),
            (1, house, True, False, ("unlisted", "unlisted")),
            (3, house, True, False, ("public", "public")),
            (4, house, True, False, (None, None)),
            (5, house, True, False, ("secret", "secret")),
            (1, house, True, True, (None, "private")),
            (2, house, True, True, (None, "unlisted")),
            (3, house, True, True, (None, "public")),
            (1, MINE, False, False, ("unlisted", "unlisted")),
            (1, MINE, False, True, (None, "unlisted")),
            (1, house, False, False, ("public", "public")),
        ]
        roadmaps, first = [], {}
        for count, owner, alive, subtree, meta in groups:
            for _ in range(count):
                id = f"t_ee{len(roadmaps) + 1:014x}"
                first.setdefault(owner, id)
                roadmaps.append((id, owner, alive, first[owner] if subtree else None, meta))
        cls.roadmaps = roadmaps
        mine = [id for id, owner, alive, parent, meta in roadmaps if owner == MINE and alive and not parent]
        theirs = next(id for id, owner, alive, parent, meta in roadmaps if owner == THEIRS)
        gone = next(id for id, owner, alive, parent, meta in roadmaps if owner == MINE and not alive)
        # (roadmap, account, step, life, the life stamp's actor, opens)
        cls.pointers = [
            (mine[0], MINE, "undone-in-mine", "alive", "srv", None),
            (theirs, THEIRS, "undone-in-theirs", "alive", "srv", None),
            (mine[0], MINE, "put-again-1", "alive", client, None),
            (mine[1], MINE, "put-again-2", "alive", client_ending_in_srv, None),
            (mine[2], MINE, "put-again-3", "alive", client_ending_in_srv, None),
            (mine[0], MINE, "restored-whole", "alive", "srv", mine[3]),
            (mine[1], MINE, "put-whole", "alive", client, mine[3]),
            (mine[1], MINE, "cleared", "dead", client, None),
            (gone, MINE, "in-a-deleted-roadmap", "alive", client, None),
        ]
        cls.named = {MINE, THEIRS, house, client, client_ending_in_srv, "secret", "holder", "mine@example.test",
                     "theirs@example.test", "house@windmill.invalid"}
        cls.named |= {id for id, *rest in roadmaps}
        cls.named |= {step for tree, account, step, *rest in cls.pointers}
        alive = {id: living for id, owner, living, parent, meta in roadmaps}
        stamp = f"'1:0:{client}'"
        rows = [f"INSERT INTO users (id, email) VALUES ({literal(MINE)}, 'mine@example.test'), "
                f"({literal(THEIRS)}, 'theirs@example.test'), ({literal(house)}, 'house@windmill.invalid');"]
        rows += [f"INSERT INTO sync_scopes (key, kind, owner) VALUES ('acct:{account}/roadmap', 'product', "
                 f"{literal(account)}::uuid);" for account in (MINE, THEIRS, house)]
        rows += [f"INSERT INTO sync_scopes (key, kind, owner, state, dead_at) VALUES ('tree:{id}', 'tree', "
                 f"{literal(owner)}::uuid, {literal('alive' if living else 'dead')}, {'NULL' if living else '1'});"
                 for id, owner, living, parent, meta in roadmaps]
        rows += [f"INSERT INTO sync_scopes (key, kind, owner, state, dead_at) VALUES ('acct:{account}/overlay/{tree}', "
                 f"'overlay', {literal(account)}::uuid, {literal('alive' if alive[tree] else 'dead')}, "
                 f"{'NULL' if alive[tree] else '1'});"
                 for tree, account in sorted({(tree, account) for tree, account, *rest in cls.pointers})]
        rows += [f"INSERT INTO roadmap_trees (scope_key, id, seq, rc, ru, born, life, life_stamp, parent) VALUES "
                 f"('acct:{owner}/roadmap', {literal(id)}, 1, 1, 1, {stamp}, {literal('alive' if living else 'dead')}, "
                 f"{stamp}, {literal(json.dumps({'tree': parent, 'step': 'holder'}) if parent else None)});"
                 for id, owner, living, parent, meta in roadmaps]
        rows += [f"INSERT INTO roadmap_metas (scope_key, id, seq, rc, ru, visibility, visibility_stamp, reach, "
                 f"reach_stamp) VALUES ('tree:{id}', 'meta', 1, 1, 1, {literal(meta[0])}, "
                 f"{stamp if meta[0] else 'NULL'}, {literal(meta[1])}, {stamp if meta[1] else 'NULL'});"
                 for id, owner, living, parent, meta in roadmaps if meta]
        rows += [f"INSERT INTO roadmap_pointers (scope_key, id, seq, rc, ru, life, life_stamp, opens, opens_stamp) "
                 f"VALUES ('acct:{account}/overlay/{tree}', {literal(step)}, 1, 1, 1, {literal(life)}, '5:0:{actor}', "
                 f"{literal(opens)}, {stamp if opens else 'NULL'});"
                 for tree, account, step, life, actor, opens in cls.pointers]
        cls.url = own_database(cls, "engine", "\n".join(rows))

    def snapshot(self):
        return psql(self.url,
                    "-c", "SELECT md5(string_agg(s::text, ',' ORDER BY key)) FROM sync_scopes s",
                    "-c", "SELECT md5(string_agg(t::text, ',' ORDER BY id)) FROM roadmap_trees t",
                    "-c", "SELECT md5(string_agg(m::text, ',' ORDER BY scope_key)) FROM roadmap_metas m",
                    "-c", "SELECT md5(string_agg(p::text, ',' ORDER BY scope_key, id)) FROM roadmap_pointers p")

    def test_it_counts_every_alive_roadmap_by_owner_and_visibility_and_every_pointer_without_opens_by_door(self):
        before = self.snapshot()
        for options in ("", "-c default_transaction_read_only=on"):
            with self.subTest(options=options):
                result = self.invoke({**self.env, "DATABASE_URL": self.url, "PGOPTIONS": options})
                self.assertEqual(result.returncode, 0, result.stderr.decode())
                self.assertEqual(result.stdout.count(b"\n"), 1)
                self.assertEqual(json.loads(result.stdout), {
                    "visibility": {
                        "house": {
                            "roots": {"private": 2, "public": 3, "unset": 4, "other": 6},
                            "subtrees": {"private": 1, "public": 3, "unset": 0, "other": 2}},
                        "people": {
                            "roots": {"private": 3, "public": 4, "unset": 5, "other": 7},
                            "subtrees": {"private": 2, "public": 1, "unset": 0, "other": 3}}},
                    "pointersWithoutOpens": {"restore": 2, "clientPut": 3},
                })
                self.completion(result, "ok")
                for name in self.named:
                    self.assertNotIn(name.encode(), result.stdout, name)
                    self.assertNotIn(name.encode(), result.stderr, name)
        self.assertEqual(self.snapshot(), before)

    def test_a_stdout_that_takes_nothing_fails_saying_so_and_not_that_the_read_failed(self):
        result = subprocess.run([TOOL], stdout=None, stderr=subprocess.PIPE, env={**self.env, "DATABASE_URL": self.url},
                                timeout=60, preexec_fn=lambda: os.close(1))
        self.assertEqual(result.returncode, 1, result.stderr.decode())
        self.assertIn(NOT_TAKEN, result.stderr)
        self.assertNotIn(FAILED, result.stderr)
        self.completion(result, "failed")


if __name__ == "__main__":
    unittest.main(verbosity=2)
