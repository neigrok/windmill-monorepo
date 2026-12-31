import base64
import json
import os
import re
import subprocess
import tempfile
import threading
import unittest
import uuid
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import parse_qs, urlsplit

from world import ORIGIN, WireTest, digest, now

FAILED = (401, {"error": "apple sign-in could not be completed"})
GOOGLE_FAILED = (401, {"code": "google-failed", "error": "google sign-in could not be completed"})
WALKED_ON = (410, {"code": "apple-return-expired", "error": "Continue with Apple again"})
SPENT = (410, {"code": "google-nonce-expired", "error": "Continue with Google again"})


def encoded(value):
    raw = value if isinstance(value, bytes) else json.dumps(value).encode()
    return base64.urlsafe_b64encode(raw).decode().rstrip("=")


def openssl(*arguments, given=None):
    return subprocess.run(["openssl", *arguments], input=given, capture_output=True, check=True, timeout=60).stdout


# Apple's and Google's part played whole, their tokens signed as they sign them.
class ProviderExchangeTest(WireTest):
    @classmethod
    def setUpClass(cls):
        cls.keys = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.keys.cleanup)
        cls.apple_key = os.path.join(cls.keys.name, "apple.pem")
        cls.other_key = os.path.join(cls.keys.name, "other.pem")
        for key in (cls.apple_key, cls.other_key):
            openssl("genrsa", "-out", key, "2048")
        client_key = openssl("genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256").decode()
        modulus = openssl("rsa", "-in", cls.apple_key, "-noout", "-modulus").decode().strip().split("=")[1]
        published = {"kty": "RSA", "alg": "RS256", "use": "sig", "n": encoded(bytes.fromhex(modulus)), "e": "AQAB"}
        cls.apple_keys = {"keys": [{"kid": "apple-key", **published}]}
        cls.google_keys = {"keys": [{"kid": "google-key", **published}]}

        cls.settings = lambda outside: {
            "APPLE_BASE_URL": outside, "APPLE_CLIENT_ID": "test.windmill", "APPLE_NATIVE_ENABLED": "1",
            "APPLE_BROWSER_CLIENT_ID": "test.windmill.browser",
            "APPLE_TEAM_ID": "TESTTEAM01", "APPLE_KEY_ID": "TESTKEY001", "APPLE_PRIVATE_KEY": client_key.replace("\n", ""),
            "APPLE_TOKEN_SEAL_KEY": "A" * 43, "GOOGLE_BASE_URL": outside,
            "GOOGLE_KEYS_BASE_URL": outside, "GOOGLE_CLIENT_ID": "test-google-client",
            "GOOGLE_CLIENT_SECRET": "test-google-secret"}
        super().setUpClass()

    def setUp(self):
        self.outside.answers.clear()
        self.outside.answers["GET", "/auth/keys"] = (200, self.apple_keys)
        self.outside.answers["GET", "/oauth2/v3/certs"] = (200, self.google_keys)

    def token(self, email, subject, key=None, header=None, **claims):
        seconds = now() // 1000
        said = {"iss": "https://appleid.apple.com", "aud": "test.windmill", "sub": subject, "iat": seconds, "exp": seconds + 600,
                "nonce": digest("john-nonce"), "email": email, "email_verified": "true", **claims}
        return self.signed(said, header or {"alg": "RS256", "kid": "apple-key"}, key)

    def signed(self, claims, header, key=None):
        signed = encoded(header) + "." + encoded(claims)
        return signed + "." + encoded(openssl("dgst", "-sha256", "-sign", key or self.apple_key, given=signed.encode()))

    def native(self, token, bearer=None, **sent):
        return self.ask("POST", "/v1/auth/apple/native", {"identityToken": token, "nonce": "john-nonce", **sent}, bearer=bearer)

    # The browser goes to Apple's page for an app that keeps the verifier.
    def walk(self, verifier):
        gone = self.ask("GET", f"/v1/auth/apple/browser/start?challenge={digest(verifier)}")
        self.assertEqual(gone.status, 302)
        page = urlsplit(gone.headers["Location"])
        self.assertEqual(page.path, "/auth/authorize")
        return {name: value for name, [value] in parse_qs(page.query).items()}

    # Apple's page posts its answer from its own site, and the browser is sent on to the app's address with what it is told.
    def answered(self, **form):
        sent_on = self.ask("POST", "/v1/auth/apple/browser/return", form=form, headers={"Origin": "https://appleid.apple.com"})
        address, _, said = sent_on.headers["Location"].partition("?")
        self.assertEqual((sent_on.status, address, sent_on.cookies), (303, ORIGIN + "/signin/apple", []))
        return {name: value for name, [value] in parse_qs(said).items()}

    def grant(self, email, subject, page, refresh_token="john-browser-token", **claims):
        said = {"aud": "test.windmill.browser", "nonce": page["nonce"], **claims}
        self.outside.answers["POST", "/auth/token"] = (
            200, {"id_token": self.token(email, subject, **said), "refresh_token": refresh_token})

    def back(self, code, verifier, bearer=None):
        return self.ask("POST", "/v1/auth/apple/browser", {"returnCode": code, "verifier": verifier}, bearer=bearer)

    def nonce(self):
        return self.ask("POST", "/v1/auth/google/nonce").json["nonce"]

    def statement(self, email, subject, nonce, key=None, **claims):
        seconds = now() // 1000
        said = {"iss": "https://accounts.google.com", "aud": "test-google-client", "sub": subject, "iat": seconds,
                "exp": seconds + 600, "nonce": nonce, "email": email, "email_verified": True, "name": "John Doe", **claims}
        return self.signed(said, {"alg": "RS256", "kid": "google-key"}, key)

    def google(self, statement, bearer=None):
        return self.ask("POST", "/v1/auth/google/native", {"identityToken": statement}, bearer=bearer)

    def test_a_person_new_to_apple_answers_once_and_is_then_let_in_until_the_door_goes(self):
        email, subject = self.address("relay").replace("example.com", "privaterelay.appleid.com"), uuid.uuid4().hex
        granted = {"id_token": self.token(email, subject), "refresh_token": "john-refresh-token"}
        self.outside.answers["POST", "/auth/token"] = (200, granted)

        waiting = self.native(self.token(email, subject), name="John Doe", authorizationCode="john-code")
        self.assertEqual((waiting.status, sorted(waiting.json), waiting.cookies), (200, ["appleTicket", "expiresAt"], []))
        self.assertEqual(self.sql(f"select count(*) from users where email = '{email}'"), "0")

        made = self.ask("POST", "/v1/auth/apple/create", {"appleTicket": waiting.json["appleTicket"]})
        self.outside.answers["POST", "/auth/token"] = (400, {"error": "invalid_grant"})
        again = self.native(self.token("john@changed.example", subject), name="Jane Doe", authorizationCode="a-code")
        nameless = self.native(self.token(email, subject, email_verified=False), authorizationCode="a-code")
        user = {"id": made.json["user"]["id"], "email": email, "name": "John Doe"}
        self.assertEqual(made.said, (200, {"user": user, "session": made.json["session"], "created": True, "privateEmail": True}))
        self.assertEqual(again.said, (200, {"user": user, "session": again.json["session"], "created": False,
                                            "privateEmail": False}))
        self.assertEqual(nameless.said, FAILED)

        kept = self.sql(f"select seal_key, refresh_token_sealed from user_identities where subject = '{subject}'")
        self.assertNotIn("john-refresh-token", kept)
        self.outside.answers["POST", "/auth/revoke"] = 503
        self.assertEqual(self.ask("DELETE", "/v1/me/sign-in-methods/apple", bearer=again.json["session"]).status, 204)
        self.assertIn(kept, self.sql("select seal_key, refresh_token_sealed from owed_apple_revokes").splitlines())

        attempts = "select coalesce(max(attempts), -1) from owed_apple_revokes"
        self.wait(lambda: self.sql(attempts) == "1", "Apple was asked and was away")
        self.outside.answers["POST", "/auth/revoke"] = 200
        self.sql("update owed_apple_revokes set next_attempt_ms = null")
        self.wait(lambda: self.sql(attempts) == "-1", "Apple forgot the token")
        revoked = [parse_qs(body) for _, path, _, body in self.outside.taken() if path == "/auth/revoke"]
        self.assertEqual([(form["token"], form["token_type_hint"], form["client_id"]) for form in revoked],
                         [(["john-refresh-token"], ["refresh_token"], ["test.windmill"])] * 2)

    def test_a_signed_in_person_gets_a_door_and_nobody_else_gets_the_same(self):
        john, jane, subject = self.person(), self.person("jane.doe"), uuid.uuid4().hex
        token = self.token(self.address("relay"), subject)

        attached = self.native(token, bearer=john.session)
        taken = self.native(token, bearer=jane.session)
        opened = self.native(token)

        self.assertEqual((attached.status, attached.json["attached"], attached.json["user"]["id"]), (200, True, john.account))
        self.assertEqual(taken.said, (409, {"code": "identity-taken", "error": "that Apple ID already opens another account"}))
        self.assertEqual((opened.json["user"]["id"], opened.json["created"]), (john.account, False))

    def test_a_token_apple_did_not_sign_for_this_sign_in_opens_nothing(self):
        john, subject = self.person(), uuid.uuid4().hex
        self.assertEqual(self.native(self.token(john.email, subject)).status, 200)

        whole = self.token(john.email, subject)
        header, claims, signature = whole.split(".")
        stranger = encoded({**json.loads(base64.urlsafe_b64decode(claims + "==")), "sub": "a-stranger"})
        past = now() // 1000 - 700
        refused = {
            "another key": self.token(john.email, subject, key=self.other_key),
            "an unknown key": self.token(john.email, subject, header={"alg": "RS256", "kid": "another-key"}),
            "no signature": encoded({"alg": "none", "kid": "apple-key"}) + "." + claims + ".",
            "changed claims": ".".join((header, stranger, signature)),
            "another app": self.token(john.email, subject, aud="another.app"),
            "another issuer": self.token(john.email, subject, iss="https://example.com"),
            "another sign-in": self.token(john.email, subject, nonce="another-nonce"),
            "ended": self.token(john.email, subject, iat=past, exp=past + 600),
            "not begun": self.token(john.email, subject, nbf=now() // 1000 + 300),
            "an unproven address": self.token(john.email, uuid.uuid4().hex, email_verified=False),
            "no token": "a token",
        }

        said = {why: self.native(token).said for why, token in refused.items()}
        self.outside.answers["GET", "/auth/keys"] = 503
        said["no keys"] = self.native(whole).said

        self.assertEqual(said, {why: FAILED for why in said})

    def test_a_person_waits_for_apples_two_answers_at_once(self):
        john, subject = self.person(), uuid.uuid4().hex
        both_asked = threading.Barrier(2, timeout=2)
        def once_both_are_asked(answer):
            def told():
                both_asked.wait()
                return answer
            return told
        granted = {"id_token": self.token(john.email, subject), "refresh_token": "john-refresh-token"}
        self.outside.answers["GET", "/auth/keys"] = once_both_are_asked((200, self.apple_keys))
        self.outside.answers["POST", "/auth/token"] = once_both_are_asked((200, granted))

        opened = self.native(self.token(john.email, subject), authorizationCode="a-code")

        self.assertEqual((opened.status, opened.json["user"]["id"]), (200, john.account))
        self.assertEqual(self.sql(f"select refresh_token_sealed is not null from user_identities where subject = '{subject}'"), "t")

    def test_a_code_is_redeemed_under_the_services_own_key(self):
        john, subject = self.person(), uuid.uuid4().hex
        self.outside.answers["POST", "/auth/token"] = (200, {"id_token": self.token(john.email, subject)})

        opened = self.ask("POST", "/v1/auth/apple", {"authorizationCode": "john code+"})
        self.outside.answers["POST", "/auth/token"] = (400, {"error": "invalid_grant"})
        refused = self.ask("POST", "/v1/auth/apple", {"authorizationCode": "john code+"})

        self.assertEqual((opened.status, opened.json["user"]["id"]), (200, john.account))
        self.assertEqual(refused.said, FAILED)
        [form] = [parse_qs(body) for _, path, _, body in self.outside.taken() if path == "/auth/token" and "john+code" in body][:1]
        secret = form.pop("client_secret")[0].split(".")
        self.assertEqual(form, {"grant_type": ["authorization_code"], "code": ["john code+"], "client_id": ["test.windmill"]})
        header, claims = (json.loads(base64.urlsafe_b64decode(part + "==")) for part in secret[:2])
        self.assertEqual(header, {"alg": "ES256", "kid": "TESTKEY001"})
        self.assertEqual((claims["iss"], claims["sub"], claims["aud"], claims["exp"] - claims["iat"]),
                         ("TESTTEAM01", "test.windmill", "https://appleid.apple.com", 3600))

    def test_an_account_begun_on_the_iphone_opens_by_a_walk_to_apples_page_and_both_tokens_are_revoked(self):
        john, subject = self.person(), uuid.uuid4().hex
        self.outside.answers["POST", "/auth/token"] = (
            200, {"id_token": self.token(john.email, subject), "refresh_token": "john-phone-token"})
        self.assertEqual(self.native(self.token(john.email, subject), authorizationCode="a-code").status, 200)

        page = self.walk("john-verifier")
        state, nonce = page.pop("state"), page.pop("nonce")
        answer_address = f"http://127.0.0.1:{self.port}/v1/auth/apple/browser/return"
        self.assertEqual(page, {"response_type": "code", "response_mode": "form_post", "client_id": "test.windmill.browser",
                                "redirect_uri": answer_address, "scope": "name email"})
        self.grant(john.email, subject, {"nonce": nonce})
        said = self.answered(state=state, code="john page code")
        self.assertEqual((sorted(said), len(said["code"])), (["code"], 43))
        [form] = [parse_qs(body) for _, _, _, body in self.outside.taken() if "john+page+code" in body]
        self.assertEqual((form["client_id"], form["redirect_uri"]), (["test.windmill.browser"], [answer_address]))

        self.assertEqual(self.back(said["code"], "another-verifier").said, WALKED_ON)
        with ThreadPoolExecutor(5) as pool:
            answers = list(pool.map(lambda _: self.back(said["code"], "john-verifier"), range(5)))
        [opened] = [answer for answer in answers if answer.status == 200]
        self.assertEqual([answer.said for answer in answers if answer.status != 200], [WALKED_ON] * 4)
        self.assertEqual((opened.json["user"]["id"], opened.json["created"]), (john.account, False))

        self.outside.answers["POST", "/auth/revoke"] = 200
        before = len(self.outside.taken())
        self.assertEqual(self.ask("DELETE", "/v1/me/sign-in-methods/apple", bearer=opened.json["session"]).status, 204)
        revoked = lambda: sorted((form["client_id"][0], form["token"][0]) for form in (
            parse_qs(body) for _, path, _, body in self.outside.taken()[before:] if path == "/auth/revoke"))
        self.wait(lambda: len(revoked()) == 2, "Apple forgot both tokens")
        self.assertEqual(revoked(), [("test.windmill", "john-phone-token"), ("test.windmill.browser", "john-browser-token")])

    def test_a_walk_brings_a_new_person_a_ticket_and_a_signed_in_one_a_door(self):
        email, subject, verifier = self.address("walker"), uuid.uuid4().hex, "jane-verifier"
        page = self.walk(verifier)
        self.grant(email, subject, page)
        named = json.dumps({"name": {"firstName": "Jane", "lastName": "Doe"}, "email": email})
        said = self.answered(state=page["state"], code="a-code", user=named)
        kept = self.sql(f"select concat_ws(' ', state_hash, verifier_hash, nonce_hash, return_hash, refresh_token_sealed) "
                        f"from apple_walks where subject = '{subject}'")
        for secret in (page["state"], page["nonce"], verifier, said["code"], "john-browser-token"):
            self.assertNotIn(secret, kept)

        waiting = self.back(said["code"], verifier)
        self.assertEqual((waiting.status, sorted(waiting.json), waiting.cookies), (200, ["appleTicket", "expiresAt"], []))
        made = self.ask("POST", "/v1/auth/apple/create", {"appleTicket": waiting.json["appleTicket"]})
        self.assertEqual((made.json["user"]["email"], made.json["user"]["name"], made.json["created"]), (email, "Jane Doe", True))
        self.assertEqual(self.sql(f"select browser_refresh_token_sealed is not null, refresh_token_sealed is null "
                                  f"from user_identities where subject = '{subject}'"), "t|t")

        john, jane, other = self.person(), self.person("jane.doe"), uuid.uuid4().hex
        def brought(bearer):
            page = self.walk(verifier)
            self.grant(self.address("other"), other, page)
            return self.back(self.answered(state=page["state"], code="a-code")["code"], verifier, bearer=bearer)
        attached, taken = brought(john.session), brought(jane.session)
        self.assertEqual((attached.json["attached"], attached.json["user"]["id"]), (True, john.account))
        self.assertEqual((taken.status, taken.json["code"]), (409, "identity-taken"))

    def test_an_ended_session_takes_nothing_of_a_walk(self):
        john, subject = self.person(), uuid.uuid4().hex
        page = self.walk("john-verifier")
        self.grant(john.email, subject, page)
        code = self.answered(state=page["state"], code="a-code")["code"]
        self.ask("POST", "/v1/auth/logout", bearer=john.session)

        ended = self.back(code, "john-verifier", bearer=john.session)
        self.assertEqual((ended.status, ended.json["code"]), (401, "unauthenticated"))
        self.assertEqual(self.back(code, "john-verifier").json["user"]["id"], john.account)

    def test_a_walk_that_proves_nobody_ends_with_a_word_and_hears_no_second_answer(self):
        john, subject = self.person(), uuid.uuid4().hex

        def ended(answer={"code": "a-code"}, **claims):
            page = self.walk("john-verifier")
            self.grant(john.email, subject, page, **claims)
            return self.answered(state=page["state"], **answer), self.answered(state=page["state"], code="a-code")
        past = now() // 1000 - 700
        said = {
            "cancelled": ended({"error": "user_cancelled_authorize"}),
            "another walk": ended(nonce="another-nonce"),
            "the iPhone's identifier": ended(aud="test.windmill"),
            "another issuer": ended(iss="https://example.com"),
            "ended": ended(iat=past, exp=past + 600),
            "an unproven address": ended(email_verified=False),
        }
        expired = {"error": "expired"}
        self.assertEqual(said, {why: ({"error": "cancelled" if why == "cancelled" else "failed"}, expired) for why in said})
        self.assertEqual(self.answered(state="never-ours", code="a-code"), expired)

        page = self.walk("john-verifier")
        self.grant(john.email, subject, page)
        code = self.answered(state=page["state"], code="a-code")["code"]
        self.sql("update apple_walks set expires_ms = 1")
        self.assertEqual(self.back(code, "john-verifier").said, WALKED_ON)
        self.assertEqual([self.ask("GET", "/v1/auth/apple/browser/start" + query).said for query in ("", "?challenge=abc")],
                         [(400, {"error": "missing or invalid challenge"})] * 2)
        self.assertEqual(self.sql(f"select count(*) from user_identities where subject = '{subject}'"), "0")

    def test_google_brings_a_person_back_signed_in(self):
        email, subject = self.address(), uuid.uuid4().hex
        claims = {"iss": "https://accounts.google.com", "aud": "test-google-client", "sub": subject, "email": email,
                  "email_verified": True, "name": "John Doe"}

        def returned(**changed):
            token = ".".join((encoded({"alg": "RS256"}), encoded({**claims, **changed}), encoded(b"unread")))
            self.outside.answers["POST", "/token"] = (200, {"id_token": token})
            state = re.match("wm_oauth_state=([^;]+);", self.ask("GET", "/v1/auth/google/start").cookies[0])[1]
            return self.ask("GET", f"/v1/auth/google/callback?code=a-code&state={state}",
                            headers={"Cookie": f"wm_oauth_state={state}"})

        first, second, foreign = returned(), returned(email="john@changed.example", name="Jane Doe"), returned(aud="another")

        self.assertEqual([answer.headers["Location"] for answer in (first, second, foreign)],
                         [ORIGIN + "/#/", ORIGIN + "/#/", ORIGIN + "/?signin=google_failed"])
        sessions = [[cookie.split("=")[1].split(";")[0] for cookie in answer.cookies if cookie.startswith("wm_session=")]
                    for answer in (first, second, foreign)]
        account = self.sql(f"select id from users where email = '{email}'")
        self.assertEqual([self.ask("GET", "/v1/me", bearer=session).json["user"] for [session] in sessions[:2]],
                         [{"id": account, "email": email, "name": "John Doe"}] * 2)
        self.assertEqual(sessions[2], [])

    def test_a_phone_signs_in_with_google_once_for_each_nonce_until_the_door_goes(self):
        email, subject = self.address(), uuid.uuid4().hex
        minted = self.ask("POST", "/v1/auth/google/nonce")
        statement = self.statement(email, subject, minted.json["nonce"])

        with ThreadPoolExecutor(5) as pool:
            answers = list(pool.map(lambda _: self.google(statement), range(5)))
        [made] = [answer for answer in answers if answer.status == 200]
        again = self.google(self.statement("john@changed.example", subject, self.nonce(), name="Jane Doe"))

        self.assertEqual((minted.status, sorted(minted.json), len(minted.json["nonce"])), (201, ["expiresAt", "nonce"], 43))
        self.assertAlmostEqual(minted.json["expiresAt"], now() + 15 * 60_000, delta=30_000)
        user = {"id": made.json["user"]["id"], "email": email, "name": "John Doe"}
        self.assertEqual(made.said, (200, {"user": user, "session": made.json["session"], "created": True, "privateEmail": False}))
        self.assertEqual([answer.said for answer in answers if answer.status != 200], [SPENT] * 4)
        self.assertEqual(again.said, (200, {"user": user, "session": again.json["session"], "created": False,
                                            "privateEmail": False}))

        removed = [self.ask("DELETE", "/v1/me/sign-in-methods/google", bearer=again.json["session"]) for _ in range(2)]
        self.assertEqual([removed[0].status, removed[1].said], [204, (404, {"error": "no Google sign-in method"})])
        self.assertEqual(self.sql(f"select count(*) from user_identities where subject = '{subject}'"), "0")

    def test_a_signed_in_person_gets_googles_door_and_nobody_else_gets_the_same(self):
        john, jane, subject = self.person(), self.person("jane.doe"), uuid.uuid4().hex
        brought = lambda bearer: self.google(self.statement(self.address("other"), subject, self.nonce()), bearer=bearer)

        attached, taken, opened = brought(john.session), brought(jane.session), brought(None)

        self.assertEqual((attached.status, attached.json["attached"], attached.json["user"]["id"]), (200, True, john.account))
        self.assertEqual(taken.said, (409, {"code": "identity-taken",
                                            "error": "that Google account already opens another account"}))
        self.assertEqual((opened.json["user"]["id"], opened.json["created"]), (john.account, False))

    def test_an_ended_session_that_asks_for_googles_door_makes_no_account_and_takes_no_nonce(self):
        john, email, subject = self.person(), self.address("other"), uuid.uuid4().hex
        statement = self.statement(email, subject, self.nonce())
        self.ask("POST", "/v1/auth/logout", bearer=john.session)

        ended = self.google(statement, bearer=john.session)
        self.assertEqual((ended.status, ended.json["code"]), (401, "unauthenticated"))
        self.assertEqual(self.sql(f"select count(*) from users where email = '{email}'"), "0")
        self.assertEqual(self.google(statement).json["created"], True)

    def test_a_statement_that_proves_nobody_takes_no_nonce(self):
        email, subject, nonce, past = self.address(), uuid.uuid4().hex, self.nonce(), now() // 1000 - 700
        whole = self.statement(email, subject, nonce)
        refused = {
            "another key": self.statement(email, subject, nonce, key=self.other_key),
            "another app": self.statement(email, subject, nonce, aud="another-client"),
            "another issuer": self.statement(email, subject, nonce, iss="https://appleid.apple.com"),
            "ended": self.statement(email, subject, nonce, iat=past, exp=past + 600),
            "an unproven address": self.statement(email, subject, nonce, email_verified=False),
            "no nonce": self.statement(email, subject, None),
            "no statement": "a statement",
        }

        said = {why: self.google(statement).said for why, statement in refused.items()}
        self.outside.answers["GET", "/oauth2/v3/certs"] = 503
        said["no keys"] = self.google(whole).said
        self.outside.answers["GET", "/oauth2/v3/certs"] = (200, self.google_keys)

        self.assertEqual(said, {why: GOOGLE_FAILED for why in said})
        self.assertEqual(self.google(self.statement(email, subject, "never-ours")).said, SPENT)
        self.assertEqual(self.google(whole).status, 200)

        late = self.nonce()
        self.sql(f"update challenges set expires_ms = 1 where challenge_hash = '{digest(late)}'")
        self.assertEqual(self.google(self.statement(email, subject, late)).said, SPENT)
