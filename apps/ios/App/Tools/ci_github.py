import argparse
import json
import os
import shlex
import subprocess

# What iOS CI writes to GitHub itself: a red run on main or a branch reaches the pull requests its commit belongs to, a red
# nightly one standing issue, and after main keeps a dated build, the older entries of that cache family are deleted so
# the repository's 10 GB of Actions cache stays with the other workflows.
RED = ("failure", "cancelled", "timed_out")


class GitHub:
    def __init__(self, repository, dry_run, run=subprocess.run):
        self.repository = repository
        self.dry_run = dry_run
        self.run = run

    def read(self, path):
        return json.loads(self.run(["gh", "api", path], check=True, capture_output=True, text=True).stdout)

    def write(self, *arguments):
        if self.dry_run:
            print("would run: gh " + shlex.join(arguments))
            return
        self.run(["gh", *arguments], check=True)


# A job no machine picked up ends cancelled, without a step.
def red_jobs(github, run_id):
    jobs = github.read(f"repos/{github.repository}/actions/runs/{run_id}/jobs?per_page=100")["jobs"]
    return [job["name"] if job["steps"] else f"{job['name']} (never got a machine)" for job in jobs if job["conclusion"] in RED]


def report_body(workflow, ref, sha, url, jobs, closing):
    failing = "; ".join(jobs) or "a job the run lists"
    return f"{workflow} is red on `{ref}` at {sha[:9]}: {url}\n\nFailing: {failing}\n\n{closing}"


def report_on_pulls(github, sha, body):
    pulls = [pull["number"] for pull in github.read(f"repos/{github.repository}/commits/{sha}/pulls")]
    for number in pulls:
        github.write("pr", "comment", str(number), "--repo", github.repository, "--body", body)
    return pulls


def report_on_issue(github, title, body):
    issues = github.read(f"repos/{github.repository}/issues?state=open&per_page=100")
    standing = [issue["number"] for issue in issues if issue["title"] == title and "pull_request" not in issue]
    if standing:
        github.write("issue", "comment", str(standing[0]), "--repo", github.repository, "--body", body)
        return standing[0]
    github.write("issue", "create", "--repo", github.repository, "--title", title, "--body", body)
    return None


def prune_caches(github, family, keep):
    entries = github.read(f"repos/{github.repository}/actions/caches?key={family}&per_page=100")["actions_caches"]
    if not any(entry["key"] == keep for entry in entries):
        print(f"::warning::{keep} is not in the cache, so the older entries of {family} stay.")
        return []
    superseded = [entry for entry in entries if entry["key"].startswith(family) and entry["key"] != keep]
    for entry in superseded:
        github.write("cache", "delete", str(entry["id"]), "--repo", github.repository)
    return superseded


def main():
    parser = argparse.ArgumentParser(description="iOS CI's own writes to GitHub.")
    parser.add_argument("--dry-run", action="store_true", help="Print each write instead of making it.")
    commands = parser.add_subparsers(dest="command", required=True)
    report = commands.add_parser("report", help="Say that this run is red, on its commit's pull requests or on one issue.")
    report.add_argument("--issue", help="The title of the one open issue a red run comments on, made when none is open.")
    prune = commands.add_parser("prune-caches", help="Delete every cache entry of a key family but the one just kept.")
    prune.add_argument("family")
    prune.add_argument("keep")
    arguments = parser.parse_args()
    github = GitHub(os.environ["GITHUB_REPOSITORY"], arguments.dry_run)
    if arguments.command == "prune-caches":
        deleted = prune_caches(github, arguments.family, arguments.keep)
        print(f"Kept {arguments.keep}; deleted {len(deleted)} older entries of {arguments.family}: {[entry['key'] for entry in deleted]}")
        return
    run_id, sha = os.environ["GITHUB_RUN_ID"], os.environ["GITHUB_SHA"]
    url = f"{os.environ['GITHUB_SERVER_URL']}/{github.repository}/actions/runs/{run_id}"
    closing = ("Fix it forward and close this issue once nightly is green again." if arguments.issue
               else "Whoever merged fixes it forward or reverts it (apps/ios/README.md).")
    body = report_body(os.environ["GITHUB_WORKFLOW"], os.environ["GITHUB_REF_NAME"], sha, url, red_jobs(github, run_id), closing)
    print(body)
    if arguments.issue:
        report_on_issue(github, arguments.issue, body)
        return
    if not report_on_pulls(github, sha, body):
        print(f"::warning::No pull request carries {sha}; only this run's page says it is red.")


if __name__ == "__main__":
    main()
