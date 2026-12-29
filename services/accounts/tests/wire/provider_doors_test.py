import uuid
from urllib.parse import parse_qs, urlsplit

from world import MINUTE, ORIGIN, WireTest, digest, now


# Apple's and Google's own answers are not played here: the server names both vendors' addresses itself. What follows them is:
# an Apple ticket is put in the table as the door that verified Apple's token puts it.
class ProviderDoorsTest(WireTest):
    settings = {"GOOGLE_CLIENT_ID": "test-google-client", "GOOGLE_CLIENT_SECRET": "test-google-secret"}

    def ticket(self, email, subject=None, lasts=15 * MINUTE):
        ticket = "apple-ticket-" + uuid.uuid4().hex
        self.sql("insert into apple_tickets (token_hash, subject, email, relay, name, expires_ms) values "
                 f"('{digest(ticket)}', '{subject or uuid.uuid4().hex}', '{email}', false, 'John Doe', {now() + lasts})")
        return ticket

    def test_an_apple_ticket_makes_an_account_once(self):
        email = self.address()
        ticket = self.ticket(email)

        made = self.ask("POST", "/v1/auth/apple/create", {"appleTicket": ticket})
        again = self.ask("POST", "/v1/auth/apple/create", {"appleTicket": ticket})

        account = self.sql(f"select id from users where email = '{email}'")
        session = made.json["session"]
        self.assertEqual(made.said, (200, {"user": {"id": account, "email": email, "name": "John Doe"}, "session": session,
                                           "created": True, "privateEmail": False}))
        self.assertTrue(made.cookies[0].startswith(f"wm_session={session};"), made.cookies)
        self.assertEqual(again.said, (410, {
            "code": "apple-ticket-expired", "error": "Continue with Apple again",
            "detail": "Apple's sign-in lasts 15 minutes, and this one ran out. Nothing was created."}))
        self.assertEqual(self.ask("GET", "/v1/me", bearer=session).json["signInMethods"],
                         [{"kind": "email", "email": email}, {"kind": "apple", "email": email, "relay": False}])

    def test_a_mailed_code_gives_an_account_its_apple_door_and_the_door_goes_again(self):
        john = self.person()
        ticket = self.ticket(self.address("relay"))

        attached = self.ask("POST", "/v1/auth/verify-code", {"email": john.email, "code": self.mailed_code(john.email),
                                                            "appleTicket": ticket, "sessionTransport": "bearer"})

        self.assertEqual((attached.status, attached.json["user"]["id"], attached.json["appleAttached"]),
                         (200, john.account, True))
        self.assertEqual([method["kind"] for method in self.ask("GET", "/v1/me", bearer=john.session).json["signInMethods"]],
                         ["email", "apple"])

        path = "/v1/me/sign-in-methods/apple"
        self.assertEqual(self.ask("DELETE", path, bearer=john.session).said, (204, None))
        self.assertEqual(self.ask("DELETE", path, bearer=john.session).said, (404, {"error": "no Apple sign-in method"}))

    def test_an_apple_id_that_opens_another_account_is_refused(self):
        subject = uuid.uuid4().hex
        self.ask("POST", "/v1/auth/apple/create", {"appleTicket": self.ticket(self.address(), subject)})
        jane = self.person("jane.doe")

        refused = self.ask("POST", "/v1/auth/verify-code", {"email": jane.email, "code": self.mailed_code(jane.email),
                                                           "appleTicket": self.ticket(self.address("relay"), subject)})

        self.assertEqual(refused.said, (409, {"code": "identity-taken",
                                              "error": "that Apple ID already opens another account"}))
        self.assertEqual(len(self.ask("GET", "/v1/me", bearer=jane.session).json["signInMethods"]), 1)

    def test_a_code_with_a_ticket_makes_no_account_of_its_own(self):
        email = self.address()

        refused = self.ask("POST", "/v1/auth/verify-code", {"email": email, "code": self.mailed_code(email),
                                                           "appleTicket": self.ticket(self.address("relay"))})

        self.assertEqual(refused.said, (404, {"code": "no-account", "error": "No account at this email"}))
        self.assertEqual(self.sql(f"select count(*) from users where email = '{email}'"), "0")

    def test_the_apple_doors_answer_404_while_apple_is_off(self):
        self.assertEqual(self.ask("POST", "/v1/auth/apple", {"authorizationCode": "a code"}).said,
                         (404, {"error": "apple sign-in is not configured"}))
        self.assertEqual(self.ask("POST", "/v1/auth/apple/native", {"identityToken": "a token", "nonce": "a nonce"}).status,
                         404)

    def test_a_page_of_another_origin_reaches_no_apple_door(self):
        self.assertEqual(self.ask("POST", "/v1/auth/apple/create", {"appleTicket": "a ticket"},
                                  headers={"Origin": "https://example.com"}).said,
                         (403, {"code": "untrusted-origin", "error": "untrusted origin"}))

    def test_google_is_asked_with_a_state_its_answer_must_bring_back(self):
        asked = self.ask("GET", "/v1/auth/google/start")
        google = urlsplit(asked.headers["Location"])
        query = parse_qs(google.query)
        [state] = query["state"]

        self.assertEqual((google.scheme, google.netloc, google.path), ("https", "accounts.google.com", "/o/oauth2/v2/auth"))
        self.assertEqual((query["client_id"], query["redirect_uri"]),
                         (["test-google-client"], [f"http://127.0.0.1:{self.port}/v1/auth/google/callback"]))
        self.assertTrue(asked.cookies[0].startswith(f"wm_oauth_state={state};"), asked.cookies)

        foreign = self.ask("GET", "/v1/auth/google/callback?code=a-code&state=another",
                           headers={"Cookie": f"wm_oauth_state={state}"})
        self.assertEqual((foreign.status, foreign.headers["Location"]), (302, ORIGIN + "/?signin=google_failed"))
        self.assertFalse([cookie for cookie in foreign.cookies if cookie.startswith("wm_session=")])
