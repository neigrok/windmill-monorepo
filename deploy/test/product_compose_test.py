#!/usr/bin/env python3
# A product's service as the production compose runs it, on the database its one-shot provisions, the server on its own, or
# the agents' gateway with no product behind it: `python3 product_compose_test.py <product> <image>`, or `server` or
# `agents-gateway` for the product. An image starts on an empty store, starts again on the same one, and answers its internal
# listener on internal-doors alone, a product's with its tools at /mcp. The gateway also meets its bounds. The stack is a
# compose project of its own, removed at the end. Needs Docker with compose.
import json
from pathlib import Path
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
import unittest


DEPLOY = Path(__file__).resolve().parents[1]
UNREAD_ANSWERS = Path(__file__).resolve().parent / "unread_answers.py"
# Each product's public and internal ports, what /mcp answers a caller with no bearer, its container's limit in MiB, and the
# deployed web where it serves pages from it. Journal has no tools.
PRODUCTS = {"roadmap": {"public": 8086, "internal": 8087, "mcp": 401, "memory": 768, "web": [("/srv/windmill-web", False)]},
            "gym": {"public": 8088, "internal": 8089, "mcp": 401, "memory": 512, "web": []},
            "journal": {"public": 8090, "internal": 8091, "mcp": 404, "memory": 512, "web": []}}
GATEWAY = "agents-gateway"
SERVER = "server"


# The production compose with one service of it under test, by its name there, and what the cases ask of it.
class ComposeTest(unittest.TestCase):
    maxDiff = None
    service = image = None

    def write_project(self, variables, folders):
        directory = tempfile.TemporaryDirectory(prefix=f"{self.service}-compose-test-")
        self.addCleanup(directory.cleanup)
        self.project = Path(directory.name)
        shutil.copy(DEPLOY / "docker-compose.yml", self.project)
        for name, folder in folders.items():
            shutil.copytree(folder, self.project / name)
        variables = {"POSTGRES_PASSWORD": secrets.token_hex(16), "DOMAIN_APP": "app.localhost", "DOMAIN_API": "api.localhost",
                     "ACME_EMAIL": "ops@example.invalid", self.service.upper().replace("-", "_") + "_IMAGE": self.image, **variables}
        (self.project / ".env").write_text("".join(f"{key}={value}\n" for key, value in variables.items()))

        self.name = f"{self.service}-compose-test-" + secrets.token_hex(4)
        self.addCleanup(self.compose, "down", "-v", "--remove-orphans", check=False)

    def compose(self, *arguments, check=True):
        result = subprocess.run(["docker", "compose", "-p", self.name, *arguments], cwd=self.project, capture_output=True,
                                text=True, timeout=300)
        if check:
            self.assertEqual(result.returncode, 0, result.stderr)
        return result

    # The status and body `url` answers another container on the network, or None where nothing there answers it.
    def ask(self, network, url, *options):
        answered = subprocess.run(["docker", "run", "--rm", "--network", f"{self.name}_{network}", "--entrypoint", "curl",
                                   self.image, "-s", "-m", "5", "-w", "\n%{http_code}", *options, url],
                                  capture_output=True, text=True, timeout=60)
        if answered.returncode:
            return None
        body, status = answered.stdout.rsplit("\n", 1)
        return int(status), body

    def described(self):
        container = self.compose("ps", "-q", self.service).stdout.strip()
        inspected = subprocess.run(["docker", "inspect", container], capture_output=True, text=True, timeout=60, check=True)
        return json.loads(inspected.stdout)[0]

    def assert_holds_nothing_it_does_not_need(self, described, memory, web, files, buffers):
        host = described["HostConfig"]
        self.assertEqual({"ports": host["PortBindings"], "root": host["ReadonlyRootfs"], "dropped": host["CapDrop"],
                          "options": host["SecurityOpt"], "memory": host["Memory"] >> 20,
                          "limits": sorted((limit["Name"], limit["Soft"], limit["Hard"]) for limit in host["Ulimits"]),
                          "buffers": [host["Sysctls"][f"net.ipv4.tcp_{way}mem"] for way in "rw"],
                          "web": [(mount["Destination"], mount["RW"]) for mount in described["Mounts"]],
                          "user": described["Config"]["User"] in ("", "0", "root")},
                         {"ports": {}, "root": True, "dropped": ["ALL"], "options": ["no-new-privileges:true"],
                          "memory": memory, "limits": [("core", 0, 0), ("nofile", files, files)], "buffers": buffers,
                          "web": web, "user": False})


