import json

from world import WireTest, now


# The rows are read as the analytics service reads them: by the columns of `events`.
class TelemetryTest(WireTest):
    def stored(self, session_key):
        rows = self.sql("select json_agg(json_build_array(name, props, user_id) order by id) from events "
                        f"where session_key = '{session_key}'")
        return json.loads(rows or "[]") or []

    def test_a_batch_keeps_its_good_events_under_the_session_that_sent_them(self):
        john = self.person()
        good = {"name": "gym_action", "clientMs": now(), "props": {"action": "start"}}
        batch = {"sessionKey": "test-batch", "platform": "ios", "events": [
            good, {**good, "name": "Not Snake"}, {**good, "props": {"nested": {}}}, {**good, "clientMs": "now"}]}

        kept = self.ask("POST", "/v1/events", batch, bearer=john.session)
        signed_out = self.ask("POST", "/v1/events", {**batch, "sessionKey": "test-signed-out", "events": [good]})

        self.assertEqual((kept.said, signed_out.said), ((202, {"accepted": 1}), (202, {"accepted": 1})))
        props = {"action": "start", "platform": "ios"}
        self.assertEqual(self.stored("test-batch"), [["gym_action", props, john.account]])
        self.assertEqual(self.stored("test-signed-out"), [["gym_action", props, None]])

    def test_a_lapsed_session_is_served_as_signed_out_and_credentials_that_disagree_are_refused(self):
        john = self.person()
        batch = {"sessionKey": "test-lapsed", "events": [{"name": "gym_action", "clientMs": now()}]}

        self.assertEqual(self.ask("POST", "/v1/events", batch, bearer="lapsed").said, (202, {"accepted": 1}))
        self.assertEqual(self.stored("test-lapsed"), [["gym_action", {}, None]])
        self.assertEqual(self.ask("POST", "/v1/events", batch, bearer=john.session, cookie="lapsed").said, (401, {
            "code": "unauthenticated",
            "error": "Sign in again: this request's credentials do not name one signed-in account."}))

    def test_what_is_no_batch_is_refused(self):
        shape = (400, {"error": "a beacon batch is {sessionKey, events: [...]}"})

        self.assertEqual(self.ask("POST", "/v1/events", {"events": []}).said, shape)
        self.assertEqual(self.ask("POST", "/v1/events", {"sessionKey": "a key", "events": []}).said, shape)
        self.assertEqual(self.ask("POST", "/v1/events", {"sessionKey": "test", "events": [], "platform": "desktop"}).said,
                         (400, {"error": "platform must be android, ios, or web"}))

    def test_feedback_is_kept_with_who_sent_it(self):
        john = self.person()

        sent = self.ask("POST", "/v1/feedback", {"message": "  A test message ", "email": "jane.doe@example.com",
                                                "context": "settings"}, bearer=john.session)

        self.assertEqual(sent.said, (202, {"ok": True}))
        self.assertEqual(self.sql(f"select message, email, context from feedback where user_id = '{john.account}'"),
                         "A test message|jane.doe@example.com|settings")
        self.assertEqual(self.ask("POST", "/v1/feedback", {"message": " "}).said,
                         (400, {"error": "message must be 1-2000 characters"}))
