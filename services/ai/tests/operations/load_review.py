#!/usr/bin/env python3
import argparse
import asyncio
import concurrent.futures
import hashlib
import json
import multiprocessing
from pathlib import Path
import queue
import re
import resource
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import unittest
import uuid

import process_review


CONNECTIONS = 1000
PRINCIPALS = 20000
VISITORS = 64
SWEEP = 1.0
SAMPLES = 20
SLACK = 0.002
ROTATION = 60.0


def allowance_read(token):
    return ("GET /v1/allowance HTTP/1.1\r\nHost: fixture\r\nAuthorization: Bearer " + token + "\r\n\r\n").encode()


async def answer(reader, writer, request):
    writer.write(request)
    await writer.drain()
    head = await reader.readuntil(b"\r\n\r\n")
    length = int(re.search(rb"content-length: *(\d+)", head, re.IGNORECASE).group(1))
    await reader.readexactly(length)
    return int(head.split(b" ", 2)[1])


async def visit(public, tokens, answers, again=None):
    reader, writer = await asyncio.open_connection("127.0.0.1", public)
    try:
        while True:
            began = time.monotonic()
            for token in tokens:
                status = await answer(reader, writer, allowance_read(token))
                answers[status] = answers.get(status, 0) + 1
            if again is None or not again.is_set():
                return
            await asyncio.sleep(max(0, began + SWEEP - time.monotonic()))
    finally:
        writer.close()


async def hammer(public, token, stop, answers):
    reader, writer = await asyncio.open_connection("127.0.0.1", public)
    request = allowance_read(token)
    try:
        while not stop.is_set():
            status = await answer(reader, writer, request)
            answers[status] = answers.get(status, 0) + 1
    except (OSError, asyncio.IncompleteReadError):
        answers["dropped"] = answers.get("dropped", 0) + 1
    finally:
        writer.close()


def attack(public, hammering, spread, stop, opened, answered, revisited, outcome):
    async def run():
        visits, revisits, answers = {}, {}, {}
        await asyncio.gather(*(visit(public, spread[index::VISITORS], visits) for index in range(VISITORS)))
        attacking, hammer_stop = asyncio.Event(), asyncio.Event()
        attacking.set()
        tasks = [asyncio.create_task(hammer(public, hammering, hammer_stop, answers)) for _ in range(CONNECTIONS)]
        tasks += [asyncio.create_task(visit(public, spread[index::VISITORS], revisits, attacking)) for index in range(VISITORS)]
        opened.set()
        while not stop.is_set():
            answered.value = sum(value for key, value in answers.items() if key != "dropped")
            revisited.value = sum(revisits.values())
            await asyncio.sleep(0.05)
        attacking.clear()
        hammer_stop.set()
        await asyncio.wait(tasks, timeout=30)
        outcome.put({"visits": visits, "revisits": revisits, "hammer": answers})
    asyncio.run(run())


