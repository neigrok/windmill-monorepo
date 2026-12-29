import json
from pathlib import Path
import re
import subprocess
import sys
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).parents[1]))
import ci_github


class FakeGitHub:
    def __init__(self, answers):
        self.answers = answers
        self.writes = []

    def __call__(self, command, **options):
        if command[:2] == ["gh", "api"]:
            return subprocess.CompletedProcess(command, 0, stdout=json.dumps(self.answers[command[2]]), stderr="")
        self.writes.append(command[1:])
        return subprocess.CompletedProcess(command, 0, stdout="", stderr="")


class CIGitHubTests(unittest.TestCase):
    repository = "owner/repo"

    def github(self, answers, dry_run=False):
        fake = FakeGitHub(answers)
        return ci_github.GitHub(self.repository, dry_run, run=fake), fake

    def test_a_red_run_names_its_red_jobs_on_each_pull_request_of_its_commit(self):
        github, fake = self.github({
            "repos/owner/repo/actions/runs/7/jobs?per_page=100": {"jobs": [
                {"name": "packages-and-builds", "conclusion": "success", "steps": [{"name": "Build"}]},
                {"name": "App tests / gym-journal", "conclusion": "failure", "steps": [{"name": "Run the UI tests"}]},
                {"name": "App tests / roadmap-shell", "conclusion": "cancelled", "steps": [{"name": "Run the UI tests"}]},
                {"name": "App tests / nightly", "conclusion": "cancelled", "steps": []},
                {"name": "report", "conclusion": None, "steps": []},
            ]},
            "repos/owner/repo/commits/abc123456789/pulls": [{"number": 41}, {"number": 42}],
        })
        jobs = ci_github.red_jobs(github, "7")
        self.assertEqual(["App tests / gym-journal", "App tests / roadmap-shell", "App tests / nightly (never got a machine)"], jobs)
        body = ci_github.report_body("iOS CI", "main", "abc123456789", "https://example/7", jobs, "Fix it.")
        self.assertEqual("iOS CI is red on `main` at abc123456: https://example/7\n\n"
                         "Failing: App tests / gym-journal; App tests / roadmap-shell; App tests / nightly (never got a machine)\n\n"
                         "Fix it.", body)
        self.assertEqual([41, 42], ci_github.report_on_pulls(github, "abc123456789", body))
        self.assertEqual([["pr", "comment", "41", "--repo", self.repository, "--body", body],
                          ["pr", "comment", "42", "--repo", self.repository, "--body", body]], fake.writes)

    def test_a_red_nightly_comments_on_its_open_issue_or_opens_one(self):
        title = "iOS nightly is red"
        github, fake = self.github({"repos/owner/repo/issues?state=open&per_page=100": [
            {"number": 5, "title": title, "pull_request": {}}, {"number": 9, "title": title}, {"number": 3, "title": "Other"}]})
        self.assertEqual(9, ci_github.report_on_issue(github, title, "red"))
        github, opened = self.github({"repos/owner/repo/issues?state=open&per_page=100": []})
        self.assertIsNone(ci_github.report_on_issue(github, title, "red"))
        self.assertEqual([["issue", "comment", "9", "--repo", self.repository, "--body", "red"]], fake.writes)
        self.assertEqual([["issue", "create", "--repo", self.repository, "--title", title, "--body", "red"]], opened.writes)

    def test_only_the_kept_entry_of_a_family_stays_and_a_dry_run_writes_nothing(self):
        caches = {"repos/owner/repo/actions/caches?key=ios-app-build-&per_page=100": {"actions_caches": [
            {"id": 1, "key": "ios-app-build-27A-2026-11-30"}, {"id": 2, "key": "ios-app-build-27A-2026-12-01"},
            {"id": 3, "key": "ios-app-build-27B-2026-11-29"}]}}
        github, fake = self.github(caches)
        deleted = ci_github.prune_caches(github, "ios-app-build-", "ios-app-build-27A-2026-12-01")
        self.assertEqual([1, 3], [entry["id"] for entry in deleted])
        self.assertEqual([["cache", "delete", "1", "--repo", self.repository], ["cache", "delete", "3", "--repo", self.repository]],
                         fake.writes)
        github, dry = self.github(caches, dry_run=True)
        with patch("builtins.print") as printed:
            ci_github.prune_caches(github, "ios-app-build-", "ios-app-build-27A-2026-12-01")
        printed.assert_any_call("would run: gh cache delete 1 --repo owner/repo")
        self.assertEqual([], dry.writes)
        github, unsaved = self.github(caches)
        with patch("builtins.print"):
            self.assertEqual([], ci_github.prune_caches(github, "ios-app-build-", "ios-app-build-27A-2026-12-02"))
        self.assertEqual([], unsaved.writes)


class SparseCheckoutTests(unittest.TestCase):
    def test_an_ios_job_with_a_sparse_checkout_runs_inside_what_it_checks_out(self):
        workflows = sorted((Path(__file__).parents[5] / ".github/workflows").glob("ios*.yml"))
        checked = []
        for workflow in workflows:
            text = workflow.read_text()
            default = re.search(r"^defaults:\n  run:\n    working-directory: (\S+)$", text, re.M)
            for block in re.split(r"^(?=  [\w-]+:$)", text.split("\njobs:\n", 1)[1], flags=re.M):
                sparse = re.search(r"sparse-checkout: (.+)$((?:\n {12}\S.*)*)", block, re.M)
                if not sparse:
                    continue
                paths = [sparse[1]] if sparse[1] != "|" else sparse[2].split()
                own = re.search(r"^    defaults:\n      run:\n        working-directory: (\S+)$", block, re.M)
                directory = (own or default)[1] if own or default else "."
                job = block.split(":", 1)[0].strip()
                checked.append(f"{workflow.name} {job}")
                self.assertTrue(directory == "." or any(directory == path or directory.startswith(f"{path}/") for path in paths),
                                f"{workflow.name} {job} runs in {directory}, outside its sparse checkout {paths}")
        self.assertGreaterEqual(len(checked), 3, checked)


if __name__ == "__main__":
    unittest.main()
