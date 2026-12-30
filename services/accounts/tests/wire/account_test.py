import datetime

from world import DAY, MINUTE, WireTest, now


class AccountTest(WireTest):
    def test_a_person_reads_and_renames_their_account(self):
        john = self.person()

        me = self.ask("GET", "/v1/me", bearer=john.session)
        renamed = self.ask("PATCH", "/v1/me", {"name": "  John Doe "}, bearer=john.session)

        user = {"id": john.account, "email": john.email, "name": john.email.split("@")[0]}
        session = self.sql(f"select id from sessions where user_id = '{john.account}'")
        self.assertEqual(me.said, (200, {"user": user, "signInMethods": [{"kind": "email", "email": john.email}],
                                         "session": session, "roadmapReplica": None, "gymReplica": None,
                                         "journalReplica": None}))
        self.assertEqual(renamed.said, (200, {"user": {**user, "name": "John Doe"}}))

        blank = (400, {"error": "That name's blank, or too long — 80 characters at most."})
        self.assertEqual(self.ask("PATCH", "/v1/me", {"name": " "}, bearer=john.session).said, blank)
        self.assertEqual(self.ask("PATCH", "/v1/me", {"name": "x" * 81}, bearer=john.session).said, blank)

    def test_a_name_is_told_to_every_service_in_order(self):
        john = self.person()
        self.ask("PATCH", "/v1/me", {"name": "John Doe"}, bearer=john.session)
        path = f"/internal/accounts/{john.account}"

        def told():
            return [(bearer, body) for method, asked, bearer, body in self.outside.taken()
                    if (method, asked) == ("PUT", path) and '"John Doe"' in body]

        self.wait(lambda: len({bearer for bearer, _ in told()}) == 3, "each service was told the name")
        self.assertEqual({bearer for bearer, _ in told()},
                         {f"Bearer platform-asks-{service}-0123456789" for service in ("roadmap", "gym", "journal")})

    def test_a_person_sees_their_devices_and_ends_one_or_all_others(self):
        john = self.person()
        tokens = [self.ask("POST", "/v1/auth/verify", {"token": self.mailed_link(john.email),
                                                       "sessionTransport": "bearer"}).json["session"] for _ in range(3)]
        listed = self.ask("GET", "/v1/sessions", bearer=john.session, headers={"User-Agent": "Phone"}).json["sessions"]
        self.assertEqual(sorted(row["current"] for row in listed), [False, False, False, True])
        self.assertEqual(sorted(listed[0]), ["createdMs", "current", "id", "lastSeenMs", "userAgent"])
        self.assertEqual([row["userAgent"] for row in listed if row["current"]], ["Phone"])

        first = self.ask("GET", "/v1/me", bearer=tokens[0]).json["session"]
        self.assertEqual(self.ask("DELETE", f"/v1/sessions/{first}", bearer=john.session).said, (204, None))
        self.assertEqual(self.ask("GET", "/v1/me", bearer=tokens[0]).status, 401)

        self.assertEqual(self.ask("DELETE", "/v1/sessions", bearer=john.session).said, (204, None))
        self.assertEqual([self.ask("GET", "/v1/me", bearer=token).status for token in [john.session, *tokens]],
                         [200, 401, 401, 401])

    def test_nobody_ends_the_session_of_another(self):
        john = self.person()
        jane = self.person("jane.doe")
        hers = self.ask("GET", "/v1/me", bearer=jane.session).json["session"]

        self.assertEqual(self.ask("DELETE", f"/v1/sessions/{hers}", bearer=john.session).said,
                         (404, {"error": "no such session of this account"}))
        self.assertEqual(self.ask("GET", "/v1/me", bearer=jane.session).status, 200)

    def test_a_sign_out_ends_the_session_and_its_cookie(self):
        john = self.person()

        signed_out = self.ask("POST", "/v1/auth/logout", cookie=john.session)

        self.assertEqual(signed_out.said, (204, None))
        self.assertTrue(signed_out.cookies[0].startswith("wm_session=;"), signed_out.cookies)
        self.assertEqual(self.ask("GET", "/v1/me", cookie=john.session).status, 401)

    def test_a_close_ends_every_credential_and_a_sign_in_brings_the_account_back_without_them(self):
        john = self.person()
        key = self.ask("POST", "/v1/mcp-keys", {"name": "Laptop"}, bearer=john.session).json

        closed = self.ask("DELETE", "/v1/me", {"account": john.account}, bearer=john.session)

        self.assertEqual(sorted(closed.json), ["closesMs", "closingOn"])
        self.assertAlmostEqual(closed.json["closesMs"], now() + 30 * DAY, delta=MINUTE)
        closing_on = datetime.datetime.fromtimestamp(closed.json["closesMs"] // 1000, datetime.timezone.utc)
        self.assertEqual(closed.json["closingOn"], closing_on.strftime("%Y-%m-%dT%H:%M:%SZ"))
        self.assertEqual(self.ask("GET", "/v1/me", bearer=john.session).status, 401)

        back = self.ask("POST", "/v1/auth/verify", {"token": self.mailed_link(john.email), "sessionTransport": "bearer"})
        self.assertEqual(back.json["user"]["id"], john.account)
        self.assertEqual(self.ask("GET", "/v1/mcp-keys", bearer=back.json["session"]).said, (200, {"keys": []}))
        self.assertEqual(self.ask("GET", "/v1/me", bearer=john.session).status, 401)
        self.assertEqual(self.ask_inside("POST", "/internal/credentials/resolve",
                                         {"token": key["token"], "audience": "mcp"}).json, {"kind": "unknown"})

    # The first answer may be lost on its way, and the close has ended the session that asks again.
    def test_a_close_asked_again_is_answered_as_the_first_until_a_sign_in_undoes_it(self):
        john = self.person()
        jane = self.person("jane.doe")
        closing = {"account": john.account}

        closed = self.ask("DELETE", "/v1/me", closing, bearer=john.session)
        again = [self.ask("DELETE", "/v1/me", closing, bearer=john.session),
                 self.ask("DELETE", "/v1/me", closing, cookie=john.session),
                 self.ask("DELETE", "/v1/me", closing)]
        self.assertEqual(closed.status, 200)
        self.assertEqual([answer.said for answer in again], [closed.said] * 3)
        self.assertEqual(self.ask("DELETE", "/v1/me", closing, bearer=jane.session).status, 409)

        back = self.ask("POST", "/v1/auth/verify", {"token": self.mailed_link(john.email), "sessionTransport": "bearer"})
        self.assertEqual(self.ask("DELETE", "/v1/me", closing, bearer=john.session).said,
                         (401, {"error": "sign in to close your account"}))
        self.assertEqual(self.ask("GET", "/v1/me", bearer=back.json["session"]).status, 200)

    def test_a_close_names_the_account_it_closes(self):
        john = self.person()
        jane = self.person("jane.doe")

        self.assertEqual(self.ask("DELETE", "/v1/me", {"account": jane.account}, bearer=john.session).said,
                         (409, {"code": "account-mismatch",
                                "error": "the signed-in account changed; no account was closed"}))
        self.assertEqual(self.ask("DELETE", "/v1/me", bearer=john.session).said,
                         (400, {"code": "malformed", "error": "name the account to close"}))
        self.assertEqual(self.ask("DELETE", "/v1/me", {"account": john.account}).said,
                         (401, {"error": "sign in to close your account"}))
        self.assertEqual(self.ask("GET", "/v1/me", bearer=john.session).status, 200)

    def test_a_final_close_waits_for_every_service_and_then_the_address_starts_anew(self):
        john = self.person()
        erasure = ("DELETE", f"/internal/accounts/{john.account}")
        self.outside.answers[erasure] = 503
        self.ask("DELETE", "/v1/me", {"account": john.account}, bearer=john.session)
        self.sql("update users set deleted_at = now() - interval '31 days', closes_at = now() - interval '1 day' "
                 f"where id = '{john.account}'")
        link = self.mailed_link(john.email)

        waiting = self.ask("POST", "/v1/auth/verify", {"token": link, "sessionTransport": "bearer"})
        self.assertEqual((waiting.said, waiting.headers["Retry-After"]),
                         ((503, {"code": "account-erasing",
                                 "error": "the account at this address is still being erased"}), "1"))

        self.outside.answers[erasure] = 204
        self.wait(lambda: self.sql(f"select count(*) from users where id = '{john.account}'") == "0",
                  "the account was erased", seconds=60)
        anew = self.ask("POST", "/v1/auth/verify", {"token": link, "sessionTransport": "bearer"})
        self.assertEqual((anew.status, anew.json["user"]["email"]), (200, john.email))
        self.assertNotEqual(anew.json["user"]["id"], john.account)
