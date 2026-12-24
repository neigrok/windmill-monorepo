#!/usr/bin/env python3
# The iPhone's gym suites on the local stack (tools/local-stack): GymIntegrationFlowTests, each of whose cases runs as an
# account of its own, and WorkoutActivityFlowTests, which only reports to the origin. What a case finds on its account was made
# as a person makes it: the open workout, the past one and the two proposals by an agent over gym's MCP, a sign-in link by the
# server's mail. Each account's file holds the agent's key too, by which its case reads back what the server holds.
import json
from pathlib import Path
import secrets
import sys
import time
import urllib.request

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from local_stack import Account, LocalStack, private_json  # noqa: E402

# The accounts by the case each is for; `signed` is the routine's, trained, noted and edited from a log that starts empty.
CASES = ("signed", "adopt", "conflict", "proposal", "removal", "loads")
# What the loads case trains: nothing on the bar, a quarter of a kilo, and the most a set may hold.
LOADS = (0, 62.25, 2000)
MINUTE, HOUR, DAY = 60_000, 3_600_000, 86_400_000


def post(address, body, headers):
    request = urllib.request.Request(address, json.dumps(body).encode(), {"Content-Type": "application/json", **headers})
    with urllib.request.urlopen(request, timeout=20) as answer:
        return answer.headers, json.load(answer)


