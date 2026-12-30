import base64
import json
import subprocess
import tempfile
import uuid

from world import MINUTE, REPOSITORY, WireTest, digest, now

VECTORS = json.loads((REPOSITORY / "packages/api-contract/ai/passes/vectors.json").read_text())
UNASKED = {"answer": "unasked", "answeredAt": None}
PHONE = {"client": "ios", "use": "coach", "version": 2}


def decoded(text):
    return base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))


class AiTest(WireTest):
    settings = {"AI_PASS_PRIVATE_SEED": VECTORS["privateSeed"], "AI_PASS_KID": VECTORS["kid"],
                "AI_PASS_ENVIRONMENT": "development", "AI_PASS_MIN_VERSIONS": '{"coach": 2}',
                "AI_INSTALLATIONS_ENABLED": "true", "AI_INSTALLATION_IP_HMAC_KEY": "k" * 40,
                "AI_INSTALLATION_ISSUES_PER_DAY": "1000", "AI_INSTALLATION_PROXY_MODE": "cloudflare"}

    # Every call comes through the edge, which alone says where a device is.
    def ask(self, method, path, body=None, headers=None, **asked):
        return super().ask(method, path, body, headers={"CF-Connecting-IP": "192.0.2.10", **(headers or {})}, **asked)

    # What a pass says, once its signature holds under the key the AI service is given.
    def claims(self, issued):
        signed, signature = issued.rsplit(".", 1)
        domain, version, kid, payload = signed.split(".")
        self.assertEqual((domain, version, kid), ("wm-pass", "v1", VECTORS["kid"]))

        with tempfile.TemporaryDirectory() as folder:
            files = {"key": bytes.fromhex("302a300506032b6570032100") + decoded(VECTORS["publicKey"]),
                     "signed": signed.encode(), "signature": decoded(signature)}
            for name, content in files.items():
                with open(f"{folder}/{name}", "wb") as file:
                    file.write(content)
            checked = subprocess.run(["openssl", "pkeyutl", "-verify", "-pubin", "-keyform", "DER", "-inkey", "key", "-rawin",
                                      "-in", "signed", "-sigfile", "signature"], cwd=folder, capture_output=True, text=True)
        self.assertEqual(checked.returncode, 0, checked.stdout + checked.stderr)
        return json.loads(decoded(payload))

    def installation(self):
        issued = self.ask("POST", "/v1/ai/installations", {})
        self.assertEqual(issued.status, 201, issued.text)
        return issued.json["credential"]

    def test_a_pass_says_who_asks_and_what_they_hold(self):
        john = self.person()

        signed = self.ask("POST", "/v1/ai/passes", PHONE, bearer=john.session)

        self.assertEqual((sorted(signed.json), signed.json["expiresIn"]), (["expiresIn", "pass"], 10 * MINUTE))
        claims = self.claims(signed.json["pass"])
        self.assertAlmostEqual(claims["iat"], now(), delta=MINUTE)
        self.assertEqual(claims, {"aud": "ai", "env": "development", "iat": claims["iat"],
                                  "exp": claims["iat"] + 10 * MINUTE, "sub": {"account": john.account}, "plan": "none",
                                  "client": "ios"})

    def test_a_pass_is_refused_by_name(self):
        john = self.person()

        def refused(body, bearer=john.session, **sent):
            answer = self.ask("POST", "/v1/ai/passes", body, bearer=bearer, **sent)
            return answer.status, answer.json["code"]

        self.assertEqual(refused({**PHONE, "version": 1}), (426, "client-update-required"))
        self.assertEqual(refused({**PHONE, "use": "another"}), (400, "invalid_request"))
        self.assertEqual(refused({**PHONE, "more": 1}), (400, "invalid_request"))
        self.assertEqual(refused(PHONE, bearer="nobody"), (401, "unauthenticated"))
        self.assertEqual(refused(PHONE, bearer=None), (401, "unauthenticated"))
        self.assertEqual(refused(PHONE, bearer=None, headers={"X-Windmill-Installation": "nobody"}),
                         (401, "invalid_installation"))

    def test_a_device_asks_signed_out_until_an_account_takes_it(self):
        credential = self.installation()
        sent = {"X-Windmill-Installation": credential}
        installation = "installation_" + digest(credential)

        current = self.ask("GET", "/v1/ai/installations/current", headers=sent)
        self.assertEqual((current.status, sorted(current.json), current.json["bound"]), (200, ["allowance", "bound"], False))
        anonymous = self.claims(self.ask("POST", "/v1/ai/passes", PHONE, headers=sent).json["pass"])
        self.assertEqual((anonymous["sub"], "plan" in anonymous), ({"installation": installation}, False))

        john = self.person()
        bound = self.ask("POST", "/v1/ai/installations/bind", {}, bearer=john.session, headers=sent)
        self.assertEqual((bound.status, bound.json["bound"]), (200, True))
        self.assertEqual(self.ask("POST", "/v1/ai/passes", PHONE, headers=sent).json["code"], "device_bound")
        signed_in = self.claims(self.ask("POST", "/v1/ai/passes", PHONE, bearer=john.session, headers=sent).json["pass"])
        self.assertEqual((signed_in["sub"], signed_in["installation"]), ({"account": john.account}, installation))

        jane = self.person("jane.doe")
        taken = self.ask("POST", "/v1/ai/installations/bind", {}, bearer=jane.session, headers=sent)
        self.assertEqual((taken.status, taken.json["code"]), (409, "installation_bound"))

    def test_the_latest_answer_about_each_feature_stands(self):
        john = self.person()
        at = now()

        self.assertEqual(self.ask("GET", "/v1/me/ai-services", bearer=john.session).said,
                         (200, {"coach": UNASKED, "talk": UNASKED, "echoes": UNASKED}))

        on = {"answer": "on", "answeredAt": at}
        self.assertEqual(self.ask("PUT", "/v1/me/ai-services/coach", on, bearer=john.session).said,
                         (200, {"coach": on, "talk": UNASKED, "echoes": UNASKED}))
        earlier = self.ask("PUT", "/v1/me/ai-services/coach", {"answer": "off", "answeredAt": at - 1}, bearer=john.session)
        self.assertEqual(earlier.json["coach"], on)

        unknown = self.ask("PUT", "/v1/me/ai-services/another", on, bearer=john.session)
        malformed = self.ask("PUT", "/v1/me/ai-services/coach", {"answer": "unasked", "answeredAt": at}, bearer=john.session)
        signed_out = self.ask("GET", "/v1/me/ai-services")
        self.assertEqual([(answer.status, answer.json["code"]) for answer in (unknown, malformed, signed_out)],
                         [(404, "unknown-feature"), (400, "malformed"), (401, "unauthenticated")])

    def test_journal_is_told_an_answer_about_echoes_and_gets_a_pass_only_under_a_yes(self):
        john = self.person()
        asked = {"account": john.account, "feature": "echoes"}

        def answered(answer):
            self.ask("PUT", "/v1/me/ai-services/echoes", {"answer": answer, "answeredAt": now()}, bearer=john.session)
            return self.ask_inside("POST", "/internal/ai-passes", asked, "journal")

        self.assertEqual(self.ask_inside("POST", "/internal/ai-passes", asked, "journal").said, (409, {"code": "feature_unasked"}))
        signed = answered("on")
        self.assertEqual((signed.status, sorted(signed.json)), (200, ["expiresAt", "pass"]))
        claims = self.claims(signed.json["pass"])
        self.assertEqual((claims["sub"], claims["client"], claims["plan"], claims["exp"]),
                         ({"account": john.account}, "server", "none", signed.json["expiresAt"]))
        self.assertEqual(answered("off").said, (409, {"code": "feature_off"}))

        self.assertEqual(self.ask_inside("POST", "/internal/ai-passes", asked, "gym").said, (401, None))
        self.assertEqual(self.ask_inside("POST", "/internal/ai-passes", {**asked, "account": str(uuid.uuid4())}, "journal").said,
                         (404, None))
        path = f"/internal/accounts/{john.account}/echoes"
        self.wait(lambda: any(request[1] == path for request in self.outside.taken()), "journal was told the answer")
