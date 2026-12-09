#!/usr/bin/env python3
from decimal import Decimal
from pathlib import Path
import math
import os
import re
import subprocess
import tempfile
import textwrap
import tomllib
import unittest


class AiInfrastructureTest(unittest.TestCase):
    def test_deploy_render_refuses_missing_and_malformed_secrets_without_disclosing_them(self):
        root = Path(__file__).resolve().parents[3]
        workflow = (root / ".github/workflows/deploy.yml").read_text()
        start = workflow.index("          missing=\n")
        guard = textwrap.dedent(workflow[start:workflow.index('          if [ "$AI_INSTALLATIONS_ENABLED"', start)])
        environment = {**os.environ, **{key: "configured" for key in
            ("DOMAIN_APP", "DOMAIN_API", "ACME_EMAIL", "POSTGRES_PASSWORD", "RESEND_FROM", "CF_IPS")},
            "SUBSCRIPTIONS_DB_PASSWORD": "a" * 64, "SUBSCRIPTIONS_INTERNAL_TOKEN": "", "ANALYTICS_DB_PASSWORD": "",
            "AI_DB_PASSWORD": "c" * 64, "AI_PASS_KEYS": "{}",
            "AI_CARRY_KEY": "A" * 43, "AI_FUNDING_SECRET": "f" * 32, "AI_OPERATOR_SECRET": "o" * 32}
        for key in ("AI_DB_PASSWORD", "AI_CARRY_KEY", "AI_FUNDING_SECRET", "AI_OPERATOR_SECRET"):
            result = subprocess.run(["bash", "-euo", "pipefail", "-c", guard],
                env={**environment, key: ""}, capture_output=True, text=True, timeout=5)
            self.assertEqual((result.returncode, result.stdout, result.stderr), (1,
                "Refusing to render — these required values are unset: " + key + "\n"
                "Set them (variables for the domains/email/sender, the database passwords and AI service secrets) and re-run.\n"
                "(CF_IPS is not configured anywhere — if it is listed, both the live fetch and the compose fallback came back empty.)\n", ""))
        for changes in ({"AI_CARRY_KEY": "PRIVATE_CARRY_CANARY"},
                        {"AI_OPERATOR_SECRET": "f" * 32},
                        {"AI_READER_SECRET": "o" * 32},
                        {"AI_READER_SECRET": "A" * 43},
                        {"AI_READER_SECRET": "PRIVATE_READER_CANARY"},
                        {"AI_PASS_KEYS": '{"test-private":"' + "A" * 43 + '"}'},
                        {"AI_ANTHROPIC_KEY": "PRIVATE_PROVIDER_CANARY\ninjected=true"},
                        {"AI_OPENAI_KEY": "PRIVATE_PROVIDER_$CANARY"}):
            result = subprocess.run(["bash", "-euo", "pipefail", "-c", guard],
                env={**environment, **changes}, capture_output=True, text=True, timeout=5)
            self.assertEqual((result.returncode, result.stdout, result.stderr), (1, "",
                "Refusing to render — AI database, carry, public keys or internal secrets are invalid.\n"))
        for reader in ("", "r" * 32):
            result = subprocess.run(["bash", "-euo", "pipefail", "-c", guard],
                env={**environment, "AI_READER_SECRET": reader}, capture_output=True, text=True, timeout=5)
            self.assertEqual((result.returncode, result.stdout, result.stderr), (0, "", ""))

    def test_dependency_rule_rejects_normal_and_build_edges_including_renames(self):
        root = Path(__file__).resolve().parents[3]
        script = root / "services/ai/check-dependencies.sh"
        with tempfile.TemporaryDirectory(prefix="ai-dependency-rule-") as directory:
            workspace = Path(directory)
            (workspace / "Cargo.toml").write_text('[workspace]\nmembers = ["domain", "providers", "storage", "server"]\nresolver = "3"\n')
            for name in ("domain", "providers", "storage", "server"):
                crate = workspace / name
                (crate / "src").mkdir(parents=True)
                (crate / "src/lib.rs").write_text("")
                (crate / "Cargo.toml").write_text(f'[package]\nname = "ai-{name}"\nversion = "0.1.0"\nedition = "2024"\n')
            environment = {**os.environ, "RUSTUP_TOOLCHAIN": "1.99.1"}
            for source, target, kind in (("providers", "domain", "dependencies"), ("domain", "storage", "dependencies"), ("providers", "storage", "build-dependencies"), ("storage", "providers", "dependencies"), ("server", "providers", "dependencies")):
                manifest = workspace / source / "Cargo.toml"
                original = manifest.read_text()
                manifest.write_text(original + f'\n[{kind}]\nrenamed = {{ package = "ai-{target}", path = "../{target}" }}\n')
                result = subprocess.run(["bash", str(script), str(workspace)], env=environment, capture_output=True, text=True, timeout=30)
                manifest.write_text(original)
                allowed = target == "domain" or source == "server"
                self.assertEqual(result.returncode, 0 if allowed else 1, result.stderr)
                if not allowed:
                    self.assertIn(f"FAIL AI dependency rule: ai-{source} -> ai-{target}", result.stderr)

    def test_the_funding_secret_reaches_the_ai_service_and_the_server_alone_and_the_server_its_internal_listener(self):
        root = Path(__file__).resolve().parents[3]
        compose = (root / "backend/deploy/docker-compose.yml").read_text()
        services = compose.split("\nservices:\n", 1)[1].split("\nnetworks:\n", 1)[0]
        blocks = dict(re.findall(r"^  ([a-z][a-z0-9-]*):\n((?:(?:    .*)?\n)*)", services, re.MULTILINE))
        carrying = lambda key: sorted(name for name, block in blocks.items() if re.search(rf"^      {key}:", block, re.MULTILINE))
        self.assertEqual(carrying("AI_FUNDING_SECRET"), ["ai", "server"])
        self.assertEqual(carrying("AI_OPERATOR_SECRET"), ["ai"])
        self.assertEqual(carrying("AI_INTERNAL_URL"), ["analytics", "server"])
        self.assertIn("      AI_FUNDING_SECRET: ${AI_FUNDING_SECRET:-}\n", blocks["server"])
        self.assertIn("      AI_FUNDING_SECRET: ${AI_FUNDING_SECRET:-}\n", blocks["ai"])
        # The URL arrives only with the secret, so the server never starts with one of the pair.
        self.assertIn("      AI_INTERNAL_URL: ${AI_FUNDING_SECRET:+http://ai:8085}\n", blocks["server"])
        self.assertIn("      AI_INTERNAL_ADDRESS: 0.0.0.0:8085\n", blocks["ai"])
        self.assertNotIn("\n    networks:", blocks["ai"])
        self.assertIn("\n    networks:\n      - default\n", blocks["server"])
        for value, rendered in (("", ""), ("f" * 32, "http://ai:8085")):
            result = subprocess.run(["bash", "-c", 'printf %s "${AI_FUNDING_SECRET:+http://ai:8085}"'],
                env={"AI_FUNDING_SECRET": value}, capture_output=True, text=True, timeout=5)
            self.assertEqual(result.stdout, rendered)

    def test_the_reader_secret_reaches_the_ai_service_and_the_analytics_service_alone_and_analytics_the_internal_listener(self):
        root = Path(__file__).resolve().parents[3]
        compose = (root / "backend/deploy/docker-compose.yml").read_text()
        services = compose.split("\nservices:\n", 1)[1].split("\nnetworks:\n", 1)[0]
        blocks = dict(re.findall(r"^  ([a-z][a-z0-9-]*):\n((?:(?:    .*)?\n)*)", services, re.MULTILINE))
        carrying = lambda key: sorted(name for name, block in blocks.items() if re.search(rf"^      {key}:", block, re.MULTILINE))
        self.assertEqual(carrying("AI_READER_SECRET"), ["ai", "analytics"])
        self.assertIn("      AI_READER_SECRET: ${AI_READER_SECRET:-}\n", blocks["ai"])
        self.assertIn("      AI_READER_SECRET: ${AI_READER_SECRET:-}\n", blocks["analytics"])
        # The URL arrives only with the secret, so the analytics service never starts with one of the pair (INV-2: it
        # holds the reader secret alone, never the funding or operator one).
        self.assertIn("      AI_INTERNAL_URL: ${AI_READER_SECRET:+http://ai:8085}\n", blocks["analytics"])
        self.assertEqual([name for name in ("AI_FUNDING_SECRET", "AI_OPERATOR_SECRET") if name in blocks["analytics"]], [])
        # On default alone, which the AI service's internal listener is on too, and never on internal-doors (INV-1).
        self.assertNotIn("\n    networks:", blocks["analytics"])
        self.assertNotIn("\n    ports:", blocks["analytics"])
        for value, rendered in (("", ""), ("r" * 32, "http://ai:8085")):
            result = subprocess.run(["bash", "-c", 'printf %s "${AI_READER_SECRET:+http://ai:8085}"'],
                env={"AI_READER_SECRET": value}, capture_output=True, text=True, timeout=5)
            self.assertEqual(result.stdout, rendered)

    def test_the_backends_period_amount_is_the_one_tiers_amount_while_both_ledgers_fund_a_paid_period(self):
        # Owner ruling 2026-11-28: every default of AI_ONE_PERIOD_USD is the tier table's `one` amount, both read as text.
        root = Path(__file__).resolve().parents[3]
        tiers = tomllib.loads((root / "services/ai/config/tiers.toml").read_text())
        one = Decimal(next(row["amount"] for row in tiers["rows"] if row["tier"] == "one"))
        nanos = re.search(r"long long paidPeriodNanos = ([0-9']+);",
                          (root / "backend/platform/domain/AiBudget.h").read_text())[1].replace("'", "")
        # main.cpp reads the variable with AiBudgetLimits' default as its fallback, never a number of its own.
        fallback = re.search(r'readUsd\("AI_ONE_PERIOD_USD", ([^)]+)\)', (root / "backend/platform/infra/main.cpp").read_text())[1]
        self.assertEqual(fallback, "aiLimits.paidPeriodNanos")
        defaults = {
            "AiBudgetLimits::paidPeriodNanos": Decimal(nanos) / Decimal(1_000_000_000),
            "docker-compose.yml": Decimal(re.search(r"AI_ONE_PERIOD_USD: \$\{AI_ONE_PERIOD_USD:-([0-9.]+)\}",
                (root / "backend/deploy/docker-compose.yml").read_text())[1]),
            "deploy.yml": Decimal(re.search(r"AI_ONE_PERIOD_USD: \$\{\{ vars\.AI_ONE_PERIOD_USD \|\| '([0-9.]+)' \}\}",
                (root / ".github/workflows/deploy.yml").read_text())[1]),
            "deploy/.env.example": Decimal(re.search(r"^AI_ONE_PERIOD_USD=([0-9.]+)$",
                (root / "backend/deploy/.env.example").read_text(), re.MULTILINE)[1]),
            ".env.example": Decimal(re.search(r"^AI_ONE_PERIOD_USD=([0-9.]+)$",
                (root / "backend/.env.example").read_text(), re.MULTILINE)[1]),
        }
        self.assertEqual(defaults, {name: one for name in defaults})

    def test_container_grace_covers_service_drain_and_provider_timeout(self):
        root = Path(__file__).resolve().parents[3]
        compose = re.split(r"\n  (?! )",
                           (root / "backend/deploy/docker-compose.yml").read_text().split("\n  ai:\n", 1)[1], maxsplit=1)[0]
        config = (root / "services/ai/crates/server/src/config.rs").read_text()
        grace = int(re.search(r"stop_grace_period: (\d+)s", compose)[1])
        drain = int(re.search(r"pub const DRAIN: Duration = Duration::from_secs\((\d+)\)", config)[1])
        timeout = int(re.search(r"pub const CALL_TIMEOUT: Duration = Duration::from_secs\((\d+)\)", config)[1])
        self.assertGreater(grace, drain)
        self.assertGreater(drain, timeout)
        self.assertEqual((grace, drain, timeout), (720, 660, 600))
        self.assertIn("read_only: true", compose)
        self.assertNotIn("\n    ports:", compose)
        self.assertIn("core:\n        soft: 0\n        hard: 0", compose)
        dockerfile = (root / "services/ai/Dockerfile").read_text()
        self.assertIn("FROM rust:1.99.1-slim-trixie", dockerfile)
        self.assertIn("USER windmill-ai", dockerfile)
        self.assertIn("--bin windmill-ai", dockerfile)

    def test_the_containers_memory_limit_stands_against_the_bounds_it_was_measured_at(self):
        root = Path(__file__).resolve().parents[3]
        compose = re.split(r"\n  (?! )",
                           (root / "backend/deploy/docker-compose.yml").read_text().split("\n  ai:\n", 1)[1], maxsplit=1)[0]
        bounds = {}
        for source, names in (("services/ai/crates/server/src/config.rs",
                               ("ARRIVING_BYTES", "ARRIVING_SHARE", "LINGER_TOTAL", "LINGER_PER_PRINCIPAL",
                                "PICTURES_TOTAL", "CALLS_IN_FLIGHT_MAX", "LIVE_SESSIONS_MAX", "ANSWERS_TOTAL")),
                              ("services/ai/crates/providers/src/lib.rs",
                               ("MAX_PROVIDER_RESPONSE", "ANSWER_BYTES_PER_TOKEN", "ANSWER_BYTES_BASE",
                                "ANSWER_CONTENT_BYTES_PER_TOKEN", "ANSWER_CONTENT_BASE"))):
            text = (root / source).read_text()
            for name in names:
                factors = re.search(rf"^pub(?:\(crate\))? const {name}: usize = ([\d *]+);$", text, re.MULTILINE)[1]
                bounds[name] = math.prod(int(factor) for factor in factors.split(" * "))
        tiers = tomllib.loads((root / "services/ai/config/tiers.toml").read_text())
        ceilings = {row["tier"]: row["output_ceiling"] for row in tiers["rows"]}
        ceilings["background"] = tiers["background"]["output_ceiling"]
        limit = int(re.search(r"^    mem_limit: (\d+)m$", compose, re.MULTILINE)[1])
        mib = 1024 * 1024
        self.assertEqual((bounds, ceilings, limit), (
            {"ARRIVING_BYTES": 128 * mib, "ARRIVING_SHARE": 16 * mib, "LINGER_TOTAL": 256 * mib,
             "LINGER_PER_PRINCIPAL": 16 * mib, "PICTURES_TOTAL": 256 * mib, "CALLS_IN_FLIGHT_MAX": 256,
             "LIVE_SESSIONS_MAX": 64, "ANSWERS_TOTAL": 24 * mib, "MAX_PROVIDER_RESPONSE": 16 * mib,
             "ANSWER_BYTES_PER_TOKEN": 256, "ANSWER_BYTES_BASE": 64 * 1024,
             "ANSWER_CONTENT_BYTES_PER_TOKEN": 32, "ANSWER_CONTENT_BASE": 16 * 1024},
            {"anonymous": 2000, "free": 16000, "one": 16000, "background": 16000}, 1280),
            "the limit is measured again with the bounds, as services/ai/RUNBOOK.md, Memory limit, describes")


if __name__ == "__main__":
    unittest.main()