class LoadReview(process_review.ProcessReview):
    def installation_passes(self, count):
        key = self.scratch / "spread.der"
        key.write_bytes(bytes.fromhex("302e020100300506032b657004220420" + "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60"))
        instant = int(time.time() * 1000)

        def sign(index):
            payload = {"aud": "ai", "env": "development", "iat": instant, "exp": instant + 600000, "sub": {"installation": "load-spread-%d" % index}, "client": "web"}
            signed = "wm-pass.v1.test-rfc8032." + process_review.b64(json.dumps(payload, separators=(",", ":")).encode())
            source = self.scratch / ("spread-%d" % index)
            source.write_bytes(signed.encode())
            signature = subprocess.run(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", str(key), "-keyform", "DER", "-in", str(source)], capture_output=True, timeout=10, check=True).stdout
            source.unlink()
            return signed + "." + process_review.b64(signature)

        with concurrent.futures.ThreadPoolExecutor(max_workers=16) as pool:
            return list(pool.map(sign, range(count)))

    def honest(self, public, token, bound=(float("inf"), float("inf"))):
        allowance, text, refused = [], [], []
        while len(allowance) < SAMPLES and not refused:
            started = time.monotonic()
            status, _ = self.request(public, "/v1/allowance", token=token, timeout=60)
            allowance.append(time.monotonic() - started)
            if status != 200:
                refused.append(("allowance", status))
            caller = "honest-" + uuid.uuid4().hex
            started = time.monotonic()
            status, events = self.request(public, "/v1/calls/" + caller + "/text", "PUT", {"model": "small", "messages": [{"role": "user", "parts": [{"text": "fixture"}]}], "output": {"maxTokens": 20}, "cache": False}, token, timeout=60)
            text.append(time.monotonic() - started)
            if status != 200 or "event: ended" not in events:
                refused.append(("text", status))
            if sum(seconds > bound[0] for seconds in allowance) > SAMPLES // 2 or sum(seconds > bound[1] for seconds in text) > SAMPLES // 2:
                break
        return statistics.median(allowance), statistics.median(text), refused

    def test_a_pass_hammering_among_many_principals_leaves_an_honest_caller_near_its_idle_latency(self):
        self.provider.release.set()
        honest = self.token
        self.account = "load-hammer"
        hammering = self.sign()
        spread = self.installation_passes(PRINCIPALS)
        launched = time.monotonic()
        _, public, _ = self.start()
        idle = self.honest(public, honest)
        self.assertEqual(idle[2], [], "the honest caller was refused while idle")
        bound = tuple(max(2 * seconds, seconds + SLACK) for seconds in idle[:2])
        context = multiprocessing.get_context("spawn")
        stop, opened, outcome = context.Event(), context.Event(), context.Queue()
        answered, revisited = context.RawValue("q", 0), context.RawValue("q", 0)
        attacker = context.Process(target=attack, args=(public, hammering, spread, stop, opened, answered, revisited, outcome), daemon=True)
        attacker.start()
        try:
            self.assertTrue(opened.wait(150), "the attacker did not reach its hammering connections")
            time.sleep(3)
            before = answered.value, revisited.value, time.monotonic() - launched
            loaded = self.honest(public, honest, bound)
            during = answered.value - before[0], revisited.value - before[1], time.monotonic() - launched
        finally:
            stop.set()
            try:
                answers = outcome.get(timeout=60)
            except queue.Empty:
                answers = {}
            attacker.join(60)
            if attacker.is_alive():
                attacker.kill()
        print("idle medians: allowance %.4f s, text %.4f s; bounds %.4f s, %.4f s" % (idle[:2] + bound), flush=True)
        print("loaded medians: allowance %.4f s, text %.4f s, refused %s" % loaded, flush=True)
        print("measured from %.1f s to %.1f s after launch; the rate counters rotate first at %.0f s at the earliest" % (before[2], during[2], ROTATION), flush=True)
        print("attacker answers %s; %d hammering and %d revisits while the honest caller was measured" % (answers, during[0], during[1]), flush=True)
        self.assertEqual(answers.get("visits"), {200: PRINCIPALS})
        self.assertEqual(set(answers.get("revisits", {})), {200}, "a revisit of the spread was refused")
        self.assertGreater(during[1], 0, "no revisit landed while the honest caller was measured")
        self.assertEqual(loaded[2], [], "the honest caller was refused under load")
        self.assertLessEqual(loaded[0], bound[0], "allowance read slowed past its bound")
        self.assertLessEqual(loaded[1], bound[1], "text call slowed past its bound")
        self.assertLess(during[2], ROTATION, "the measurement ran past the rate counters' first rotation, which retires the spread")


def main():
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
        review = LoadReview("test_a_pass_hammering_among_many_principals_leaves_an_honest_caller_near_its_idle_latency")
        outcome = unittest.TextTestRunner(verbosity=2).run(review)
        sys.exit(0 if outcome.wasSuccessful() else 1)


if __name__ == "__main__":
    main()
