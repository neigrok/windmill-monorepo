import json

from world import DAY, MINUTE, ORIGIN, WireTest, digest, now

EXPIRED_LINK = (410, {"code": "expired", "error": "That link has expired",
                      "detail": "Links work once and last 15 minutes."})
REFUSED_CODE = (410, {"code": "expired", "error": "That code didn't work",
                      "detail": "Check the digits, or send a fresh one."})


class SignInTest(WireTest):
    def test_a_mailed_link_signs_in_once_and_makes_the_account(self):
        email = self.address()
        link = self.mailed_link(email)

        signed_in = self.ask("POST", "/v1/auth/verify", {"token": link}, headers={"Origin": ORIGIN})
        again = self.ask("POST", "/v1/auth/verify", {"token": link})

        account = self.sql(f"select id from users where email = '{email}'")
        self.assertEqual(signed_in.said, (200, {"user": {"id": account, "email": email, "name": email.split("@")[0]}}))
        self.assertEqual(again.said, EXPIRED_LINK)

        [cookie] = signed_in.cookies
        token = cookie.split(";")[0].removeprefix("wm_session=")
        self.assertRegex(token, r"^[A-Za-z0-9_-]{43}$")
        self.assertEqual(sorted(part.strip().lower() for part in cookie.split(";")[1:] if part.strip()),
                         ["httponly", "max-age=7776000", "path=/", "samesite=lax"])
        self.assertEqual(self.sql(f"select user_id from sessions where token_hash = '{digest(token)}'"), account)
        self.assertEqual(self.ask("GET", "/v1/me", cookie=token).json["user"]["id"], account)

    def test_a_session_asked_for_as_a_bearer_is_told_in_the_body(self):
        signed_in = self.ask("POST", "/v1/auth/verify",
                             {"token": self.mailed_link(self.address()), "sessionTransport": "bearer"})

        self.assertEqual(sorted(signed_in.json), ["session", "user"])
        self.assertEqual(self.ask("GET", "/v1/me", bearer=signed_in.json["session"]).status, 200)

    def test_a_mailed_code_signs_in_once_in_any_case_of_its_address(self):
        email = self.address()
        code = self.mailed_code(email)
        self.assertRegex(code, r"^\d{6}$")

        signed_in = self.ask("POST", "/v1/auth/verify-code", {"email": email.upper(), "code": code})
        again = self.ask("POST", "/v1/auth/verify-code", {"email": email, "code": code})

        self.assertEqual((signed_in.status, signed_in.json["user"]["email"]), (200, email))
        self.assertEqual(again.said, REFUSED_CODE)

    def test_five_wrong_codes_spend_the_code_and_every_refusal_reads_the_same(self):
        email = self.address()
        code = self.mailed_code(email)
        wrong = f"{(int(code) + 1) % 1_000_000:06}"

        refused = [self.ask("POST", "/v1/auth/verify-code", {"email": email, "code": wrong}).said for _ in range(5)]
        late = self.ask("POST", "/v1/auth/verify-code", {"email": email, "code": code})
        unknown = self.ask("POST", "/v1/auth/verify-code", {"email": self.address("jane.doe"), "code": code})

        self.assertEqual(refused, [REFUSED_CODE] * 5)
        self.assertEqual((late.said, unknown.said), (REFUSED_CODE, REFUSED_CODE))

    def test_a_link_and_its_code_end_after_fifteen_minutes(self):
        email = self.address()
        link = self.mailed_link(email)
        lasts = int(self.sql(f"select expires_ms - created_ms from magic_links where token_hash = '{digest(link)}'"))
        self.sql(f"update magic_links set expires_ms = {now() - 1} where token_hash = '{digest(link)}'")

        self.assertEqual(lasts, 15 * MINUTE)
        self.assertEqual(self.ask("POST", "/v1/auth/verify", {"token": link}).said, EXPIRED_LINK)

    def test_an_address_gets_nine_mails_in_ten_minutes(self):
        email = self.address()

        answers = [self.ask("POST", "/v1/auth/magic-link", {"email": email}).status for _ in range(10)]
        last = self.ask("POST", "/v1/auth/magic-link", {"email": email})

        self.assertEqual(answers, [200] * 9 + [429])
        self.assertEqual(last.said, (429, {"code": "rate_limited", "error": "That's a few links in a row. Check your "
                                           "spam folder first — or try again in 10 minutes."}))

    def test_what_is_missing_is_named(self):
        unfinished = (400, {"code": "invalid_email", "error": "That address looks unfinished — check the ending."})

        self.assertEqual(self.ask("POST", "/v1/auth/magic-link", {"email": "john@localhost"}).said, unfinished)
        self.assertEqual(self.ask("POST", "/v1/auth/magic-link", {}).said, unfinished)
        self.assertEqual(self.ask("POST", "/v1/auth/verify", {}).said,
                         (400, {"code": "bad_request", "error": "Missing token"}))
        self.assertEqual(self.ask("POST", "/v1/auth/verify-code", {"email": "john.doe@example.com"}).said,
                         (400, {"code": "bad_request", "error": "Missing code"}))

    def test_what_is_not_a_public_door_is_not_found(self):
        paths = ["/v1/nothing", "/health", "/internal/credentials/resolve"]

        self.assertEqual([self.ask("GET", path).status for path in paths], [404, 404, 404])

    def test_a_credential_counts_only_when_all_that_is_sent_agrees(self):
        john = self.person()
        jane = self.person("jane.doe")

        self.assertEqual(self.ask("GET", "/v1/me", bearer=john.session, cookie=john.session).status, 200)
        self.assertEqual(self.ask("GET", "/v1/me", bearer=john.session, cookie=jane.session).said, (401, {}))
        self.assertEqual(self.ask("GET", "/v1/me", bearer="nobody").said, (401, {}))
        self.assertEqual(self.ask("GET", "/v1/me").said, (401, {}))

    def test_a_session_lasts_ninety_days_from_its_last_use(self):
        john = self.person()
        self.sql(f"update sessions set expires_ms = {now() + DAY} where token_hash = '{digest(john.session)}'")

        self.assertEqual(self.ask("GET", "/v1/me", bearer=john.session).status, 200)
        rolled = int(self.sql(f"select expires_ms from sessions where token_hash = '{digest(john.session)}'"))
        self.assertAlmostEqual(rolled, now() + 90 * DAY, delta=MINUTE)

        self.sql(f"update sessions set expires_ms = {now() - 1} where token_hash = '{digest(john.session)}'")
        self.assertEqual(self.ask("GET", "/v1/me", bearer=john.session).status, 401)

    def test_a_followed_roadmap_is_told_in_the_mail_and_copied_as_the_person_signs_in(self):
        self.addCleanup(self.outside.answers.clear)
        described, planted, followed = "/internal/signup-forks/describe", "/internal/signup-forks", "t_0123456789abcdef"
        self.outside.answers["POST", described] = (200, {"title": "Learn <to> sail", "meta": "2 steps"})
        self.outside.answers["POST", planted] = (200, {"tree": "t_the_copy"})
        email = self.address()

        mail = self.mailed(email, forkOf=followed)
        link = mail.pop("magic_link").split("token=")[1]
        signed_in = self.ask("POST", "/v1/auth/verify", {"token": link, "sessionTransport": "bearer"})

        self.assertEqual(mail, {"tree_title": "Learn to sail", "tree_meta": "2 steps"})
        account = signed_in.json["user"]["id"]
        self.assertEqual((signed_in.status, signed_in.json["forkedTree"]), (200, "t_the_copy"))
        asked = [json.loads(body) for _, path, _, body in self.outside.taken() if path == planted and account in body]
        self.assertEqual(asked, [{"source": followed, "account": account}])

    def test_a_copy_that_cannot_be_made_yet_holds_no_sign_in_up_and_is_made_later(self):
        self.addCleanup(self.outside.answers.clear)
        self.outside.answers["POST", "/internal/signup-forks/describe"] = 503
        self.outside.answers["POST", "/internal/signup-forks"] = 503
        email = self.address()

        mail = self.mailed(email, forkOf="t_0123456789abcdef")
        signed_in = self.ask("POST", "/v1/auth/verify", {"token": mail["magic_link"].split("token=")[1]})
        account = signed_in.json["user"]["id"]
        owed = f"select count(*) from owed_service_calls where kind = 'plant-signup-fork' and target like '{account}/%'"

        self.assertEqual((sorted(mail), signed_in.status, sorted(signed_in.json)), (["magic_link"], 200, ["user"]))
        self.assertEqual(self.sql(owed), "1")
        self.outside.answers["POST", "/internal/signup-forks"] = (200, {"tree": "t_the_copy"})
        self.wait(lambda: self.sql(owed) == "0", "the copy was made")
