from world import WireTest

OWNER = "owner.of.windmill.one@example.com"


class SubscriptionTest(WireTest):
    settings = {"WINDMILL_OWNER_EMAILS": f" {OWNER.upper()} , another@example.com",
                "SUBSCRIPTIONS_PURCHASABLE_STORES": "app_store"}

    def test_a_person_without_windmill_one_is_offered_it(self):
        john = self.person()

        read = self.ask("GET", "/v1/subscription", bearer=john.session)

        self.assertEqual(read.said, (200, {
            "windmillOne": False, "environment": "production", "allowlisted": True, "plan": None, "accessUntil": None,
            "governing": None, "others": [], "manage": None, "purchasable": ["app_store"],
            "offer": {"aiAllowance": {"amount": "7.00", "currency": "USD"}}}))

    def test_an_owner_holds_windmill_one_and_is_offered_nothing(self):
        session = self.ask("POST", "/v1/auth/verify", {"token": self.mailed_link(OWNER),
                                                      "sessionTransport": "bearer"}).json["session"]

        read = self.ask("GET", "/v1/subscription", bearer=session).json

        self.assertEqual((read["windmillOne"], read["purchasable"], read["offer"]), (True, [], None))
        self.assertIs(self.ask_inside("POST", "/internal/credentials/resolve", {"token": session, "audience": "app"},
                                      "journal").json["owner"], True)

    def test_a_purchase_is_claimed_signed_in_and_later_while_the_ledger_is_away(self):
        john = self.person()
        door = "/v1/subscription/app-store/claims"

        self.assertEqual(self.ask("POST", door, {"signedTransaction": "a.b.c"}).said, (401, {"error": "sign in first"}))
        self.assertEqual(self.ask("POST", door, {"signedTransaction": 7}, bearer=john.session).said,
                         (400, {"code": "invalid_transaction"}))
        self.assertEqual(self.ask("POST", door, {"signedTransaction": "a.b.c"}, bearer=john.session).said,
                         (503, {"code": "subscriptions_unavailable"}))
        self.assertEqual(self.ask("GET", "/v1/subscription").said, (401, {"error": "sign in first"}))
