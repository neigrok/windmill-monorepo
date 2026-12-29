from world import WireTest


class InternalDoorsTest(WireTest):
    def test_a_service_learns_whose_a_session_is(self):
        john = self.person()
        session = self.ask("GET", "/v1/me", bearer=john.session).json["session"]
        asked = {"token": john.session, "audience": "app"}

        resolved = self.ask_inside("POST", "/internal/credentials/resolve", asked)

        self.assertEqual(resolved.status, 200)
        self.assertEqual({name: resolved.json[name] for name in ("kind", "id", "account")},
                         {"kind": "session", "id": session, "account": john.account})
        self.assertIsInstance(resolved.json["expiresAt"], int)
        self.assertEqual(self.ask_inside("POST", "/internal/credentials/resolve", {**asked, "audience": "mcp"}).json,
                         resolved.json)
        self.assertEqual(self.ask_inside("POST", "/internal/credentials/resolve", {**asked, "token": "nobody"}).said,
                         (200, {"kind": "unknown"}))

    def test_a_key_is_an_agents_alone_and_a_session_tells_journal_alone_who_owns_windmill_one(self):
        john = self.person()
        key = self.ask("POST", "/v1/mcp-keys", {"name": "Laptop"}, bearer=john.session).json["token"]
        asked = {"token": john.session, "audience": "app"}

        self.assertEqual(self.ask_inside("POST", "/internal/credentials/resolve", {"token": key, "audience": "app"}).said,
                         (200, {"kind": "unknown"}))
        self.assertNotIn("owner", self.ask_inside("POST", "/internal/credentials/resolve", asked, "gym").json)
        self.assertIs(self.ask_inside("POST", "/internal/credentials/resolve", asked, "journal").json["owner"], False)

    def test_a_session_keeps_the_replica_each_product_last_pushed_for(self):
        john = self.person()
        session = self.ask("GET", "/v1/me", bearer=john.session).json["session"]
        replica = {"replica": "rp_" + "0a" * 16}

        self.assertEqual(self.ask_inside("PUT", f"/internal/sessions/{session}/replicas/gym", replica, "gym").said, (204, None))
        self.assertEqual(self.ask_inside("PUT", f"/internal/sessions/{session}/replicas/gym", replica, "roadmap").said,
                         (401, None))
        self.assertEqual(self.ask_inside("PUT", f"/internal/sessions/{john.account}/replicas/gym", replica, "gym").said,
                         (404, None))
        self.assertEqual(self.ask_inside("PUT", f"/internal/sessions/{session}/replicas/gym", {"replica": "7"}, "gym").said,
                         (400, None))

        me = self.ask("GET", "/v1/me", bearer=john.session).json
        self.assertEqual((me["roadmapReplica"], me["gymReplica"], me["journalReplica"]), (None, replica["replica"], None))

    def test_no_door_opens_without_a_services_secret_or_on_the_public_listener(self):
        asked = {"token": "nobody", "audience": "app"}

        self.assertEqual(self.ask_inside("POST", "/internal/credentials/resolve", asked, secret="another").said, (401, None))
        self.assertEqual(self.ask("POST", "/internal/credentials/resolve", asked, port=self.internal_port).said, (401, None))
        self.assertEqual(self.ask("POST", "/internal/credentials/resolve", asked).status, 404)
        self.assertEqual(self.ask("GET", "/v1/me", port=self.internal_port).said, (404, None))
        self.assertEqual(self.ask("GET", "/health", port=self.internal_port).said, (200, {"status": "serving"}))

    def test_an_ended_session_is_told_to_every_service(self):
        john = self.person()
        session = self.ask("GET", "/v1/me", bearer=john.session).json["session"]
        path = f"/internal/credentials/{session}/revoke"

        self.ask("POST", "/v1/auth/logout", bearer=john.session)

        self.wait(lambda: len({request[2] for request in self.outside.taken() if request[1] == path}) == 3,
                  "each service was told the session ended")
        self.wait(lambda: self.sql(f"select count(*) from sessions where id = '{session}'") == "0", "its row is gone")
        self.assertEqual(self.sql(f"select count(*) from owed_service_calls where target = '{session}'"), "0")

    def test_a_service_that_is_away_hears_of_an_ended_key_once_it_is_back(self):
        john = self.person()
        key = self.ask("POST", "/v1/mcp-keys", {"name": "Laptop"}, bearer=john.session).json["id"]
        path = f"/internal/credentials/{key}/revoke"
        self.outside.answers["POST", path] = 503

        self.ask("DELETE", f"/v1/mcp-keys/{key}", bearer=john.session)
        self.wait(lambda: len([request for request in self.outside.taken() if request[1] == path]) >= 6, "each was asked twice")
        self.assertEqual(self.sql(f"select count(*) from mcp_keys where id = '{key}'"), "1")

        del self.outside.answers["POST", path]
        self.wait(lambda: self.sql(f"select count(*) from mcp_keys where id = '{key}'") == "0", "its row is gone")
