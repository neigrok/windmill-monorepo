import os
import signal
import subprocess
import tempfile
import unittest
import urllib.request
import uuid
from pathlib import Path

from played_services import PlayedServices
from world import REPOSITORY, WireTest, free_ports, now

FUNDING = "platform-funds-the-allowance-0123456789"


# A paid month's grant at the AI service itself, the program WINDMILL_AI names. The subscriptions' ledger alone is played.
@unittest.skipUnless("WINDMILL_AI" in os.environ, "WINDMILL_AI names no windmill-ai to fund a month at")
class FundedMonthTest(WireTest):
    @classmethod
    def prepare(cls):
        cls.played = PlayedServices()
        cls.outside.play = cls.played.answer

        name = "wm_accounts_ai_" + uuid.uuid4().hex[:12]
        cls.psql(cls.maintenance, f"create database {name} template template0 encoding 'UTF8'")
        cls.closing.append(lambda: cls.psql(cls.maintenance, f"drop database {name} with (force)"))
        cls.ai_database = cls.beside(name)

        public, internal = free_ports(2)
        cls.ai_url = f"http://127.0.0.1:{internal}"
        cls.ai_log = tempfile.NamedTemporaryFile(prefix="accounts-ai-", suffix=".log")
        cls.closing.append(cls.ai_log.close)
        cls.ai = subprocess.Popen([os.environ["WINDMILL_AI"]], cwd=REPOSITORY / "services/ai", stdout=cls.ai_log,
                                  stderr=subprocess.STDOUT, env={
            "PATH": os.environ["PATH"], "PGUSER": cls.psql(cls.maintenance, "select current_user"),
            "AI_ENVIRONMENT": "development", "AI_DATABASE_URL": cls.ai_database,
            "AI_PUBLIC_ADDRESS": f"127.0.0.1:{public}", "AI_INTERNAL_ADDRESS": f"127.0.0.1:{internal}",
            "AI_PASS_KEYS": "{}", "AI_CARRY_KEY": "A" * 43, "AI_FUNDING_SECRET": FUNDING,
            "AI_OPERATOR_SECRET": "an-operator-asks-the-ai-service-0123456789"})
        cls.closing.append(cls.stop_ai)
        cls.wait(cls.is_ai_ready, "the AI service serves")

    @classmethod
    def is_ai_ready(cls):
        if cls.ai.poll() is not None:
            raise AssertionError("the AI service ended before it served:\n" + Path(cls.ai_log.name).read_text()[-2000:])
        try:
            with urllib.request.urlopen(cls.ai_url + "/health", timeout=2) as answer:
                return answer.status == 200
        except OSError:
            return False

    @classmethod
    def stop_ai(cls):
        cls.ai.send_signal(signal.SIGTERM)
        try:
            cls.ai.wait(timeout=30)
        finally:
            cls.ai.kill()

    @classmethod
    def settings(cls, outside):
        return {"SUBSCRIPTIONS_PURCHASABLE_STORES": "app_store",
                "SUBSCRIPTIONS_INTERNAL_URL": outside, "SUBSCRIPTIONS_INTERNAL_TOKEN": "platform-reads-the-ledger-0123456789",
                "AI_INTERNAL_URL": cls.ai_url, "AI_FUNDING_SECRET": FUNDING}

    def grant(self, period):
        return self.psql(self.ai_database, "select account_id, source, plan, period_start, period_end, closed_at from ai_grants "
                                           f"where reference = '{period}'")

    def test_a_paid_month_is_granted_closed_by_its_refund_opened_again_and_closed_with_its_account(self):
        john = self.person()
        period = str(uuid.uuid4())
        self.played.tell(john.account, "started")
        month = self.played.tell(john.account, "period_recorded", period)["period"]
        granted = f"{john.account}|subscription|one|{month['start']}|{month['end']}|"
        self.wait(lambda: self.grant(period) == granted, "the month is granted")

        refunded_at = now()
        self.played.tell(john.account, "period_refunded", period, refunded_at, holds=False)
        self.wait(lambda: self.grant(period) == f"{granted}{refunded_at}", "the refund closes the grant")

        self.played.tell(john.account, "period_refund_reversed", period)
        self.wait(lambda: self.grant(period) == granted, "the grant is open again")

        self.sql(f"delete from users where id = '{john.account}'")
        self.wait(lambda: self.sql(f"select count(*) from period_grants where period_id = '{period}'") == "0",
                  "the erased account's grant is closed and forgotten here")
        self.assertRegex(self.grant(period), r"\|\d+$")