# An agent connected to gym by a key its account made. The key's name is the agent's, as the phone names it.
class Agent:
    def __init__(self, origin, account, name):
        self.address = origin + "/gym/mcp"
        self.name = name

        _, minted = post(origin + "/v1/mcp-keys", {"name": name}, {"Authorization": "Bearer " + account.token})
        self.key = minted["token"]
        self.headers = {"Authorization": "Bearer " + self.key}

        opened, _ = post(self.address, {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": name, "version": "1"}}}, self.headers)
        self.headers["Mcp-Session-Id"] = opened["Mcp-Session-Id"]

    # What the tool answers; one that refuses ends the run.
    def call(self, tool, arguments):
        _, answer = post(self.address, {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": tool, "arguments": arguments}},
                         self.headers)
        if answer["result"]["isError"]:
            raise SystemExit(tool + " was refused: " + answer["result"]["content"][0]["text"])
        return answer["result"]["structuredContent"]


# A workout begun a minute ago with one set in it, which stays open while a phone signed out trains one of its own.
def start_workout(agent, now):
    workout, lifted, started = "ses_" + secrets.token_hex(8), "set_" + secrets.token_hex(8), now - MINUTE
    agent.call("gym_start_session", {"id": workout, "startedAt": started})
    agent.call("gym_log_set", {"sessionId": workout, "id": lifted, "exerciseId": "barbell-row", "weightKg": 35, "reps": 11,
                               "completedAt": started + 1000})
    return {"openSession": workout, "openSet": lifted, "openStartedAt": str(started), "openCompletedAt": str(started + 1000)}


# A routine, and a change to its first movement's load that waits for the phone's Apply.
def propose_change(agent):
    routine, proposal, proposed_load = "rt_" + secrets.token_hex(8), "prop_" + secrets.token_hex(8), 62.5
    row = {"exerciseId": "barbell-row", "sets": [{"reps": 8, "weightKg": 50}] * 3}
    agent.call("gym_create_routine", {"id": routine, "name": "Push A", "position": 0, "entries": [
        {"exerciseId": "bench-press", "sets": [{"reps": 5, "weightKg": 60}] * 3}, row]})
    agent.call("gym_propose_routine_change", {"id": proposal, "routineId": routine, "entries": [
        {"exerciseId": "bench-press", "sets": [{"reps": 5, "weightKg": proposed_load}] * 3}, row]})
    return {"routineId": routine, "proposalId": proposal, "proposedWeightKg": proposed_load}


# A routine trained once, a week ago, and its removal, which waits for the phone's answer.
def propose_removal(agent, now):
    routine, workout, name, started = "rt_" + secrets.token_hex(8), "ses_" + secrets.token_hex(8), "Arms", now - 7 * DAY
    agent.call("gym_create_routine", {"id": routine, "name": name, "position": 0, "entries": [
        {"exerciseId": "triceps-pushdown", "sets": [{"reps": 12, "weightKg": 30}] * 3}]})
    agent.call("gym_import_session", {"id": workout, "routineId": routine, "startedAt": started, "finishedAt": started + HOUR, "sets": [
        {"id": "set_" + secrets.token_hex(8), "exerciseId": "triceps-pushdown", "weightKg": 30, "reps": 12, "completedAt": started + 10 * MINUTE}]})
    agent.call("gym_propose_routine_removal", {"id": "prop_" + secrets.token_hex(8), "routineId": routine, "summary": "Not trained in 8 weeks."})
    return {"routineId": routine, "routineName": name, "sessionId": workout, "agent": agent.name}


# A routine of one set for each load, which the phone trains as it stands.
def plan_loads(agent):
    planned = []
    for place, load in enumerate(LOADS):
        routine = "rt_" + secrets.token_hex(8)
        agent.call("gym_create_routine", {"id": routine, "name": "Load " + str(load), "position": place, "entries": [
            {"exerciseId": "bench-press", "sets": [{"reps": 5, "weightKg": load}]}]})
        planned.append({"routineId": routine, "weightKg": load})
    return planned


class DriveStack(LocalStack):
    # The routine case asks Coach on a Windmill that has none.
    USES = ()
    # The address the adopt case asks a code for, to see a mail fail.
    UNDELIVERABLE = ("gym-mail-failure@example.com",)

    def __init__(self, args):
        super().__init__(args)
        self.minted = self.scratch / "minted"
        self.minted.mkdir(mode=0o700, exist_ok=True)

    def start(self):
        super().start()
        identities, agents = {}, {}
        for case in CASES:
            account = Account("gym-" + case + "-" + secrets.token_hex(4) + "@example.com")
            session = self.minted / (case + "-session.json")
            self.sign_in(account)
            account.write(session)

            agent = Agent(self.origin, account, "Claude")
            self.credentials.add(agent.key)

            agents[case] = agent
            identities[case] = {"account": account.id, "token": account.token, "email": account.email, "session": str(session), "key": agent.key}

        now = int(time.time() * 1000)
        for case in ("adopt", "conflict"):
            identities[case]["link"] = self.link(identities[case]["email"], now)
        identities["conflict"].update(start_workout(agents["conflict"], now))

        private_json(self.minted / "identities.json", identities)
        private_json(self.minted / "proposal.json", propose_change(agents["proposal"]))
        private_json(self.minted / "removal.json", propose_removal(agents["removal"], now))
        private_json(self.minted / "loads.json", plan_loads(agents["loads"]))

    # The link the server mails the address, good for as long as the suite may run: its own 15 minutes can pass before a late case.
    def link(self, address, now):
        post(self.origin + "/v1/auth/magic-link", {"email": address}, {})
        self.sql(self.databases["server"], "UPDATE magic_links SET expires_ms = " + str(now + self.args.suite_seconds * 1000)
                 + " WHERE email = '" + address + "'")
        return self.links.pop(address)

    def values(self):
        return {"WM_GYM_E2E_SERVER": self.origin, "WM_GYM_E2E_SENTRY": "http://ios@" + self.address("origin") + "/42",
                "WM_GYM_E2E_IDENTITIES": str(self.minted / "identities.json"), "WM_GYM_E2E_PROPOSAL": str(self.minted / "proposal.json"),
                "WM_GYM_E2E_REMOVAL": str(self.minted / "removal.json"), "WM_GYM_LOAD_CASES": str(self.minted / "loads.json")}

    def close(self):
        for file in self.minted.glob("*.json"):
            file.unlink(missing_ok=True)
        super().close()


def main():
    args = LocalStack.arguments("wm_stack_gym_drive_", 5400).parse_args()
    LocalStack.stop_on_signals()
    stack = DriveStack(args)
    code = 1
    try:
        stack.start()
        code = stack.run(stack.values())
    finally:
        stack.close()

    evidence = {**stack.exposed(), "errors": stack.errors(), "reports": stack.reports, "unreadableEnvelopes": stack.unreadable}
    (stack.scratch / "evidence.json").write_text(json.dumps(evidence, indent=1))
    print("suite exit", code, json.dumps(evidence))
    if evidence["leaks"] or evidence["logged"]:
        raise SystemExit("the stack's evidence fails: " + json.dumps(evidence))
    raise SystemExit(code)


if __name__ == "__main__":
    main()
