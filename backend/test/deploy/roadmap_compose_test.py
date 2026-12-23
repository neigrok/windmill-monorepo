#!/usr/bin/env python3
# The roadmap service as the production compose runs it, on the database its one-shot provisions: ROADMAP_IMAGE, the image
# under test, starts on an empty store, starts again on the same one, and answers its internal listener on internal-doors
# alone. The stack is a compose project of its own, removed at the end. Needs Docker with compose.
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile
import unittest


DEPLOY = Path(__file__).resolve().parents[2] / "deploy"


class RoadmapComposeTest(unittest.TestCase):
    maxDiff = None

    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="roadmap-compose-test-")
        self.addCleanup(directory.cleanup)
        self.project = Path(directory.name)
        shutil.copy(DEPLOY / "docker-compose.yml", self.project)
        # A host's own file, which compose reads into the server (README.md, "Roadmap's switch onto the sync engine").
        (self.project / "roadmap-engine.env").write_text("")
        # The service starts only beside a deployed web, whose pages it serves.
        shutil.copytree(DEPLOY.parents[1] / "services/roadmap/tests/api/web", self.project / "web")
        for folder in ("subscriptions-db", "ai-db", "roadmap-db"):
            shutil.copytree(DEPLOY / folder, self.project / folder)
        self.image = os.environ["ROADMAP_IMAGE"]
        self.internal_secret = secrets.token_hex(32)
        variables = {"POSTGRES_PASSWORD": secrets.token_hex(16), "SUBSCRIPTIONS_DB_PASSWORD": secrets.token_hex(32),
                     "AI_DB_PASSWORD": secrets.token_hex(32), "ROADMAP_DB_PASSWORD": secrets.token_hex(32),
                     "ROADMAP_PLATFORM_SECRET": secrets.token_hex(32), "ROADMAP_INTERNAL_SECRET": self.internal_secret,
                     "ROADMAP_IMAGE": self.image, "DOMAIN_APP": "app.localhost", "DOMAIN_API": "api.localhost",
                     "ACME_EMAIL": "ops@example.invalid"}
        (self.project / ".env").write_text("".join(f"{key}={value}\n" for key, value in variables.items()))

        self.name = "roadmap-compose-test-" + secrets.token_hex(4)
        self.addCleanup(self.compose, "down", "-v", "--remove-orphans", check=False)

    def compose(self, *arguments, check=True):
        result = subprocess.run(["docker", "compose", "-p", self.name, *arguments], cwd=self.project, capture_output=True,
                                text=True, timeout=300)
        if check:
            self.assertEqual(result.returncode, 0, result.stderr)
        return result

    def messages(self):
        lines = self.compose("logs", "--no-log-prefix", "roadmap").stdout.splitlines()
        return [json.loads(line).get("message") for line in lines if line.startswith("{")]

    # The status and body `url` answers another container on the network, or None where nothing there answers it.
    def ask(self, network, url, *options):
        answered = subprocess.run(["docker", "run", "--rm", "--network", f"{self.name}_{network}", "--entrypoint", "curl",
                                   self.image, "-s", "-m", "5", "-w", "\n%{http_code}", *options, url],
                                  capture_output=True, text=True, timeout=60)
        if answered.returncode:
            return None
        body, status = answered.stdout.rsplit("\n", 1)
        return int(status), body

    def test_it_starts_on_an_empty_database_and_again_on_the_store_it_made(self):
        created = "the store is created under a fresh epoch"
        hello = "http://roadmap:8086/roadmap/v1/sync/hello"

        self.compose("up", "-d", "--wait", "roadmap")
        first = self.messages()
        status, body = self.ask("default", hello, "-H", "Sync-Schema: 1")
        self.compose("up", "-d", "--no-deps", "--force-recreate", "--wait", "roadmap")
        second = self.messages()
        status_again, body_again = self.ask("default", hello, "-H", "Sync-Schema: 1")

        self.assertEqual((first.count(created), second.count(created), second.count("the service serves")), (1, 0, 1))
        self.assertEqual((status, json.loads(body)["epoch"]), (status_again, json.loads(body_again)["epoch"]))

    def test_its_internal_listener_answers_on_internal_doors_alone_and_its_container_holds_nothing_it_does_not_need(self):
        self.compose("up", "-d", "--wait", "roadmap")
        container = self.compose("ps", "-q", "roadmap").stdout.strip()
        described = json.loads(subprocess.run(["docker", "inspect", container], capture_output=True, text=True, timeout=60,
                                              check=True).stdout)[0]
        address = {name.removeprefix(self.name + "_"): network["IPAddress"]
                   for name, network in described["NetworkSettings"]["Networks"].items()}

        footprint = "/internal/accounts/u-john-doe/footprint"
        bearer = ("-H", "Authorization: Bearer " + self.internal_secret)
        self.assertEqual({where: self.ask("default", f"http://{where}:8087{footprint}", *bearer)
                          for where in ("roadmap", "roadmap-internal", address["default"], address["internal-doors"])},
                         {where: None
                          for where in ("roadmap", "roadmap-internal", address["default"], address["internal-doors"])})
        self.assertEqual((self.ask("internal-doors", f"http://roadmap-internal:8087{footprint}")[0],
                          self.ask("internal-doors", f"http://roadmap-internal:8087{footprint}", *bearer)[0]), (401, 200))

        host = described["HostConfig"]
        self.assertEqual({"ports": host["PortBindings"], "root": host["ReadonlyRootfs"], "dropped": host["CapDrop"],
                          "options": host["SecurityOpt"], "memory": host["Memory"] >> 20,
                          "core": [(limit["Name"], limit["Soft"], limit["Hard"]) for limit in host["Ulimits"]],
                          "web": [(mount["Destination"], mount["RW"]) for mount in described["Mounts"]],
                          "user": described["Config"]["User"] in ("", "0", "root")},
                         {"ports": {}, "root": True, "dropped": ["ALL"], "options": ["no-new-privileges:true"],
                          "memory": 512, "core": [("core", 0, 0)], "web": [("/srv/windmill-web", False)], "user": False})


if __name__ == "__main__":
    unittest.main()
