#!/usr/bin/env python3
import argparse
from pathlib import Path
import re
import subprocess
import unittest
from urllib.parse import urlsplit, urlunsplit
import uuid


ROOT = Path(__file__).resolve().parents[2]
SCHEMA = ROOT / "backend/db/schema.sql"
SCRIPT = ROOT / ".github/ops/journal-emptied-pages.sql"
PAGE = ROOT / "backend/products/journal/domain/Page.h"

PAGES = r"""
\set john '00000000-0000-4000-8000-000000000001'
\set jane '00000000-0000-4000-8000-000000000002'
insert into users (id, email) values (:'john', 'john@example.test'), (:'jane', 'jane@example.test');

insert into journal_page (user_id, day, body) values
  (:'john', '2026-01-01', ''), (:'john', '2026-01-02', 'Big day'), (:'john', '2026-01-03', 'Small day'), (:'john', '2026-01-04', ''),
  (:'jane', '2026-01-01', 'v'), (:'jane', '2026-01-02', E' \n\u00a0\u000b');
insert into journal_page_revision (user_id, day, body, engine_rev) values
  (:'john', '2026-01-01', 'Emptied', 1), (:'john', '2026-01-01', 'Emptied later', 2), (:'john', '2026-01-02', 'Big', 3),
  (:'jane', '2026-01-01', 'Short', 1), (:'jane', '2026-01-02', 'Blank now', 2);

insert into journal_span (user_id, span_id, day, ord, lo, hi, text, text_sha256, vector, embed_version) values
  (:'john', 1, '2026-01-01', 0, 0, 7, 'Emptied', '', '', 'test'), (:'john', 2, '2026-01-02', 0, 0, 7, 'Big day', '', '', 'test'),
  (:'john', 3, '2026-01-03', 0, 0, 9, 'Small day', '', '', 'test'), (:'john', 4, '2026-01-04', 0, 0, 7, 'Emptied', '', '', 'test'),
  (:'jane', 5, '2026-01-01', 0, 0, 1, 'v', '', '', 'test');
insert into journal_echo (user_id, trigger_day, trigger_span_id, match_day, match_span_id) values
  (:'john', '2026-01-02', 2, '2026-01-01', 1), (:'john', '2026-01-03', 3, '2026-01-02', 2), (:'john', '2026-01-04', 4, '2026-01-03', 3);
"""

KEPT = r"""
select 'version', email, day, body from journal_page_revision join users on id = user_id
union all select 'passage', email, day, text from journal_span join users on id = user_id
union all select 'echo', email, trigger_day, match_day::text from journal_echo join users on id = user_id
order by 1, 2, 3, 4;
"""


class JournalEmptiedPagesTest(unittest.TestCase):
    maintenance = ""

    def setUp(self):
        name = f"journal_emptied_{uuid.uuid4().hex[:12]}"
        self.database = urlunsplit(urlsplit(self.maintenance)._replace(path=f"/{name}"))
        self.psql(self.maintenance, f"create database {name} encoding 'UTF8' template template0")
        self.addCleanup(self.psql, self.maintenance, f"drop database {name} with (force)")

        self.psql(self.database, SCHEMA.read_text())
        self.psql(self.database, PAGES)

    def psql(self, database, sql, *options):
        command = ["psql", database, "-X", "-q", "-A", "-t", "-v", "ON_ERROR_STOP=1", *options]
        return subprocess.run(command, input=sql, text=True, capture_output=True, check=True).stdout.splitlines()

    def test_count_reads_what_emptied_pages_left_and_changes_nothing(self):
        before = self.psql(self.database, KEPT)

        counted = self.psql(self.database, SCRIPT.read_text(), "-v", "mode=count")

        self.assertEqual(counted, ["left: 3 older versions, 2 echoes, 2 passages, of 3 emptied pages"])
        self.assertEqual(self.psql(self.database, KEPT), before)

    def test_erase_takes_what_emptied_pages_left_and_keeps_every_written_page_whole(self):
        erased = self.psql(self.database, SCRIPT.read_text(), "-v", "mode=erase")
        again = self.psql(self.database, SCRIPT.read_text(), "-v", "mode=erase")

        nothing_left = "left: 0 older versions, 0 echoes, 0 passages, of 3 emptied pages"
        self.assertEqual(erased, ["erased: 3 older versions, 2 echoes, 2 passages", nothing_left])
        self.assertEqual(again, ["erased: 0 older versions, 0 echoes, 0 passages", nothing_left])
        self.assertEqual(self.psql(self.database, KEPT), [
            "echo|john@example.test|2026-01-03|2026-01-02",
            "passage|jane@example.test|2026-01-01|v",
            "passage|john@example.test|2026-01-02|Big day",
            "passage|john@example.test|2026-01-03|Small day",
            "version|jane@example.test|2026-01-01|Short",
            "version|john@example.test|2026-01-02|Big",
        ])
        self.assertEqual(self.psql(self.database, "select count(*) from journal_page"), ["6"])

    def test_a_page_is_blank_by_the_characters_the_server_counts_as_blank(self):
        server = re.search(r'whitespace = "([^"]+)"', PAGE.read_text()).group(1)
        script = re.search(r"\\set blank 'E''(.+)'''", SCRIPT.read_text()).group(1)

        self.assertEqual(script.replace("\\\\", "\\").encode().decode("unicode_escape"), server.encode().decode("unicode_escape"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--maintenance-db", required=True, help="a database that may create and drop others")
    options, rest = parser.parse_known_args()
    JournalEmptiedPagesTest.maintenance = options.maintenance_db
    unittest.main(argv=[__file__, *rest])
