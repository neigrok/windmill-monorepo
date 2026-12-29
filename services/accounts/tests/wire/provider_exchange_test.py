import base64
import json
import os
import re
import subprocess
import tempfile
import unittest
import uuid
from pathlib import Path
from urllib.parse import parse_qs

from world import ORIGIN, WireTest, digest, now

FAILED = (401, {"error": "apple sign-in could not be completed"})


def encoded(value):
    raw = value if isinstance(value, bytes) else json.dumps(value).encode()
    return base64.urlsafe_b64encode(raw).decode().rstrip("=")


def openssl(*arguments, given=None):
    return subprocess.run(["openssl", *arguments], input=given, capture_output=True, check=True, timeout=60).stdout


# Apple's and Google's part played whole, their tokens signed as they sign them. The C++ server names both vendors' addresses
# itself, so it is not judged here.
@unittest.skipIf(Path(os.environ["ACCOUNTS_SERVER"]).name == "windmill_server", "the C++ server asks the real vendors")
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
        cls.apple_keys = {"keys": [{"kid": "apple-key", "kty": "RSA", "alg": "RS256", "use": "sig",
                                    "n": encoded(bytes.fromhex(modulus)), "e": "AQAB"}]}

        cls.settings = lambda outside: {
            "APPLE_BASE_URL": outside, "APPLE_CLIENT_ID": "test.windmill", "APPLE_NATIVE_ENABLED": "1",
            "APPLE_TEAM_ID": "TESTTEAM01", "APPLE_KEY_ID": "TESTKEY001", "APPLE_PRIVATE_KEY": client_key.replace("\n", ""),
            "APPLE_TOKEN_SEAL_KEY": "A" * 43, "GOOGLE_BASE_URL": outside, "GOOGLE_CLIENT_ID": "test-google-client",
            "GOOGLE_CLIENT_SECRET": "test-google-secret"}
        super().setUpClass()

    def setUp(self):
        self.outside.answers.clear()
        self.outside.answers["GET", "/auth/keys"] = (200, self.apple_keys)

    def token(self, email, subject, nonce="john-nonce", key=None, header=None, **claims):
        seconds = now() // 1000
        said = {"iss": "https://appleid.apple.com", "aud": "test.windmill", "sub": subject, "iat": seconds, "exp": seconds + 600,
                "nonce": digest(nonce), "email": email, "email_verified": "true", **claims}
        signed = encoded(header or {"alg": "RS256", "kid": "apple-key"}) + "." + encoded(said)
        return signed + "." + encoded(openssl("dgst", "-sha256", "-sign", key or self.apple_key, given=signed.encode()))

    def native(self, token, bearer=None, **sent):
        return self.ask("POST", "/v1/auth/apple/native", {"identityToken": token, "nonce": "john-nonce", **sent}, bearer=bearer)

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
        self.assertEqual(self.ask("DELETE", "/v1/me/sign-in-methods/apple", bearer=again.json["session"]).status, 204)
        self.assertIn(kept, self.sql("select seal_key, refresh_token_sealed from owed_apple_revokes").splitlines())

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
