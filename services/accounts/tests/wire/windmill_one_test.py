import uuid

from played_services import PlayedServices
from world import WireTest, now

CLAIMS = "/v1/subscription/app-store/claims"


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
