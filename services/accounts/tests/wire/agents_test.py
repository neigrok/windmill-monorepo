import base64
import hashlib
from urllib.parse import parse_qs, urlencode, urlsplit

from world import ORIGIN, WireTest, now

REDIRECT = "http://127.0.0.1:9100/callback"
VERIFIER = "a-verifier-of-more-than-forty-three-characters-0123456789"
CHALLENGE = base64.urlsafe_b64encode(hashlib.sha256(VERIFIER.encode()).digest()).rstrip(b"=").decode()
EVERY_SCOPE = "roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete"


class AgentsTest(WireTest):
    def resolved(self, token, service="roadmap"):
        return self.ask_inside("POST", "/internal/credentials/resolve", {"token": token, "audience": "mcp"}, service).json

    def client(self):
        return self.ask("POST", "/oauth/register", {"client_name": "Claude", "redirect_uris": [REDIRECT]}).json["client_id"]

    def approved(self, person, client, scope=""):
        answer = self.ask("POST", "/v1/oauth/decision",
                          {"client_id": client, "redirect_uri": REDIRECT, "code_challenge": CHALLENGE, "scope": scope,
                           "state": "a state", "approve": True}, bearer=person.session)
        self.assertEqual(answer.status, 200, answer.text)
        return parse_qs(urlsplit(answer.json["redirect"]).query)

    def exchanged(self, client, code, verifier=VERIFIER):
        return self.ask("POST", "/oauth/token", form={"grant_type": "authorization_code", "code": code, "client_id": client,
                                                      "redirect_uri": REDIRECT, "code_verifier": verifier})

    def test_a_personal_key_acts_as_its_account_until_it_is_revoked(self):
        john = self.person()

        minted = self.ask("POST", "/v1/mcp-keys", {"name": "Laptop"}, bearer=john.session)
        key = minted.json
        self.assertEqual((minted.status, sorted(key), key["name"]), (201, ["createdMs", "id", "name", "token"], "Laptop"))
        self.assertEqual(self.ask("GET", "/v1/mcp-keys", bearer=john.session).said,
                         (200, {"keys": [{"id": key["id"], "name": "Laptop", "createdMs": key["createdMs"],
                                          "lastUsedMs": None}]}))

        self.assertEqual(self.resolved(key["token"]),
                         {"kind": "mcpKey", "id": key["id"], "account": john.account, "name": "Laptop",
                          "grants": ["roadmap:read", "roadmap:write", "roadmap:delete"]})

        jane = self.person("jane.doe")
        self.assertEqual(self.ask("DELETE", f"/v1/mcp-keys/{key['id']}", bearer=jane.session).said,
                         (404, {"error": "no such key"}))
        self.assertEqual(self.ask("DELETE", f"/v1/mcp-keys/{key['id']}", bearer=john.session).said, (204, None))
        self.assertEqual(self.resolved(key["token"]), {"kind": "unknown"})

    def test_an_agent_finds_the_doors_by_their_metadata(self):
        base = f"http://127.0.0.1:{self.port}"
        self.assertEqual(self.ask("GET", "/.well-known/oauth-authorization-server").said, (200, {
            "issuer": base,
            "authorization_endpoint": f"{base}/oauth/authorize",
            "token_endpoint": f"{base}/oauth/token",
            "registration_endpoint": f"{base}/oauth/register",
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"],
            "scopes_supported": EVERY_SCOPE.split(),
        }))

    def test_an_agent_registers_and_its_name_is_shown_on_the_consent_page(self):
        registered = self.ask("POST", "/oauth/register", {"client_name": "Claude", "redirect_uris": [REDIRECT]})
        client = registered.json["client_id"]

        self.assertEqual(registered.said, (201, {"client_id": client, "client_name": "Claude", "redirect_uris": [REDIRECT],
                                                 "token_endpoint_auth_method": "none", "response_types": ["code"],
                                                 "grant_types": ["authorization_code", "refresh_token"]}))
        self.assertEqual(self.ask("GET", f"/v1/oauth/client?client_id={client}").said,
                         (200, {"client_id": client, "client_name": "Claude", "redirect_uris": [REDIRECT]}))
        self.assertEqual(self.ask("POST", "/oauth/register", {"redirect_uris": ["http://localhost.example.com/"]}).json["error"],
                         "invalid_redirect_uri")

        asked = {"client_id": client, "redirect_uri": REDIRECT, "code_challenge": CHALLENGE,
                 "code_challenge_method": "S256", "response_type": "code", "state": "a state"}
        page = urlsplit(self.ask("GET", "/oauth/authorize?" + urlencode(asked)).headers["Location"])
        self.assertTrue(page.geturl().startswith(ORIGIN + "/"), page.geturl())
        consent = page.query or urlsplit(page.fragment).query
        self.assertEqual(parse_qs(consent), {"client_id": [client], "redirect_uri": [REDIRECT], "state": ["a state"],
                                             "code_challenge": [CHALLENGE], "code_challenge_method": ["S256"]})

        foreign = self.ask("GET", "/oauth/authorize?" + urlencode({**asked, "redirect_uri": "https://example.com/"}))
        self.assertTrue(foreign.headers["Location"].startswith(ORIGIN + "/"), foreign.headers["Location"])
        self.assertTrue(foreign.headers["Location"].endswith("?error=invalid_redirect_uri"), foreign.headers["Location"])

    def test_a_connection_is_a_code_spent_once_and_tokens_renewed_in_turn(self):
        john = self.person()
        client = self.client()
        redirect = self.approved(john, client)
        self.assertEqual(redirect["state"], ["a state"])

        tokens = self.exchanged(client, redirect["code"][0])
        self.assertEqual((tokens.status, tokens.headers["Cache-Control"]), (200, "no-store"))
        self.assertEqual({name: tokens.json[name] for name in ("token_type", "scope")},
                         {"token_type": "Bearer", "scope": EVERY_SCOPE})
        self.assertEqual(self.resolved(tokens.json["access_token"], "gym"), {
            "kind": "oauthToken", "id": self.resolved(tokens.json["access_token"])["id"], "account": john.account,
            "name": "Claude", "grants": ["gym:read", "gym:write", "gym:delete"],
            "expiresAt": self.resolved(tokens.json["access_token"])["expiresAt"]})

        renewed = self.ask("POST", "/oauth/token", form={"grant_type": "refresh_token", "client_id": client,
                                                         "refresh_token": tokens.json["refresh_token"]})
        self.assertEqual(renewed.status, 200)
        self.assertNotEqual(renewed.json["refresh_token"], tokens.json["refresh_token"])
        self.assertEqual(self.resolved(renewed.json["access_token"])["account"], john.account)

    def test_a_code_opens_nothing_twice_or_without_its_verifier(self):
        john = self.person()
        client = self.client()
        refused = (400, "invalid_grant")

        stolen = self.exchanged(client, self.approved(john, client)["code"][0], verifier="another" * 8)
        self.assertEqual((stolen.status, stolen.json["error"]), refused)

        code = self.approved(john, client)["code"][0]
        self.assertEqual(self.exchanged(client, code).status, 200)
        again = self.exchanged(client, code)
        self.assertEqual((again.status, again.json["error"]), refused)

    def test_a_person_gives_less_sees_it_and_takes_it_back(self):
        john = self.person()
        client = self.client()
        tokens = self.exchanged(client, self.approved(john, client, "gym:read")["code"][0]).json
        self.assertEqual(self.resolved(tokens["access_token"], "gym")["grants"], ["gym:read"])

        [grant] = self.ask("GET", "/v1/oauth/grants", bearer=john.session).json["grants"]
        self.assertEqual({name: grant[name] for name in ("clientId", "name", "scope", "products")},
                         {"clientId": client, "name": "Claude", "scope": "gym:read", "products": ["gym"]})
        self.assertAlmostEqual(grant["grantedMs"], now(), delta=60_000)

        self.assertEqual(self.ask("DELETE", f"/v1/oauth/grants/{client}", bearer=john.session).said, (204, None))
        self.assertEqual(self.ask("GET", "/v1/oauth/grants", bearer=john.session).said, (200, {"grants": []}))
        self.assertEqual(self.resolved(tokens["access_token"], "gym"), {"kind": "unknown"})

    def test_a_refusal_goes_back_to_the_agent_and_a_signed_out_person_decides_nothing(self):
        john = self.person()
        decision = {"client_id": self.client(), "redirect_uri": REDIRECT, "code_challenge": CHALLENGE, "state": "a state"}

        refused = self.ask("POST", "/v1/oauth/decision", {**decision, "approve": False}, bearer=john.session)
        signed_out = self.ask("POST", "/v1/oauth/decision", {**decision, "approve": True})

        self.assertTrue(refused.json["redirect"].startswith(REDIRECT + "?"), refused.text)
        self.assertEqual(parse_qs(urlsplit(refused.json["redirect"]).query), {"error": ["access_denied"], "state": ["a state"]})
        self.assertEqual((signed_out.status, signed_out.json["error"]), (401, "login_required"))
