#!/usr/bin/env python3
# An agent that signs in for itself against the whole local stack (tools/local-stack): agents.e2e.mjs, and then the stack's
# own logs, where no session and no token of the agent's may stand. At the control listener the suite takes the account
# server away and brings it back, and ages the tokens it was given. `--web` is `vite` unless it names the folder of a built app.
# Run: npm ci --prefix tools/agents-e2e && python3 tools/agents-e2e/agents_stack.py --scratch <folder>
import http.server
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from local_stack import ROOT, Account, LocalStack, status  # noqa: E402


class Control(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        stack = self.server.stack
        act = {"/server/stop": stack.stop_server, "/server/start": stack.restart_server,
               "/tokens/shorten": stack.shorten_tokens, "/tokens/bind-to-old-address": stack.bind_tokens_to_old_address}.get(self.path)
        if act:
            act()
        self.send_response(204 if act else 404)
        self.end_headers()


class AgentsStack(LocalStack):
    # How long an access token lives once it is shortened: long enough to be used first, so a service has it in its cache.
    SHORTENED_MS = 3000

    def start_process(self, command, env, name, cwd):
        process = super().start_process(command, env, name, cwd)
        if name == "server":
            self.server, self.server_started_with = process, (command, env, name, cwd)
        return process

    def stop_server(self):
        self.halt([self.server])

    # The same server over the database it left.
    def restart_server(self):
        server = self.start_process(*self.server_started_with)
        self.wait_for(server, lambda: status(self.ports["server-internal"], "/health") == 200, 90, "the server")

    def shorten_tokens(self):
        self.sql(self.databases["server"], "UPDATE oauth_tokens SET expires_ms = "
                 "(extract(epoch from clock_timestamp()) * 1000)::bigint + " + str(self.SHORTENED_MS) + " WHERE rotated_ms IS NULL")

    # Every token as roadmap's own address had them, from the switch until agents had one.
    def bind_tokens_to_old_address(self):
        self.sql(self.databases["server"], "UPDATE oauth_tokens SET resource = '" + self.origin + "/roadmap/mcp'")

    # An agent's tokens are credentials no log may hold.
    def heard(self, method, path, headers, body, status, answer):
        super().heard(method, path, headers, body, status, answer)
        if path == "/oauth/token" and status == 200:
            tokens = json.loads(answer)
            self.credentials.update((tokens["access_token"], tokens["refresh_token"]))


def main():
    args = LocalStack.arguments("wm_stack_agents_", 300, web="vite").parse_args()
    LocalStack.stop_on_signals()
    stack = AgentsStack(args)
    account = Account("john@example.com")
    try:
        stack.start()
        stack.sign_in(account)
        account.write(stack.session_file)
        stack.serve(Control, "control")
        code = stack.run_suite(["node", "--test", "tools/agents-e2e/agents.e2e.mjs"], ROOT, {
            "WM_AGENTS_E2E_ORIGIN": stack.origin, "WM_AGENTS_E2E_SESSION": str(stack.session_file),
            "WM_AGENTS_E2E_CONTROL": "http://" + stack.address("control")})
    finally:
        stack.close()

    evidence = {**stack.exposed(), "errors": stack.errors()}
    print(json.dumps(evidence))
    if any(evidence.values()):
        raise SystemExit("the stack's evidence fails; its logs are in " + str(stack.scratch))
    raise SystemExit(code)


if __name__ == "__main__":
    main()
