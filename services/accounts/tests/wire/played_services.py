import copy
import json
import re
import uuid

from world import DAY, REPOSITORY, now

CONTRACT = REPOSITORY / "packages/api-contract/subscriptions"


# The subscriptions' ledger and the AI service's door for grants, as far as the accounts server meets them.
class PlayedServices:
    def __init__(self):
        self.epoch = str(uuid.uuid4())
        self.entries = []
        self.claims = {}
        self.grants = {}
        self.unbound = []
        self.is_ai_away = False
        self.recorded = json.loads((CONTRACT / "feed.json").read_text())["examples"][0]["body"]["entries"][2]

    def latest(self):
        return self.entries[-1]["seq"] if self.entries else 0

    # An event as the contract words it, of a month that runs now.
    def tell(self, account, kind, period=None, refunded_at=None, holds=True, environment="production"):
        start = now() - DAY
        end = start + 30 * DAY
        entry = copy.deepcopy(self.recorded)
        entry.update(seq=self.latest() + 1, type=kind, accountId=account, occurredAt=start, recordedAt=start,
                     environment=environment, subscriptionId=str(uuid.uuid5(uuid.NAMESPACE_OID, account)))
        entry["period"] = period and {**entry["period"], "id": period, "start": start, "end": end, "refundedAt": refunded_at}
        held = entry["entitlement"]["production"]
        held["governing"].update(startedAt=start, currentPeriod={"start": start, "end": end}, accessUntil=end)
        held["accessUntil"] = end
        if not holds:
            held["governing"].update(state="revoked", accessUntil=None, endedAt=start, autoRenew=False)
            held.update(plan=None, accessUntil=None)
        nothing = {"plan": None, "accessUntil": None, "governing": None, "others": []}
        shown = {"production": nothing, "sandbox": nothing, environment: held}
        entry["entitlement"] = {"accountId": account, **shown}
        self.entries.append(entry)
        return entry

    def answer(self, method, path, body):
        if path.startswith("/internal/v1/feed"):
            after, limit = (int(re.search(rf"{name}=(\d+)", path)[1]) for name in ("after", "limit"))
            page = [entry for entry in self.entries if entry["seq"] > after][:limit]
            return 200, {"epoch": self.epoch, "entries": page, "latestSeq": self.latest()}

        if path == "/internal/v1/app-store/claims":
            asked = json.loads(body)
            return self.claims[asked["signedTransaction"]](asked["accountId"])

        if method == "DELETE" and path.startswith("/internal/v1/accounts/"):
            self.unbound.append(path.rsplit("/", 1)[1])
            return 204

        if path.startswith("/internal/v1/grants/"):
            period, _, verb = path.removeprefix("/internal/v1/grants/").partition("/")
            return 503 if self.is_ai_away else (200, {"outcome": self.bring(period, verb, json.loads(body or "{}"))})

        return None

    def bring(self, period, verb, asked):
        standing = self.grants.get(period)
        if not verb:
            if standing:
                return "replay" if standing["accountId"] == asked["accountId"] else "conflict"
            self.grants[period] = {**asked, "closedAt": None}
            return "ok"
        if not standing:
            return "not_found"
        standing["closedAt"] = asked.get("closedAt")
        return "ok"
