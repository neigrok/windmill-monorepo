#!/usr/bin/env python3
import argparse
import asyncio
import hashlib
import http.client
from pathlib import Path
import re
import resource
import shutil
import statistics
import sys
import tempfile
import threading
import time
import unittest
import uuid

import process_review


CONNECTIONS = 1000
SAMPLES = 20


async def hammer(public, token, stop, answers):
    reader, writer = await asyncio.open_connection("127.0.0.1", public)
    request = ("GET /v1/allowance HTTP/1.1\r\nHost: fixture\r\nAuthorization: Bearer " + token + "\r\n\r\n").encode()
    try:
        while not stop.is_set():
            writer.write(request)
            await writer.drain()
            head = await reader.readuntil(b"\r\n\r\n")
            status = int(head.split(b" ", 2)[1])
            length = int(re.search(rb"content-length: *(\d+)", head, re.IGNORECASE).group(1))
            await reader.readexactly(length)
            answers[status] = answers.get(status, 0) + 1
    except (OSError, asyncio.IncompleteReadError):
        answers["dropped"] = answers.get("dropped", 0) + 1
    finally:
        writer.close()


def flood(public, token, stop, answers, opened):
    async def run():
        loop_stop = asyncio.Event()
        tasks = [asyncio.create_task(hammer(public, token, loop_stop, answers)) for _ in range(CONNECTIONS)]
        opened.set()
        while not stop.is_set():
            await asyncio.sleep(0.05)
        loop_stop.set()
        await asyncio.wait(tasks, timeout=30)
    asyncio.run(run())


class LoadReview(process_review.ProcessReview):
    def honest(self, public, token):
        allowance, text = [], []
        for _ in range(SAMPLES):
            started = time.monotonic()
            status, value = self.request(public, "/v1/allowance", token=token, timeout=60)
            allowance.append(time.monotonic() - started)
            self.assertEqual((status, value["code"]), (200, "ok"))
            caller = "honest-" + uuid.uuid4().hex
            started = time.monotonic()
            status, events = self.request(public, "/v1/calls/" + caller + "/text", "PUT", {"model": "small", "messages": [{"role": "user", "parts": [{"text": "fixture"}]}], "output": {"maxTokens": 20}, "cache": False}, token, timeout=60)
            text.append(time.monotonic() - started)
            self.assertEqual(status, 200)
            self.assertIn("event: ended", events)
        return statistics.median(allowance), statistics.median(text)

    def test_one_pass_hammering_allowance_leaves_an_honest_caller_within_twice_idle(self):
        self.provider.release.set()
        _, public, _ = self.start()
        honest = self.token
        self.account = "load-hammer"
        hammering = self.sign()
        idle = self.honest(public, honest)
        stop, opened, answers = threading.Event(), threading.Event(), {}
        attacker = threading.Thread(target=flood, args=(public, hammering, stop, answers, opened), daemon=True)
        attacker.start()
        try:
            self.assertTrue(opened.wait(30))
            time.sleep(3)
            before = sum(value for key, value in answers.items() if key != "dropped")
            loaded = self.honest(public, honest)
            during = sum(value for key, value in answers.items() if key != "dropped") - before
        finally:
            stop.set()
            attacker.join(60)
        print("idle medians: allowance %.4f s, text %.4f s" % idle, flush=True)
        print("loaded medians: allowance %.4f s, text %.4f s" % loaded, flush=True)
        print("attacker answers %s, %d while the honest caller was measured" % (answers, during), flush=True)
        self.assertLessEqual(loaded[0], 2 * idle[0], "allowance read slowed past twice its idle latency")
        self.assertLessEqual(loaded[1], 2 * idle[1], "text call slowed past twice its idle latency")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True)
    arguments = parser.parse_args()
    if not process_review.SOURCE:
        parser.error("AI_TEST_DATABASE_URL must name a disposable PostgreSQL cluster")
    soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    wanted = 4 * CONNECTIONS
    if soft < wanted:
        resource.setrlimit(resource.RLIMIT_NOFILE, (min(wanted, hard), hard))
    with tempfile.TemporaryDirectory(prefix="wm-ai-load-") as scratch:
        process_review.SUITE_SCRATCH = scratch
        pinned_binary = Path(scratch) / "windmill-ai"
        shutil.copy2(Path(arguments.binary).resolve(), pinned_binary)
        process_review.BINARY = str(pinned_binary)
        print("AI load binary SHA256: " + hashlib.sha256(pinned_binary.read_bytes()).hexdigest(), flush=True)
        review = LoadReview("test_one_pass_hammering_allowance_leaves_an_honest_caller_within_twice_idle")
        outcome = unittest.TextTestRunner(verbosity=2).run(review)
        sys.exit(0 if outcome.wasSuccessful() else 1)
