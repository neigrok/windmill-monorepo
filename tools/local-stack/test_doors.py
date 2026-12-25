import unittest

from doors import CADDYFILE, Doors
from local_stack import LISTENERS


class DoorsTest(unittest.TestCase):
    def test_a_path_goes_to_the_program_productions_edge_sends_it_to(self):
        doors = Doors(CADDYFILE.read_text())
        paths = ["/mcp", "/.well-known/oauth-protected-resource/mcp", "/roadmap/v1/sync/push", "/v1/trees/t_1", "/t/t_1", "/gallery",
                 "/gym/v1/sync/live", "/journal/v1/sync/pull", "/v1/calls/c1/text", "/v1/allowance", "/v1/stores/app-store/claims",
                 "/v1/me", "/V1/ME", "/oauth/token"]

        programs = [door.program for door in map(doors.find, paths)]

        self.assertEqual(programs, ["agents-gateway", "agents-gateway", "roadmap", "roadmap", "roadmap", "roadmap",
                                    "gym", "journal", "ai", "ai", "subscriptions",
                                    "server", "server", "server"])

    def test_a_path_no_door_takes_is_the_webs(self):
        doors = Doors(CADDYFILE.read_text())

        metadata = "/.well-known/oauth-protected-resource"
        taken = [path for path in ("/", "/app/journal", "/roadmap", "/gym", "/journal", "/roadmap/mcp", "/gym/mcp", metadata + "/roadmap/mcp",
                                   metadata + "/gym/mcp", "/mcp/x", "/assets/index.js", "/internal/health") if doors.find(path)]

        self.assertEqual(taken, [])

    def test_the_edge_keeps_the_servers_credentials_from_the_ai_service_alone(self):
        doors = Doors(CADDYFILE.read_text())

        removed = {door.program: door.removed for door in doors.doors if door.removed}

        self.assertEqual(removed, {"ai": {"cookie", "x-windmill-installation"}})

    def test_an_agents_call_and_its_sign_in_wait_for_a_program_that_is_being_replaced(self):
        paths = ["/mcp", "/oauth/token", "/oauth/register", "/.well-known/oauth-authorization-server", "/oauth/authorize", "/v1/me"]
        doors = Doors(CADDYFILE.read_text())

        self.assertEqual([doors.find(path).wait for path in paths], [10, 10, 10, 10, 0, 0])

    def test_every_program_of_the_edge_has_a_port_in_the_stack(self):
        doors = Doors(CADDYFILE.read_text())

        self.assertLessEqual({door.program for door in doors.doors}, set(LISTENERS))


if __name__ == "__main__":
    unittest.main()
