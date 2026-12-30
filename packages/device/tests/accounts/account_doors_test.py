import json
import os
import subprocess
import sys
import unittest
import uuid
from pathlib import Path
from urllib.parse import parse_qs, urlencode, urlsplit

REPOSITORY = Path(__file__).resolve().parents[4]
CONTRACT = REPOSITORY / "packages/api-contract/subscriptions"
sys.path.insert(0, str(REPOSITORY / "services/accounts/tests/wire"))
import provider_exchange_test


# The phone's own library at the doors of the real accounts service, ACCOUNTS_SERVER, with Google's and Apple's part played
# as the service's tests play it. ACCOUNT_DOORS is the example `account_doors` of device_testing: it says what the phone asks, and
# here is only carried what it says.
class AccountDoorsTest(provider_exchange_test.ProviderExchangeTest):
    # Walks one way to its end, and says each call with the status of its answer, and the end. `sheet` is Google's, `page` is
    # Apple's, and `whose` answers the question whose account it is.
    def phone(self, *way, bearer=None, sheet=None, page=None, whose=None):
        phone = subprocess.Popen([os.environ["ACCOUNT_DOORS"], *way], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.addCleanup(phone.stdout.close)
        self.addCleanup(phone.kill)
        said = []

        for line in phone.stdout:
            self.assertLess(len(said), 10, "the phone asks without end")
            kind, _, words = line.rstrip("\n").partition(" ")
            if kind == "over":
                phone.stdin.close()
                self.assertEqual(phone.wait(timeout=30), 0)
                return said, words

            if kind == "sheet":
                answer = sheet(words)
            elif kind == "page":
                answer = page(words)
            elif kind == "whose":
                answer = whose(words)
            else:
                method, path, body = words.split(" ", 2)
                # Python's client writes a text in Latin-1, and what the phone sends is UTF-8.
                sent = body.encode().decode("latin-1")
                answered = self.ask(method, path, sent or None, bearer=bearer)
                said.append((method, path, answered.status))
                answer = f"{answered.status}\n{answered.text}"
            phone.stdin.write(answer + "\n")
            phone.stdin.flush()
        self.fail(f"the phone stopped after {said}")

    # Apple's page: the browser is sent there, Apple names whoever signs in, and the browser is sent on to the app's address.
    def page(self, email, subject, **answer):
        def visited(path):
            gone = urlsplit(self.ask("GET", path).headers["Location"])
            asked = {name: value for name, [value] in parse_qs(gone.query).items()}
            self.grant(email, subject, asked)
            said = self.answered(state=asked["state"], **(answer or {"code": "a-code"}))
            return f"https://windmill.works/signin/apple?{urlencode(said)}"
        return visited

    NONCE = ("POST", "/v1/auth/google/nonce", 201)
    BACK = ("POST", "/v1/auth/apple/browser", 200)

    def test_google_signs_a_person_in_and_opens_the_same_account_the_next_time(self):
        email, subject = self.address(), uuid.uuid4().hex
        sheet = lambda nonce: self.statement(email, subject, nonce)

        calls, first = self.phone("google-sign-in", sheet=sheet)
        again = self.phone("google-sign-in", sheet=sheet)[1]

        self.assertEqual(calls, [self.NONCE, ("POST", "/v1/auth/google/native", 200)])
        account = self.sql(f"select id from users where email = '{email}'")
        self.assertEqual([end.split(" ")[:3] for end in (first, again)], [["signed", "in", account]] * 2)
        self.assertEqual(self.ask("GET", "/v1/me", bearer=again.split(" ")[3]).status, 200)

    def test_google_is_added_shown_refused_to_another_and_removed(self):
        john, jane, subject = self.person(), self.person("jane.doe"), uuid.uuid4().hex
        address = self.address("other")
        sheet = lambda nonce: self.statement(address, subject, nonce)

        self.assertEqual(self.phone("google-add", bearer=john.session, sheet=sheet)[1], "Added")
        self.assertEqual(self.phone("methods", bearer=john.session)[1], f'{john.email} Some("{address}") None')
        self.assertEqual(self.phone("google-add", bearer=jane.session, sheet=sheet)[1], "Refused(OpensAnother)")
        self.assertEqual(self.phone("methods", bearer=jane.session)[1], f"{jane.email} None None")

        self.assertEqual([self.phone("google-remove", bearer=john.session) for _ in range(2)], [
            ([("DELETE", "/v1/me/sign-in-methods/google", 204)], "Ok(())"),
            ([("DELETE", "/v1/me/sign-in-methods/google", 404)], "Ok(())")])
        self.assertEqual(self.phone("methods", bearer=john.session)[1], f"{john.email} None None")

    def test_a_nonce_that_was_used_begins_the_way_again_once(self):
        email, subject, used = self.address(), uuid.uuid4().hex, self.nonce()
        spent = self.statement(email, subject, used)
        self.assertEqual(self.google(spent).status, 200)
        native = lambda status: ("POST", "/v1/auth/google/native", status)

        statements = iter([lambda _: spent, lambda nonce: self.statement(email, subject, nonce)])
        calls, end = self.phone("google-sign-in", sheet=lambda nonce: next(statements)(nonce))
        self.assertEqual(calls, [self.NONCE, native(410), self.NONCE, native(200)])
        self.assertTrue(end.startswith("signed in "))

        self.assertEqual(self.phone("google-sign-in", sheet=lambda _: spent),
                         ([self.NONCE, native(410), self.NONCE, native(410)], "Refused(ProviderFailed)"))

    def test_whoever_was_signed_out_meanwhile_adds_nothing_and_signs_in_first(self):
        john, email, subject = self.person(), self.address("other"), uuid.uuid4().hex
        self.ask("POST", "/v1/auth/logout", bearer=john.session)
        sheet = lambda nonce: self.statement(email, subject, nonce)

        self.assertEqual(self.phone("google-add", bearer=john.session, sheet=sheet)[1], "Refused(SignedOut)")
        self.assertEqual(self.sql(f"select count(*) from users where email = '{email}'"), "0")
        self.assertEqual(self.phone("google-remove", bearer=john.session)[1], "Err((SignedOut, Refused))")

    def test_a_statement_that_proves_nobody_is_googles_failure_and_not_the_sessions(self):
        john, email = self.person(), self.address("other")
        sheet = lambda nonce: self.statement(email, uuid.uuid4().hex, nonce, key=self.other_key)

        self.assertEqual(self.phone("google-add", bearer=john.session, sheet=sheet)[1], "Refused(ProviderFailed)")

    def test_apple_brings_a_new_person_back_who_makes_an_account_and_opens_it_the_next_time(self):
        email, subject = self.address("walker"), uuid.uuid4().hex

        calls, first = self.phone("apple-sign-in", page=self.page(email, subject), whose=lambda _: "new")
        next_calls, again = self.phone("apple-sign-in", page=self.page(email, subject))

        self.assertEqual(calls, [self.BACK, ("POST", "/v1/auth/apple/create", 200)])
        self.assertEqual(next_calls, [self.BACK])
        account = self.sql(f"select id from users where email = '{email}'")
        self.assertEqual([end.split(" ")[:3] for end in (first, again)], [["signed", "in", account]] * 2)
        self.assertEqual(self.ask("GET", "/v1/me", bearer=again.split(" ")[3]).status, 200)

    def test_whoever_has_an_account_proves_it_by_mail_and_finds_apple_there(self):
        john, address = self.person(), self.address("other")
        asked, answers = [], iter([f"{john.email} 000000", f"{john.email} {self.mailed_code(john.email)}"])
        def whose(refusal):
            asked.append(refusal)
            return next(answers)

        calls, end = self.phone("apple-sign-in", page=self.page(address, uuid.uuid4().hex), whose=whose)

        self.assertEqual(asked, ["None", "Some(WrongCode)"])
        self.assertEqual([call[:2] for call in calls], [self.BACK[:2]] + [("POST", "/v1/auth/verify-code")] * 2)
        self.assertEqual(end.split(" ")[:3], ["signed", "in", john.account])
        shown = f'{john.email} None Some(AppleMethod {{ email: "{address}", is_hidden: false }})'
        self.assertEqual(self.phone("methods", bearer=john.session)[1], shown)

    def test_an_address_without_an_account_is_asked_again_and_a_question_left_too_long_is_over(self):
        nobody, asked = self.address("nobody"), []
        def whose(refusal):
            asked.append(refusal)
            if len(asked) == 1:
                return f"{nobody} {self.mailed_code(nobody)}"
            self.sql("update apple_tickets set expires_ms = 1")
            return "new"

        end = self.phone("apple-sign-in", page=self.page(self.address("other"), uuid.uuid4().hex), whose=whose)[1]

        self.assertEqual((asked, end), (["None", "Some(NoAccount)"], "Expired"))
        self.assertEqual(self.sql(f"select count(*) from users where email = '{nobody}'"), "0")

    def test_apple_is_added_shown_refused_to_another_and_removed(self):
        john, jane, address = self.person(), self.person("jane.doe"), self.address("other")
        page = self.page(address, uuid.uuid4().hex)

        self.assertEqual(self.phone("apple-add", john.account, bearer=john.session, page=page), ([self.BACK], "Added"))
        shown = f'{john.email} None Some(AppleMethod {{ email: "{address}", is_hidden: false }})'
        self.assertEqual(self.phone("methods", bearer=john.session)[1], shown)
        self.assertEqual(self.phone("apple-add", jane.account, bearer=jane.session, page=page)[1], "Refused(OpensAnother)")

        self.assertEqual([self.phone("apple-remove", bearer=john.session) for _ in range(2)], [
            ([("DELETE", "/v1/me/sign-in-methods/apple", 204)], "Ok(())"),
            ([("DELETE", "/v1/me/sign-in-methods/apple", 404)], "Ok(())")])
        self.assertEqual(self.phone("methods", bearer=john.session)[1], f"{john.email} None None")

    def test_a_code_that_was_spent_ends_no_walk_and_whoever_has_apple_already_is_told_so(self):
        john, address, links = self.person(), self.address("other"), []
        visited = self.page(address, uuid.uuid4().hex)
        self.phone("apple-add", john.account, bearer=john.session, page=lambda path: links.append(visited(path)) or links[0])
        spent = (*self.BACK[:2], 410)

        self.assertEqual(self.phone("apple-sign-in", page=lambda _: links[0]), ([spent], "AwaitsLink { hint: Some(Expired) }"))
        self.assertEqual(self.phone("apple-add", john.account, bearer=john.session, page=lambda _: links[0]),
                         ([spent, ("GET", "/v1/me", 200)], "Added"))

    def test_a_walk_that_was_cancelled_at_apples_page_says_so_and_goes_on_waiting(self):
        page = self.page(self.address(), uuid.uuid4().hex, error="user_cancelled_authorize")

        self.assertEqual(self.phone("apple-sign-in", page=page), ([], "AwaitsLink { hint: Some(Cancelled) }"))

    def test_whoever_was_signed_out_at_apples_page_adds_nothing(self):
        john, email, subject = self.person(), self.address("other"), uuid.uuid4().hex
        self.ask("POST", "/v1/auth/logout", bearer=john.session)

        self.assertEqual(self.phone("apple-add", john.account, bearer=john.session, page=self.page(email, subject)),
                         ([(*self.BACK[:2], 401)], "Rests(SignedOut)"))
        self.assertEqual(self.sql(f"select count(*) from user_identities where subject = '{subject}'"), "0")

    CLOSE = ("DELETE", "/v1/me")
    LOOK = ("GET", "/v1/me")

    def test_a_close_whose_answer_was_lost_is_confirmed_with_the_same_day_until_its_person_signs_in_again(self):
        john = self.person()

        calls, end = self.phone("close", john.account, bearer=john.session)
        closes = self.sql(f"select floor(extract(epoch from closes_at) * 1000)::bigint from users where id = '{john.account}'")
        self.assertEqual((calls, end), ([(*self.CLOSE, 200)], f"ClosedUntil(EpochMillis({closes}))"))

        self.assertEqual(self.phone("close-found", john.account, bearer=john.session),
                         ([(*self.LOOK, 401), (*self.CLOSE, 200)], f"ClosedUntil(EpochMillis({closes}))"))

        back = self.ask("POST", "/v1/auth/verify-code", {"email": john.email, "code": self.mailed_code(john.email),
                                                         "sessionTransport": "bearer"}).json
        self.assertEqual(back["user"]["id"], john.account)
        self.assertEqual(self.phone("close-found", john.account, bearer=john.session),
                         ([(*self.LOOK, 401), (*self.CLOSE, 401)], "Unknown(Unconfirmed)"))
        self.assertEqual(self.phone("close-found", john.account, bearer=back["session"]),
                         ([(*self.LOOK, 200)], "Open"))

    def test_an_account_that_another_session_names_is_not_closed(self):
        john, jane = self.person(), self.person("jane.doe")

        self.assertEqual(self.phone("close", john.account, bearer=jane.session),
                         ([(*self.CLOSE, 409)], "Unknown(NotNow)"))
        self.assertEqual([self.ask("GET", "/v1/me", bearer=person.session).status for person in (john, jane)], [200, 200])

    def test_the_subscription_names_every_shop_that_goes_on_charging_and_nobody_without_a_session(self):
        john = self.person()
        read = lambda status: [("GET", "/v1/subscription", status)]
        self.assertEqual(self.phone("subscription", bearer=john.session), (read(200), "Ok((Free, Some(Nothing)))"))

        examples = json.loads((CONTRACT / "entitlement.json").read_text())["examples"]
        [held] = [example["body"] for example in examples if example["name"] == "charged_by_two_stores"]
        self.sql("insert into account_entitlements (account_id, entitlement, seq)"
                 f" values ('{john.account}', $${json.dumps(held)}$$, 1)")
        self.assertEqual(self.phone("subscription", bearer=john.session), (
            read(200),
            'Ok((Renews { at: EpochMillis(1799568000000), price: Some(Price { amount: "12.00", currency: "USD" }),'
            " shop: GooglePlay }, Some(GoesOn([GooglePlay, AppStore]))))"))

        self.assertEqual(self.phone("subscription"), (read(401), "Err(Refused)"))

    def test_the_longest_report_of_an_answer_is_taken_from_whoever_sends_it(self):
        self.addCleanup(self.sql, "delete from feedback where message like 'What is wrong:%'")
        john = self.person()

        ends = [self.phone("report", bearer=bearer) for bearer in (john.session, None)]

        self.assertEqual(ends, [([("POST", "/v1/feedback", 202)], "Ok(())")] * 2)
        kept = self.sql(
            "select coalesce(user_id::text, 'nobody'), context, octet_length(message) > 32700, right(message, 23)"
            " from feedback where message like 'What is wrong:%' order by id"
        )
        account = self.sql(f"select id from users where email = '{john.email}'")
        said = "|coach-answer|t|The phone cut it here.]"
        self.assertEqual(kept, f"{account}{said}\nnobody{said}")

    def test_the_longest_report_of_a_roadmap_is_taken_and_says_which_one_it_is_of(self):
        self.addCleanup(self.sql, "delete from feedback where context = 'roadmap-report'")

        self.assertEqual(self.phone("report-roadmap"), ([("POST", "/v1/feedback", 202)], "Ok(())"))
        kept = self.sql(
            "select coalesce(user_id::text, 'nobody'), split_part(message, E'\\n', 5) from feedback where context = 'roadmap-report'"
        )
        self.assertEqual(kept, "nobody|t_0000000000000001")


# The service's own cases are judged where the service is.
def load_tests(loader, _tests, _pattern):
    own = [name for name in vars(AccountDoorsTest) if name.startswith("test_")]
    return unittest.TestSuite(AccountDoorsTest(name) for name in own)