class ProductComposeTest(ComposeTest):
    def setUp(self):
        self.expected = PRODUCTS[self.service]
        self.internal_secret = secrets.token_hex(32)
        prefix = self.service.upper()
        self.write_project(
            {"SUBSCRIPTIONS_DB_PASSWORD": secrets.token_hex(32), "AI_DB_PASSWORD": secrets.token_hex(32),
             prefix + "_DB_PASSWORD": secrets.token_hex(32), prefix + "_PLATFORM_SECRET": secrets.token_hex(32),
             prefix + "_INTERNAL_SECRET": self.internal_secret},
            # A service that serves pages starts only beside a deployed web.
            {"web": DEPLOY.parent / "services/roadmap/tests/api/web",
             **{folder: DEPLOY / folder for folder in ("subscriptions-db", "ai-db", f"{self.service}-db")}})

    def messages(self):
        lines = self.compose("logs", "--no-log-prefix", self.service).stdout.splitlines()
        return [json.loads(line).get("message") for line in lines if line.startswith("{")]

    def test_it_starts_on_an_empty_database_and_again_on_the_store_it_made(self):
        created = "the store is created under a fresh epoch"
        hello = f"http://{self.service}:{self.expected['public']}/{self.service}/v1/sync/hello"

        self.compose("up", "-d", "--wait", self.service)
        first = self.messages()
        status, body = self.ask("default", hello, "-H", "Sync-Schema: 1")
        self.compose("up", "-d", "--no-deps", "--force-recreate", "--wait", self.service)
        second = self.messages()
        status_again, body_again = self.ask("default", hello, "-H", "Sync-Schema: 1")

        self.assertEqual((first.count(created), second.count(created), second.count("the service serves")), (1, 0, 1))
        self.assertEqual((status, json.loads(body)["epoch"]), (status_again, json.loads(body_again)["epoch"]))

    def test_its_internal_listener_answers_on_internal_doors_alone_and_its_container_holds_nothing_it_does_not_need(self):
        self.compose("up", "-d", "--wait", self.service)
        described = self.described()
        address = {name.removeprefix(self.name + "_"): network["IPAddress"]
                   for name, network in described["NetworkSettings"]["Networks"].items()}

        port, revoke = self.expected["internal"], "/internal/credentials/s-john-doe/revoke"
        bearer = ("-X", "POST", "-H", "Authorization: Bearer " + self.internal_secret)
        call = ("-X", "POST", "-d", '{"jsonrpc":"2.0","id":1,"method":"tools/list"}')
        alias = self.service + "-internal"
        names = (self.service, alias, address["default"], address["internal-doors"])
        self.assertEqual({(where, path): self.ask("default", f"http://{where}:{port}{path}", *options)
                          for where in names for path, options in ((revoke, bearer), ("/mcp", call))},
                         {(where, path): None for where in names for path in (revoke, "/mcp")})
        self.assertEqual([self.ask("internal-doors", f"http://{alias}:{port}{path}", *options)[0]
                          for path, options in ((revoke, ("-X", "POST")), (revoke, bearer), ("/mcp", call))],
                         [401, 204, self.expected["mcp"]])

        self.assert_holds_nothing_it_does_not_need(described, self.expected["memory"], self.expected["web"], 8192,
                                                   ["4096 65536 65536", "4096 16384 65536"])


class ServerComposeTest(ComposeTest):
    def test_it_starts_twice_on_one_database_and_its_internal_listener_answers_on_internal_doors_alone(self):
        products = {product.upper(): secrets.token_hex(32) for product in PRODUCTS}
        # It sets no cookie for a Domain that anybody may register under, as localhost.
        self.write_project({"DOMAIN_APP": "app.example.com",
                            **{product + "_INTERNAL_SECRET": secret for product, secret in products.items()},
                            **{product + "_PLATFORM_SECRET": secrets.token_hex(32) for product in products}}, {})
        self.compose("run", "--rm", "--no-deps", "-T", SERVER, "windmill-accounts", "--check-settings")

        # Healthy is what its own health check says of it, each time.
        self.compose("up", "-d", "--wait", SERVER)
        self.compose("up", "-d", "--no-deps", "--force-recreate", "--wait", SERVER)

        self.assertEqual(self.ask("default", f"http://{SERVER}:8080/v1/me")[0], 401)
        health = f"http://{SERVER}-internal:8081/health"
        self.assertEqual((self.ask("default", health), self.ask("internal-doors", health)), (None, (200, '{"status":"serving"}')))

        # The deploy reads its settings so.
        self.compose("exec", "-T", SERVER, "sh", "-eu", "-c", "grep -Fzxq -- AI_INSTALLATIONS_ENABLED=false /proc/1/environ")

        described = self.described()
        host = described["HostConfig"]
        self.assertEqual({"ports": host["PortBindings"], "root": host["ReadonlyRootfs"], "dropped": host["CapDrop"],
                          "options": host["SecurityOpt"], "mounts": described["Mounts"],
                          "limits": [(limit["Name"], limit["Soft"], limit["Hard"]) for limit in host["Ulimits"]],
                          "user": described["Config"]["User"]},
                         {"ports": {}, "root": True, "dropped": ["ALL"], "options": ["no-new-privileges:true"], "mounts": [],
                          "limits": [("core", 0, 0)], "user": "windmill-accounts"})


