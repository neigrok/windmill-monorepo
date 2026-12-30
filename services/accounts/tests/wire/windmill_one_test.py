import copy
import json
import re
import uuid

from world import DAY, REPOSITORY, WireTest, now

CONTRACT = REPOSITORY / "packages/api-contract/subscriptions"
CLAIMS = "/v1/subscription/app-store/claims"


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


class WindmillOneTest(WireTest):
    @staticmethod
    def settings(outside):
        return {"SUBSCRIPTIONS_PURCHASABLE_STORES": "app_store",
                "SUBSCRIPTIONS_INTERNAL_URL": outside, "SUBSCRIPTIONS_INTERNAL_TOKEN": "platform-reads-the-ledger-0123456789",
                "AI_INTERNAL_URL": outside, "AI_FUNDING_SECRET": "platform-funds-the-allowance-0123456789"}

    @classmethod
    def prepare(cls):
        cls.played = PlayedServices()
        cls.outside.play = cls.played.answer

    def subscription(self, person):
        return self.ask("GET", "/v1/subscription", bearer=person.session).json

    def grant(self, period):
        return self.sql(f"select coalesce(answer, 'none'), owed_since_ms is not null, account_id is not null "
                        f"from period_grants where period_id = '{period}'")

    def test_a_paid_month_is_shown_funded_closed_by_its_refund_and_opened_again(self):
        john = self.person()
        period = str(uuid.uuid4())
        bought = self.played.tell(john.account, "started")
        self.played.tell(john.account, "period_recorded", period)

        self.wait(lambda: self.grant(period) == "funded|f|t", "the month is funded")
        shown = self.subscription(john)
        held = bought["entitlement"]["production"]
        self.assertEqual((shown["windmillOne"], shown["environment"], shown["plan"], shown["purchasable"], shown["offer"]),
                         (True, "production", "windmill_one", [], None))
        self.assertEqual((shown["manage"], shown["governing"]["store"], shown["others"]),
                         ({"store": "app_store", "url": "https://apps.apple.com/account/subscriptions"}, "app_store", []))
        self.assertEqual(shown["governing"].keys(), held["governing"].keys())
        month = self.played.entries[-1]["period"]
        self.assertEqual(self.played.grants[period], {
            "accountId": john.account, "plan": "one", "period": {"start": month["start"], "end": month["end"]},
            "closedAt": None})
        self.assertIn("Bearer platform-funds-the-allowance-0123456789", [
            bearer for method, path, bearer, _ in self.outside.taken() if path.endswith(period)])

        refunded_at = now()
        self.played.tell(john.account, "period_refunded", period, refunded_at, holds=False)
        self.wait(lambda: self.grant(period) == "closed|f|t", "the refund closes the grant")
        self.assertEqual(self.played.grants[period]["closedAt"], refunded_at)
        self.assertEqual((self.subscription(john)["windmillOne"], self.subscription(john)["purchasable"]),
                         (False, ["app_store"]))

        self.played.tell(john.account, "period_refund_reversed", period)
        self.wait(lambda: self.grant(period) == "funded|f|t", "the grant is open again")
        self.assertIsNone(self.played.grants[period]["closedAt"])
        self.assertEqual(self.sql(
            f"select name, props->>'store', props->>'environment', props->>'offer_kind', count(*) from events "
            f"where user_id = '{john.account}' and name like 'subscription_%' group by 1, 2, 3, 4"),
            "subscription_started|app_store|production|none|1")

    def test_a_month_waits_for_the_ai_service_and_a_sandbox_one_funds_nothing(self):
        john = self.person()
        period, played_with = str(uuid.uuid4()), str(uuid.uuid4())
        self.played.is_ai_away = True
        self.addCleanup(setattr, self.played, "is_ai_away", False)
        self.played.tell(john.account, "period_recorded", played_with, environment="sandbox")
        self.played.tell(john.account, "period_recorded", period)

        self.wait(lambda: self.grant(period) == "none|t|t" and self.sql(
            f"select attempts from period_grants where period_id = '{period}'") != "0", "the first step is refused")
        self.assertEqual((self.subscription(john)["windmillOne"], self.grant(played_with)), (True, ""))

        self.played.is_ai_away = False
        self.sql(f"update period_grants set next_attempt_ms = null where period_id = '{period}'")
        self.wait(lambda: self.grant(period) == "funded|f|t", "the month is funded late")

    def test_a_claimed_purchase_is_theirs_at_once_and_each_refusal_has_its_code(self):
        john = self.person()
        self.played.claims = {
            "new.a.b": lambda account: (200, {"seq": self.played.tell(account, "bound")["seq"]}),
            "another.a.b": lambda account: (409, {"code": "bound_to_another_account"}),
            "forged.a.b": lambda account: (400, {"code": "invalid_transaction"}),
            "large.a.b": lambda account: (413, {}),
            "erased.a.b": lambda account: (409, {"code": "account_erased"}),
            "away.a.b": lambda account: (503, {"code": "store_unavailable"}),
            "odd.a.b": lambda account: (418, {}),
        }
        claim = lambda purchase: self.ask("POST", CLAIMS, {"signedTransaction": purchase}, bearer=john.session)

        refusals = {name: claim(f"{name}.a.b").said for name in ("another", "forged", "large", "erased", "away", "odd")}
        bound = claim("new.a.b")

        self.assertEqual(refusals, {
            "another": (409, {"code": "bound_to_another_account"}), "forged": (400, {"code": "invalid_transaction"}),
            "large": (400, {"code": "invalid_transaction"}), "erased": (401, {"error": "sign in first"}),
            "away": (503, {"code": "subscriptions_unavailable"}), "odd": (503, {"code": "subscriptions_unavailable"})})
        self.assertEqual((bound.status, bound.headers["Cache-Control"]), (200, "no-store"))
        self.assertEqual(bound.json, self.subscription(john))
        self.assertIs(bound.json["windmillOne"], True)

    def test_a_purchase_the_copy_does_not_show_yet_is_taken_and_nothing_is_sold_meanwhile(self):
        john = self.person()
        self.played.claims = {"new.a.b": lambda account: (200, {"seq": self.played.latest() + 5})}

        taken = self.ask("POST", CLAIMS, {"signedTransaction": "new.a.b"}, bearer=john.session)

        self.assertEqual((taken.status, taken.json["windmillOne"], taken.json["purchasable"], taken.json["offer"]),
                         (202, False, [], None))

    def test_an_erased_account_is_unbound_and_its_month_closed_and_forgotten(self):
        john = self.person()
        period = str(uuid.uuid4())
        self.played.tell(john.account, "period_recorded", period)
        self.wait(lambda: self.grant(period) == "funded|f|t", "the month is funded")

        self.sql(f"delete from users where id = '{john.account}'")

        self.wait(lambda: john.account in self.played.unbound, "the ledger is told of the erasure")
        self.wait(lambda: self.grant(period) == "", "the grant is closed and gone")
        self.assertIsNotNone(self.played.grants[period]["closedAt"])
        self.wait(lambda: self.sql("select count(*) from owed_subscription_unbinds") == "0", "nothing is owed")

    def test_a_restored_ledger_is_copied_anew_and_takes_back_what_it_does_not_say(self):
        john, jane = self.person(), self.person("jane.doe")
        self.played.tell(john.account, "started")
        self.played.tell(jane.account, "started")
        self.wait(lambda: self.subscription(john)["windmillOne"] and self.subscription(jane)["windmillOne"], "both hold it")

        self.played.entries = [entry for entry in self.played.entries if entry["accountId"] != john.account]
        self.played.epoch = str(uuid.uuid4())

        self.wait(lambda: not self.subscription(john)["windmillOne"], "what the ledger lost is lost here")
        self.assertIs(self.subscription(jane)["windmillOne"], True)
        self.assertEqual(self.sql("select epoch from subscription_feed_cursor"), self.played.epoch)
        self.assertEqual(self.sql(f"select count(*) from events where user_id = '{jane.account}' "
                                  "and name = 'subscription_started'"), "1")
