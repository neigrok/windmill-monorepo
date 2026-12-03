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
WRITE = re.compile(rb'\b(DEBUG|INFO|WARN|ERROR) +write (\{[^\n]*\}) - ')

HOUSE = "00000000-0000-4000-8000-00000000d3e0"
DEMO = "t_9e407a96b5330ebe"


def psql(url, *arguments, sql=None):
    return subprocess.run(["psql", url, "-XAtq", "-v", "ON_ERROR_STOP=1", *arguments], input=sql, text=True,
                          capture_output=True, check=True, timeout=120).stdout


def query(url, sql):
    return psql(url, "-c", sql).strip()


# Each case seeds a database of its own, which db/schema.sql builds with the public demo in roadmap's own tables.
def own_database(test, name):
    maintenance = os.environ.get("DATABASE_URL")
    if not maintenance:
        raise unittest.SkipTest("WM_PG_TEST requires DATABASE_URL")
    database = f"wm_roadmap_seed_demo_{name}_{os.getpid()}"
    psql(maintenance, "-c", f'DROP DATABASE IF EXISTS "{database}"')
    psql(maintenance, "-c", f'CREATE DATABASE "{database}" TEMPLATE template0 ENCODING \'UTF8\'')
    test.addCleanup(psql, maintenance, "-c", f'DROP DATABASE IF EXISTS "{database}" WITH (FORCE)')
    url = re.sub(r"^(postgres(?:ql)?://[^/?]*)/[^?]*", rf"\1/{database}", maintenance)
    if url == maintenance:
        raise AssertionError("DATABASE_URL names no database to replace")
    psql(url, "-f", SCHEMA)
    return url


class ToolTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="roadmap-seed-demo-")
        self.addCleanup(directory.cleanup)
        self.env = {**os.environ, "SENTRY_DSN": "", "PGCONNECT_TIMEOUT": "1",
                    "WINDMILL_LOG_EMERGENCY_FILE": str(Path(directory.name) / "emergency.log")}

    def run_tool(self, url):
        result = subprocess.run([TOOL], capture_output=True, env={**self.env, "DATABASE_URL": url}, timeout=120)
        return result, [json.loads(line) for line in result.stdout.decode().splitlines()]

    def write_lines(self, result):
        records = [(json.loads(line), level.decode()) for level, line in WRITE.findall(result.stderr)]
        return [(record["operation"], record["outcome"], level) for record, level in records
                if record["operation"] == "roadmap.seed-demo"]

    def engine(self, url):
        return psql(url, "-c", "select md5(string_agg(s::text, ',' order by key)) from sync_scopes s",
                    *[arg for table in ("roadmap_trees", "roadmap_metas", "roadmap_nodes", "roadmap_edges", "roadmap_kinds",
                                        "roadmap_progress", "roadmap_pointers")
                      for arg in ("-c", f"select md5(string_agg(r::text, ',' order by scope_key, id)) from {table} r")])


class ConfigurationTest(ToolTest):
    def test_an_argument_or_no_database_is_refused_before_anything_runs(self):
        for arguments, env in ((["demo"], self.env), ([], {k: v for k, v in self.env.items() if k != "DATABASE_URL"})):
            with self.subTest(arguments=arguments):
                result = subprocess.run([TOOL, *arguments], capture_output=True, env=env, timeout=60)
                self.assertEqual((result.returncode, result.stdout), (2, b""), result.stderr.decode())
                self.assertIn(b"usage: windmill_roadmap_seed_demo", result.stderr)


@unittest.skipUnless(os.environ.get("WM_PG_TEST"), "SKIP: set WM_PG_TEST and DATABASE_URL for Postgres cases")
class SeedingTest(ToolTest):
    def test_the_demo_is_seeded_when_the_engine_lacks_it_and_never_written_again(self):
        url = own_database(self, "seeded")
        result, reports = self.run_tool(url)
        self.assertEqual(result.returncode, 0, result.stderr.decode())
        self.assertEqual(reports, [{"verdict": "seeded", "counts": {"adopted": {"roadmaps": 1}}}])
        self.assertEqual(self.write_lines(result), [("roadmap.seed-demo", "seeded", "INFO")])
        self.assertEqual(query(url, f"select s.owner, m.title, m.reach from roadmap_trees t join sync_scopes s on s.key = t.scope_key "
                                    f"join roadmap_metas m on m.scope_key = 'tree:' || t.id where t.id = '{DEMO}'"),
                         f"{HOUSE}|Learn to sail|public")
        seeded = self.engine(url)
        psql(url, "-c", f"update trees set title = 'Renamed' where id = '{DEMO}'", "-f", SCHEMA)
        result, reports = self.run_tool(url)
        self.assertEqual((result.returncode, reports), (0, [{"verdict": "present", "counts": {}}]))
        self.assertEqual(self.engine(url), seeded)

    def test_a_database_without_the_demo_rows_seeds_nothing_and_says_so(self):
        url = own_database(self, "absent")
        psql(url, "-c", f"delete from trees where id = '{DEMO}'")
        result, reports = self.run_tool(url)
        self.assertEqual((result.returncode, reports), (3, [{"verdict": "noSource", "counts": {}}]), result.stderr.decode())
        self.assertEqual(self.write_lines(result), [("roadmap.seed-demo", "noSource", "WARN")])
        self.assertEqual(query(url, "select count(*) from roadmap_trees"), "0")


if __name__ == "__main__":
    unittest.main(verbosity=2)
