import base64
import hashlib
import json
import os
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor

from world import WireTest, digest, now

CERTIFICATE = bytes(range(32))
CHALLENGE, ENTER, KEEP = "/v1/auth/restore/challenge", "/v1/auth/restore", "/v1/me/restore-key"
REFUSED = (401, {"code": "restore-key-refused", "error": "that key opens no account"})
SPENT = (410, {"code": "restore-challenge-expired", "error": "that challenge is used or its time is over"})
UNFIT = (400, {"code": "restore-key-unfit", "error": "that is no key of this app and this session"})


def encoded(raw):
    return base64.urlsafe_b64encode(raw).decode().rstrip("=")


def openssl(*arguments, given=None):
    return subprocess.run(["openssl", *arguments], input=given, capture_output=True, check=True, timeout=60).stdout


# A key as a phone's Google services make it for our app, and their answers in WebAuthn's words.
class Key:
    def __init__(self, folder, certificate=CERTIFICATE, domain="windmill.works"):
        self.id = os.urandom(32)
        self.origin = "android:apk-key-hash:" + encoded(certificate)
        self.domain = hashlib.sha256(domain.encode()).digest()
        self.file = os.path.join(folder, self.id.hex())
        openssl("genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256", "-out", self.file)
        self.point = openssl("pkey", "-in", self.file, "-pubout", "-outform", "DER")[-64:]

    def client(self, kind, challenge):
        named = {"androidPackageName": "works.windmill.app"} if kind == "webauthn.create" else {}
        return json.dumps({"type": kind, "challenge": challenge, "origin": self.origin, **named}).encode()

    def answer(self, client, **parts):
        response = {"clientDataJSON": client, **parts}
        return {"answer": {"id": encoded(self.id), "rawId": encoded(self.id), "type": "public-key",
                           "response": {name: encoded(part) for name, part in response.items()}}}

    @property
    def made(self):
        authenticator = (self.domain + b"\x49" + bytes(4) + bytes(16) + b"\x00\x20" + self.id + b"\xa5\x01\x02\x03\x26\x20\x01"
                         + b"\x21\x58\x20" + self.point[:32] + b"\x22\x58\x20" + self.point[32:])
        attestation = (b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x58" + bytes([len(authenticator)]) + authenticator)
        return self.answer(self.client("webauthn.create", "the-phones-own"), attestationObject=attestation)

    def signed(self, challenge, by=None):
        client = self.client("webauthn.get", challenge)
        authenticator = self.domain + b"\x09" + bytes(4)
        signature = openssl("dgst", "-sha256", "-sign", (by or self).file,
                            given=authenticator + hashlib.sha256(client).digest())
        return self.answer(client, authenticatorData=authenticator, signature=signature)


class RestoreKeyTest(WireTest):
    settings = {
        "ANDROID_APP_CERTIFICATES": ":".join(f"{byte:02X}" for byte in CERTIFICATE),
        "GOOGLE_CLIENT_ID": "test-google-client", "GOOGLE_CLIENT_SECRET": "test-google-secret",
    }

    @classmethod
    def setUpClass(cls):
        folder = tempfile.TemporaryDirectory()
        cls.addClassCleanup(folder.cleanup)
        cls.folder = folder.name
        super().setUpClass()

    def challenge(self):
        return self.ask("POST", CHALLENGE).json["challenge"]

    def enter(self, key, challenge=None, **asked):
        return self.ask("POST", ENTER, key.signed(challenge or self.challenge(), **asked))

    def kept(self, session, **made):
        key = Key(self.folder, **made)
        self.assertEqual(self.ask("PUT", KEEP, key.made, bearer=session).said, (204, None))
        return key

    def test_a_key_lets_its_person_in_on_the_next_phone_once_for_each_challenge(self):
        john = self.person()
        key = self.kept(john.session)
        minted = self.ask("POST", CHALLENGE)
        signed = key.signed(minted.json["challenge"])

        with ThreadPoolExecutor(5) as pool:
            answers = list(pool.map(lambda _: self.ask("POST", ENTER, signed), range(5)))
        [entered] = [answer for answer in answers if answer.status == 200]
        session = entered.json["session"]

        self.assertEqual((minted.status, sorted(minted.json), len(minted.json["challenge"])),
                         (201, ["challenge", "expiresAt"], 43))
        self.assertAlmostEqual(minted.json["expiresAt"], now() + 15 * 60_000, delta=30_000)
        self.assertEqual(entered.json, {"user": {"id": john.account, "email": john.email, "name": john.email.split("@")[0]},
                                        "session": session})
        self.assertEqual([answer.said for answer in answers if answer.status != 200], [SPENT] * 4)
        self.assertEqual([self.ask("GET", "/v1/me", bearer=held).status for held in (session, john.session)], [200, 200])

        # Each phone has a key of its own from then on, and signing out on the one ends the one's alone.
        next_key = self.kept(session)
        self.ask("POST", "/v1/auth/logout", bearer=john.session)
        self.assertEqual([self.enter(key).said, self.enter(next_key).status], [REFUSED, 200])

    def test_every_key_that_opens_nothing_is_refused_alike_and_takes_no_challenge(self):
        john, jane, jim = self.person(), self.person("jane.doe"), self.person("jim.doe")
        replaced, good = self.kept(john.session), self.kept(john.session)
        signed_out = self.kept(jane.session)
        self.ask("DELETE", f"/v1/sessions/{self.sessions(jane)[0]}", bearer=jane.session)
        closed = self.kept(jim.session)
        self.assertEqual(self.ask("DELETE", "/v1/me", {"account": jim.account}, bearer=jim.session).status, 200)
        challenge = self.challenge()

        said = {
            "unknown": self.enter(Key(self.folder), challenge).said,
            "replaced": self.enter(replaced, challenge).said,
            "signed out": self.enter(signed_out, challenge).said,
            "closed": self.enter(closed, challenge).said,
            "signed by another": self.enter(good, challenge, by=replaced).said,
            "no answer": self.ask("POST", ENTER, {"answer": "a key"}).said,
        }

        self.assertEqual(said, {why: REFUSED for why in said})
        self.assertEqual(self.sql(f"select deleted_at is not null from users where id = '{jim.account}'"), "t")
        self.assertEqual(self.enter(good, challenge).status, 200)

    def test_a_challenge_that_is_late_or_was_given_for_google_opens_nothing(self):
        key = self.kept(self.person().session)
        late, googles = self.challenge(), self.ask("POST", "/v1/auth/google/nonce").json["nonce"]
        self.sql(f"update challenges set expires_ms = 1 where challenge_hash = '{digest(late)}'")

        said = [self.enter(key, challenge).said for challenge in (late, googles, "never-ours")]

        self.assertEqual(said, [SPENT] * 3)

    def test_a_session_keeps_no_key_of_another_app_domain_or_session(self):
        john, jane = self.person(), self.person("jane.doe")
        janes = self.kept(jane.session)

        said = [self.ask("PUT", KEEP, key.made, bearer=john.session).said for key in (
            Key(self.folder, certificate=bytes(32)), Key(self.folder, domain="example.com"), janes)]
        again = self.ask("PUT", KEEP, janes.made, bearer=jane.session)
        nobody = self.ask("PUT", KEEP, Key(self.folder).made)

        self.assertEqual(said, [UNFIT] * 3)
        self.assertEqual((again.status, nobody.said), (204, (401, {"error": "sign in to keep a restore key"})))
        self.assertEqual(self.enter(janes).json["user"]["id"], jane.account)

    def test_one_address_tries_ten_times_in_a_row_over_both_open_doors(self):
        ask = lambda address, path: self.ask("POST", path, {}, headers={"CF-Connecting-IP": address}).status

        tried = [ask("192.0.2.10", path) for path in [CHALLENGE, ENTER] * 5 + [CHALLENGE, ENTER]]

        self.assertEqual(tried, [201, 401] * 5 + [429, 429])
        self.assertEqual(ask("192.0.2.20", CHALLENGE), 201)

    def sessions(self, person):
        return [session["id"] for session in self.ask("GET", "/v1/sessions", bearer=person.session).json["sessions"]]


class NoRestoreKeysTest(WireTest):
    def test_the_doors_answer_404_while_no_certificate_of_the_app_is_set(self):
        john = self.person()

        said = [self.ask("POST", CHALLENGE).said, self.ask("POST", ENTER, {}).said,
                self.ask("PUT", KEEP, {}, bearer=john.session).said]

        self.assertEqual(said, [(404, {"error": "sign-in by a restore key is not configured"})] * 3)
