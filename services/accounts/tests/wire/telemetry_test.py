import json
from pathlib import Path

from world import WireTest, now


# The rows are read as the analytics service reads them: by the columns of `events`.
class TelemetryTest(WireTest):
    settings = lambda outside: {"AMPLITUDE_API_KEY": "test-analytics-key", "AMPLITUDE_HOST": outside}

    # What product analytics were told of one name, each time it was told.
    def told(self, name):
        batches = [json.loads(body) for method, path, bearer, body in self.outside.taken() if path == "/2/httpapi"]
        self.assertTrue(all(batch["api_key"] == "test-analytics-key" for batch in batches))
        return [event for batch in batches for event in batch["events"] if event["event_type"] == name]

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

    def test_a_line_tells_what_kind_of_feedback_came_and_nothing_a_person_wrote(self):
        report = "What is wrong:\nA test of a report\n\nRoadmap:\nt_0000000000000001"
        contexts = ["roadmap-report", "coach-answer", "/t/t_0000000000000001", None]

        said = [self.ask("POST", "/v1/feedback", {"message": report, "email": "jane.doe@example.com", "context": context}).said
                for context in contexts]

        self.assertEqual(said, [(202, {"ok": True})] * 4)
        log = Path(self.log.name).read_text()
        lines = [json.loads(line) for line in log.splitlines() if '"accounts.feedback"' in line]
        told = [[line["level"], line["outcome"], line["context"]] for line in lines[-4:]]
        self.assertEqual(told, [["INFO", "kept", "roadmap-report"], ["INFO", "kept", "coach-answer"],
                                ["INFO", "kept", "other"], ["INFO", "kept", "other"]])
        self.assertEqual([word for word in ("A test of a report", "t_0000000000000001", "jane.doe@example.com") if word in log], [])

    def test_product_analytics_hear_of_a_batch_by_ids_that_a_second_sending_repeats(self):
        john = self.person()
        at = now()
        batch = {"sessionKey": "test-told", "platform": "ios", "events": [
            {"name": "told_event", "clientMs": at, "props": {"action": "start"}, "id": "tap-1"},
            {"name": "told_event", "clientMs": at}]}

        self.assertEqual(self.ask("POST", "/v1/events", batch, bearer=john.session).said, (202, {"accepted": 2}))

        self.wait(lambda: self.told("told_event"), "the batch is told")
        told = {"device_id": "test-told", "user_id": john.account, "event_type": "told_event", "time": at, "platform": "iOS"}
        self.assertEqual(self.told("told_event"), [
            {**told, "event_properties": {"action": "start", "platform": "ios"}, "insert_id": "test-told:tap-1"},
            {**told, "event_properties": {"platform": "ios"}, "insert_id": f"test-told::{at}:told_event:1"}])

    def test_an_event_of_the_services_own_is_told_until_it_is_heard(self):
        john = self.person()
        self.sql("insert into events (ts, client_ms, session_key, user_id, name, props, server_key) values "
                 f"(now() - interval '2 minutes', 1000, null, '{john.account}', 'subscription_renewed', '{{}}', 'renewal-1'), "
                 "(now() - interval '1 minute', 2000, 'subscription-1', null, 'subscription_expired', '{}', 'expiry-1')")
        self.outside.play = lambda method, path, body: 400 if "renewal-1" in body else None

        forwarded = "select server_key, forwarded_at is not null, forward_attempts > 0, next_forward_at is not null from events "
        self.wait(lambda: self.sql(forwarded + "where server_key = 'expiry-1' and forwarded_at is not null"), "one is heard", 60)

        self.assertEqual(self.sql(forwarded + "where server_key = 'renewal-1'"), "renewal-1|f|t|t")
        self.assertEqual(self.told("subscription_renewed"), [
            {"user_id": john.account, "event_type": "subscription_renewed", "time": 1000, "event_properties": {},
             "insert_id": "renewal-1"}])
        self.assertEqual(self.told("subscription_expired"), [
            {"device_id": "subscription-1", "event_type": "subscription_expired", "time": 2000, "event_properties": {},
             "insert_id": "subscription-1:expiry-1"}])
