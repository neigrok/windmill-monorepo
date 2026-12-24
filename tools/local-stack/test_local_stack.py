# The whole stack through its one origin: every program answers there, each product's service and the server reach each other
# both ways, and an agent finds every product's tools at one address. It needs the programs built (`WM_STACK_PROGRAMS` names a
# folder of all six) and a Postgres on /tmp.
import http.client
import json
import os
from pathlib import Path
import tempfile
import time
import unittest

from agent import Agent
from local_stack import PRODUCTS, ROOT, Account, LocalStack


class LocalStackTest(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix="local-stack-")
        self.addCleanup(scratch.cleanup)
        programs = ["--programs", os.environ["WM_STACK_PROGRAMS"]] if "WM_STACK_PROGRAMS" in os.environ else []
        arguments = LocalStack.arguments("wm_stack_test_", 60).parse_args([*programs, "--scratch", scratch.name])
        self.stack = LocalStack(arguments)
        self.addCleanup(self.stack.close)
        self.stack.start()

    def ask(self, method, path, value=None, headers=None):
        connection = http.client.HTTPConnection("127.0.0.1", self.stack.ports["origin"], timeout=10)
        self.addCleanup(connection.close)
        connection.request(method, path, None if value is None else json.dumps(value), {"Content-Type": "application/json", **(headers or {})})
        answer = connection.getresponse()
        return answer.status, answer.headers, answer.read()

    def test_the_origin_reaches_every_program_and_the_services_and_the_server_reach_each_other(self):
        metadata = "/.well-known/oauth-protected-resource"
        paths = ["/v1/me", "/v1/allowance", "/gallery", metadata + "/mcp", "/journal/v1/echoes", "/v1/stores/x"]
        self.assertEqual([self.ask("GET", path)[0] for path in paths], [401, 401, 200, 200, 401, 502])
        closed = ["/roadmap/mcp", "/gym/mcp", metadata + "/roadmap/mcp", metadata + "/gym/mcp"]
        self.assertEqual([self.ask("POST", path, {})[0] for path in ["/mcp", *closed]], [401, 404, 404, 404, 404])

        account = Account("john@example.com")
        self.stack.sign_in(account)
        session = {"Authorization": "Bearer " + account.token}
        greeted = []
        for product in PRODUCTS:
            registry = json.loads((ROOT / "packages/api-contract" / product / "sync" / (product + ".registry.json")).read_text())
            greeted.append(self.ask("GET", "/" + product + "/v1/sync/hello", headers={**session, "Sync-Schema": str(registry["version"])})[0])
        self.assertEqual(greeted, [200, 200, 200])

        agent = Agent(self.stack.origin, account, "Big laptop")
        agent.call("roadmap_create_tree", {"title": "Big roadmap"})
        listed = agent.call("roadmap_list_trees", {})
        self.assertEqual([tree["title"] for tree in listed["trees"]], ["Big roadmap"])
        self.assertEqual(agent.call("gym_list_routines", {})["routines"], [])

        # The key's end is owed to each service, and its row goes once each one has acknowledged it.
        _, _, keys = self.ask("GET", "/v1/mcp-keys", headers=session)
        self.assertEqual(self.ask("DELETE", "/v1/mcp-keys/" + json.loads(keys)["keys"][0]["id"], headers=session)[0], 204)
        deadline = time.monotonic() + 10
        acknowledged = "outcome=acknowledged", "outcome=done"
        while time.monotonic() < deadline:
            log = (self.stack.scratch / "server.log").read_text()
            ended = [line for line in log.splitlines() if "call=revoke" in line and any(outcome in line for outcome in acknowledged)]
            if len(ended) == len(PRODUCTS):
                break
            time.sleep(0.2)
        self.assertEqual(len(ended), len(PRODUCTS), log)
        self.assertEqual(self.stack.errors(), {})


if __name__ == "__main__":
    unittest.main()