class AgentsGatewayComposeTest(ComposeTest):
    def test_it_starts_with_no_product_behind_it_and_its_container_holds_nothing_it_does_not_need(self):
        self.write_project({}, {})
        self.compose("up", "-d", "--no-deps", "--wait", GATEWAY)

        gateway = f"http://{GATEWAY}:8092"
        self.assertEqual(self.ask("default", gateway + "/health"), (200, '{"status":"ready"}'))
        status, metadata = self.ask("default", gateway + "/.well-known/oauth-protected-resource/mcp")
        self.assertEqual((status, json.loads(metadata)["resource"]), (200, "https://app.localhost/mcp"))
        self.assertEqual(self.ask("default", gateway + "/mcp", "-X", "POST")[0], 401)

        described = self.described()
        self.assertEqual({name.removeprefix(self.name + "_") for name in described["NetworkSettings"]["Networks"]},
                         {"default", "internal-doors"})
        self.assert_holds_nothing_it_does_not_need(described, 256, [], 4096, ["4096 32768 32768", "4096 16384 32768"])

    # Its bounds met at once (services/agents-gateway/ARCHITECTURE.md, "Bounds"). A peak has the kernel's buffers in it, and is
    # the highest since the container started. The short round's bound holds the relay to its own buffer: 156 MiB at most
    # with it, 177 at least without, on 4 processors and on 11.
    def test_answers_that_nobody_reads_fill_neither_its_memory_nor_the_room_of_another_agent(self):
        self.write_project({}, {})
        self.compose("up", "-d", "--no-deps", "--wait", GATEWAY)

        for length, answered, most in (("short", {"200": 800}, 165), ("long", {"200": 115, "503": 45}, 220)):
            with self.subTest(length):
                began = time.time()
                flood = subprocess.run(["docker", "run", "--rm", "--network", f"{self.name}_internal-doors", "--network-alias",
                                        "roadmap-internal", "-v", f"{UNREAD_ANSWERS}:/unread_answers.py:ro", "python:3.12-slim",
                                        "python3", "/unread_answers.py", f"{GATEWAY}:8092", "8087", length],
                                       capture_output=True, text=True, timeout=180)
                peak, *stat = self.compose("exec", "-T", GATEWAY, "cat", "/sys/fs/cgroup/memory.peak",
                                           "/sys/fs/cgroup/memory.stat").stdout.splitlines()
                # The binary's own file counts here only where no container read it before, so it is taken off.
                file = dict(line.split() for line in stat)["file"]
                peak = (int(peak) - int(file)) / 1024 ** 2
                described = self.described()
                # A container killed for its memory says `oom` and `die 137`, and starts again.
                ends = subprocess.run(["docker", "events", "--since", f"{began:.3f}", "--until", f"{time.time():.3f}", "--filter",
                                       f"container={described['Id']}", "--filter", "event=oom", "--filter", "event=die", "--format",
                                       '{{.Action}} {{index .Actor.Attributes "exitCode"}}'],
                                      capture_output=True, text=True, timeout=60, check=True).stdout.split()
                became = (f"{length} calls: the gateway's container held {peak:.0f} MiB at most since it started, and started "
                          f"again {described['RestartCount']} times {ends}")
                print(became)
                became += "\n" + self.compose("logs", "--tail", "20", GATEWAY).stdout + flood.stderr[-2000:]

                self.assertEqual((ends, flood.returncode), ([], 0), became)
                answers = json.loads(flood.stdout)
                whole = answers.pop("whole")
                print(f"an answer of 16 MB came whole in {whole:.2f} s")
                self.assertEqual(answers, {"answered": answered, "another agent": "200"}, became)
                self.assertLess(peak, most, became)
                self.assertLess(whole, 3)


if __name__ == "__main__":
    ComposeTest.service, ComposeTest.image = sys.argv.pop(1), sys.argv.pop(1)
    unittest.main(defaultTest={GATEWAY: "AgentsGatewayComposeTest", SERVER: "ServerComposeTest"}.get(ComposeTest.service,
                                                                                                    "ProductComposeTest"))
