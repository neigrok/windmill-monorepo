import os
import subprocess
import sys
import unittest
import uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[4] / "services/accounts/tests/wire"))
import provider_exchange_test


# The phone's own library at the doors of the real accounts service, ACCOUNTS_SERVER, with Google's part played as the
# service's tests play it. ACCOUNT_DOORS is the example `account_doors` of device_testing: it says what the phone asks, and
# here is only carried what it says.
class AccountDoorsTest(provider_exchange_test.ProviderExchangeTest):
    # Walks one way to its end, and says each call with the status of its answer, and the end.
    def walk(self, wish, bearer=None, sheet=None):
        phone = subprocess.Popen([os.environ["ACCOUNT_DOORS"], wish], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.addCleanup(phone.stdout.close)
        said = []

        for line in phone.stdout:
            kind, _, words = line.rstrip("\n").partition(" ")
            if kind == "over":
                phone.stdin.close()
                self.assertEqual(phone.wait(timeout=30), 0)
                return said, words

            if kind == "sheet":
                answer = sheet(words)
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

    NONCE = ("POST", "/v1/auth/google/nonce", 201)

    def test_google_signs_a_person_in_and_opens_the_same_account_the_next_time(self):
        email, subject = self.address(), uuid.uuid4().hex
        sheet = lambda nonce: self.statement(email, subject, nonce)

        calls, first = self.walk("sign-in", sheet=sheet)
        again = self.walk("sign-in", sheet=sheet)[1]

        self.assertEqual(calls, [self.NONCE, ("POST", "/v1/auth/google/native", 200)])
        account = self.sql(f"select id from users where email = '{email}'")
        self.assertEqual([end.split(" ")[:3] for end in (first, again)], [["signed", "in", account]] * 2)
        self.assertEqual(self.ask("GET", "/v1/me", bearer=again.split(" ")[3]).status, 200)

    def test_google_is_added_shown_refused_to_another_and_removed(self):
        john, jane, subject = self.person(), self.person("jane.doe"), uuid.uuid4().hex
        address = self.address("other")
        sheet = lambda nonce: self.statement(address, subject, nonce)

        self.assertEqual(self.walk("add", john.session, sheet)[1], "Added")
        self.assertEqual(self.walk("methods", john.session)[1], f'{john.email} Some("{address}") None')
        self.assertEqual(self.walk("add", jane.session, sheet)[1], "Refused(OpensAnother)")
        self.assertEqual(self.walk("methods", jane.session)[1], f"{jane.email} None None")

        self.assertEqual([self.walk("remove", john.session) for _ in range(2)], [
            ([("DELETE", "/v1/me/sign-in-methods/google", 204)], "Ok(())"),
            ([("DELETE", "/v1/me/sign-in-methods/google", 404)], "Ok(())")])
        self.assertEqual(self.walk("methods", john.session)[1], f"{john.email} None None")

    def test_a_nonce_that_was_used_begins_the_way_again_once(self):
        email, subject, used = self.address(), uuid.uuid4().hex, self.nonce()
        spent = self.statement(email, subject, used)
        self.assertEqual(self.google(spent).status, 200)
        native = lambda status: ("POST", "/v1/auth/google/native", status)

        statements = iter([lambda _: spent, lambda nonce: self.statement(email, subject, nonce)])
        calls, end = self.walk("sign-in", sheet=lambda nonce: next(statements)(nonce))
        self.assertEqual(calls, [self.NONCE, native(410), self.NONCE, native(200)])
        self.assertTrue(end.startswith("signed in "))

        self.assertEqual(self.walk("sign-in", sheet=lambda _: spent),
                         ([self.NONCE, native(410), self.NONCE, native(410)], "Refused(ProviderFailed)"))

    def test_whoever_was_signed_out_meanwhile_adds_nothing_and_signs_in_first(self):
        john, email, subject = self.person(), self.address("other"), uuid.uuid4().hex
        self.ask("POST", "/v1/auth/logout", bearer=john.session)
        sheet = lambda nonce: self.statement(email, subject, nonce)

        self.assertEqual(self.walk("add", john.session, sheet)[1], "Refused(SignedOut)")
        self.assertEqual(self.sql(f"select count(*) from users where email = '{email}'"), "0")
        self.assertEqual(self.walk("remove", john.session)[1], "Err((SignedOut, Refused))")

    def test_a_statement_that_proves_nobody_is_googles_failure_and_not_the_sessions(self):
        john, email = self.person(), self.address("other")
        sheet = lambda nonce: self.statement(email, uuid.uuid4().hex, nonce, key=self.other_key)

        self.assertEqual(self.walk("add", john.session, sheet)[1], "Refused(ProviderFailed)")

    def test_the_longest_report_of_an_answer_is_taken_from_whoever_sends_it(self):
        self.addCleanup(self.sql, "delete from feedback where message like 'What is wrong:%'")
        john = self.person()

        ends = [self.walk("report", bearer) for bearer in (john.session, None)]

        self.assertEqual(ends, [([("POST", "/v1/feedback", 202)], "Ok(())")] * 2)
        kept = self.sql(
            "select coalesce(user_id::text, 'nobody'), context, octet_length(message) > 32700, right(message, 23)"
            " from feedback where message like 'What is wrong:%' order by id"
        )
        account = self.sql(f"select id from users where email = '{john.email}'")
        said = "|coach-answer|t|The phone cut it here.]"
        self.assertEqual(kept, f"{account}{said}\nnobody{said}")


# The service's own cases are judged where the service is.
def load_tests(loader, _tests, _pattern):
    own = [name for name in vars(AccountDoorsTest) if name.startswith("test_")]
    return unittest.TestSuite(AccountDoorsTest(name) for name in own)
