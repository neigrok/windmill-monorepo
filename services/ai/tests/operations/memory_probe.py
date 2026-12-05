#!/usr/bin/env python3
import argparse
import concurrent.futures
import hashlib
import http.client
import http.server
import json
import math
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
import unittest
import uuid

import process_review


MIB = 1024 * 1024
HOLD = "memory-probe-hold"
IMAGE = "windmill-ai:memory-probe"


def read_bounds():
    bounds = {}
    for source in ("crates/server/src/config.rs", "crates/providers/src/lib.rs"):
        text = (process_review.ROOT / source).read_text()
        for name, factors in re.findall(r"^pub(?:\(crate\))? const (\w+): usize = ([\d *]+);$", text, re.MULTILINE):
            bounds[name] = math.prod(int(factor) for factor in factors.split(" * "))
    tiers = tomllib.loads((process_review.ROOT / "config/tiers.toml").read_text())
    bounds["output_ceiling"] = next(row["output_ceiling"] for row in tiers["rows"] if row["tier"] == "one")
    return bounds


BOUNDS = read_bounds()


def stream_bound(max_tokens):
    return min(max_tokens * BOUNDS["ANSWER_BYTES_PER_TOKEN"] + BOUNDS["ANSWER_BYTES_BASE"], BOUNDS["MAX_PROVIDER_RESPONSE"])


def content_bound(max_tokens):
    return min(max_tokens * BOUNDS["ANSWER_CONTENT_BYTES_PER_TOKEN"] + BOUNDS["ANSWER_CONTENT_BASE"], stream_bound(max_tokens))


def event(value):
    return ("event: " + value["type"] + "\ndata: " + json.dumps(value, separators=(",", ":")) + "\n\n").encode()


def delta(text):
    return event({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}})


def status(pid, field):
    line = next(line for line in Path("/proc/%d/status" % pid).read_text().splitlines() if line.startswith(field + ":"))
    return int(line.split()[1]) // 1024


class Provider(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if self.path.endswith("count_tokens"):
            data = b'{"input_tokens":10}'
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        max_tokens = json.loads(body)["max_tokens"]
        start = {"type": "text", "text": ""}
        head = event({"type": "message_start", "message": {"id": "msg_memory_probe", "role": "assistant", "content": [], "usage": {"input_tokens": 10, "output_tokens": 0, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}}})
        head += event({"type": "content_block_start", "index": 0, "content_block": start})
        tail = event({"type": "content_block_stop", "index": 0})
        tail += event({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": max_tokens}})
        tail += event({"type": "message_stop"})
        room = content_bound(max_tokens) - len(json.dumps(start, separators=(",", ":")))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        try:
            self.wfile.write(head)
            while room > 0:
                self.wfile.write(delta("x" * min(room, 32768)))
                room -= min(room, 32768)
            if HOLD.encode() in body:
                with self.server.lock:
                    self.server.holding += 1
                self.server.release.wait(300)
            self.wfile.write(tail)
        except (BrokenPipeError, ConnectionResetError):
            pass


class MemoryProbe(process_review.ProcessReview):
    def setUp(self):
        super().setUp()
        self.provider.shutdown()
        self.provider.server_close()
        self.provider = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Provider)
        for name in ("release", "count_release"):
            setattr(self.provider, name, threading.Event())
        self.provider.lock = threading.Lock()
        self.provider.holding = 0
        threading.Thread(target=self.provider.serve_forever, daemon=True).start()
        self.key = self.scratch / "probe.der"
        self.key.write_bytes(bytes.fromhex("302e020100300506032b657004220420" + "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60"))

    def pass_for(self, subject, plan=None):
        instant = int(time.time() * 1000)
        payload = {"aud": "ai", "env": "development", "iat": instant, "exp": instant + 600000, "sub": subject, "client": "web"}
        if plan:
            payload["plan"] = plan
        signed = "wm-pass.v1.test-rfc8032." + process_review.b64(json.dumps(payload, separators=(",", ":")).encode())
        source = self.scratch / ("pass-" + uuid.uuid4().hex)
        source.write_bytes(signed.encode())
        signature = subprocess.run(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", str(self.key), "-keyform", "DER", "-in", str(source)], capture_output=True, timeout=10, check=True).stdout
        source.unlink()
        return signed + "." + process_review.b64(signature)

    def funded(self, internal, account):
        instant = int(time.time() * 1000)
        grant = {"accountId": account, "plan": "one", "period": {"start": instant - 1000, "end": instant + 86400000}}
        self.assertEqual(self.request(internal, "/internal/v1/grants/" + account, "PUT", grant, process_review.FUNDING), (200, {"outcome": "ok"}))
        return self.pass_for({"account": account}, "one")

    def text(self, public, caller, token, held, max_tokens=BOUNDS["output_ceiling"]):
        request = {"model": "small", "system": [HOLD if held else "memory probe"], "messages": [{"role": "user", "parts": [{"text": "memory probe"}]}], "output": {"maxTokens": max_tokens}, "cache": False}
        return self.request(public, "/v1/calls/" + caller + "/text", "PUT", request, token, timeout=300)

    def fill_pictures(self, public):
        per_principal = BOUNDS["PICTURES_PER_PRINCIPAL"] // BOUNDS["MAX_PICTURE"]
        principals = BOUNDS["PICTURES_TOTAL"] // BOUNDS["PICTURES_PER_PRINCIPAL"] + 2
        picture = b"\x89PNG\r\n\x1a\n" + bytes(range(256)) * ((BOUNDS["MAX_PICTURE"] - 4096) // 256)

        def upload(index):
            token = self.pass_for({"installation": "memory-probe-pictures-%02d" % index})
            answers = []
            for number in range(per_principal):
                connection = http.client.HTTPConnection("127.0.0.1", public, timeout=60)
                try:
                    connection.request("PUT", "/v1/pictures/memory-probe-picture-%02d-%d" % (index, number), picture, {"Authorization": "Bearer " + token, "Content-Type": "image/png"})
                    with connection.getresponse() as response:
                        response.read()
                        answers.append(response.status)
                finally:
                    connection.close()
            return answers

        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
            answers = list(pool.map(upload, range(principals)))
        self.assertEqual(answers, [[204] * per_principal] * principals)
        return principals * per_principal, len(picture)

    def fill_lingering(self, public, internal):
        count = BOUNDS["LINGER_TOTAL"] // (3 * content_bound(BOUNDS["output_ceiling"])) + 2
        answers = []
        for index in range(count):
            account = "memory-probe-linger-%02d" % index
            answered, events = self.text(public, account + "-call", self.funded(internal, account), False)
            answers.append((answered, "event: ended" in events))
        self.assertEqual({answered for answered, _ in answers}, {200})
        return count, sum(ended for _, ended in answers)

    def hold_bodies(self, public, held):
        per_principal = BOUNDS["ARRIVING_SHARE"] // BOUNDS["MAX_TEXT_BODY"]
        count = BOUNDS["ARRIVING_BYTES"] // BOUNDS["MAX_TEXT_BODY"]
        body = b"x" * BOUNDS["MAX_TEXT_BODY"]
        tokens = [self.pass_for({"installation": "memory-probe-bodies-%02d" % index}) for index in range(count // per_principal + 1)]

        def send(index, data):
            connection = socket.create_connection(("127.0.0.1", public), timeout=60)
            held.append(connection)
            connection.sendall(("PUT /v1/calls/memory-probe-body-call-%03d/text HTTP/1.1\r\nHost: probe\r\nAuthorization: Bearer %s\r\nContent-Type: application/json\r\nContent-Length: %d\r\n\r\n" % (index, tokens[index // per_principal], len(body))).encode())
            connection.sendall(data)
            return connection

        for index in range(count):
            send(index, body[:-1])
        time.sleep(2)
        refused = send(count, body[:65536]).recv(4096).split(b"\r\n", 1)[0]
        self.assertEqual(refused, b"HTTP/1.1 503 Service Unavailable")
        return count, len(body) - 1

    def refusals(self, reason):
        time.sleep(1.5)
        lines = [json.loads(line) for line in self.logs[0].read_text().splitlines() if '"request.refused"' in line]
        return sum(line["count"] for line in lines if (line.get("code"), line.get("reason")) == ("busy", reason))

    def test_the_bounds_full_with_answers_in_flight_up_to_their_total(self):
        process, public, internal = self.start()
        rss = lambda: status(process.pid, "VmRSS")
        resident = {}
        pictures = self.fill_pictures(public)
        resident["pictures"] = rss()
        lingering = self.fill_lingering(public, internal)
        resident["lingering"] = rss()
        ceiling = content_bound(BOUNDS["output_ceiling"])
        rest = (BOUNDS["ANSWERS_TOTAL"] % ceiling - BOUNDS["ANSWER_CONTENT_BASE"]) // BOUNDS["ANSWER_CONTENT_BYTES_PER_TOKEN"]
        sizes = [BOUNDS["output_ceiling"]] * (BOUNDS["ANSWERS_TOTAL"] // ceiling) + ([rest] if rest > 0 else [])
        count = len(sizes)
        tokens = [self.funded(internal, "memory-probe-answer-%02d" % index) for index in range(count + 1)]
        bodies = []
        with concurrent.futures.ThreadPoolExecutor(max_workers=max(count, 1)) as pool:
            try:
                calls = [pool.submit(self.text, public, "memory-probe-answer-%02d-call" % index, tokens[index], True, size) for index, size in enumerate(sizes)]
                process_review.wait_for(lambda: self.provider.holding == count, 120)
                past = self.text(public, "memory-probe-answer-past-call", tokens[count], True)
                resident["answers held"] = rss()
                held_bodies = self.hold_bodies(public, bodies)
                resident["bodies"] = rss()
            finally:
                self.provider.release.set()
            answers = [call.result(timeout=300) for call in calls]
        resident["answers read"] = rss()
        peak = status(process.pid, "VmHWM")
        for connection in bodies:
            connection.close()
        summary = {
            "VmHWM": peak,
            "VmRSS": resident,
            "pictures": {"held": pictures[0], "bytes": pictures[1]},
            "lingering": {"answers": lingering[0], "ended": lingering[1], "bytes": content_bound(BOUNDS["output_ceiling"])},
            "bodies": {"held": held_bodies[0], "bytes": held_bodies[1]},
            "answers in flight": {"held": count, "bytes": sum(map(content_bound, sizes)), "ANSWERS_TOTAL": BOUNDS["ANSWERS_TOTAL"]},
        }
        print("memory-probe " + json.dumps(summary), flush=True)
        self.assertEqual(past, (503, {"code": "busy", "allowance": None}))
        self.assertEqual([answered for answered, _ in answers], [200] * count)
        self.assertEqual((self.refusals("answers"), self.refusals("bodies")), (1, 1))
        self.assertEqual(self.reports(), [])


def in_docker(runs):
    subprocess.run(["docker", "build", "-t", IMAGE, str(process_review.ROOT)], check=True, timeout=1800)
    tools = "FROM %s\nUSER root\nRUN apt-get update && apt-get install -y --no-install-recommends python3 postgresql openssl && rm -rf /var/lib/apt/lists/*\nUSER windmill-ai\n" % IMAGE
    subprocess.run(["docker", "build", "-t", IMAGE + "-tools", "-"], input=tools.encode(), check=True, timeout=1800)
    start = ("bin=$(echo /usr/lib/postgresql/*/bin) && $bin/initdb -D /tmp/pg -U probe -A trust >/dev/null"
             " && $bin/pg_ctl -D /tmp/pg -o '-k /tmp -p 5432 -c listen_addresses=127.0.0.1' -l /tmp/pg.log -w start >/dev/null"
             " && AI_TEST_DATABASE_URL=postgresql://probe@127.0.0.1:5432/postgres exec python3 /probe/tests/operations/memory_probe.py --binary /usr/local/bin/windmill-ai")
    peaks = []
    for run in range(runs):
        finished = subprocess.run(["docker", "run", "--rm", "-v", str(process_review.ROOT) + ":/probe:ro", IMAGE + "-tools", "sh", "-c", start], capture_output=True, text=True, timeout=900)
        print(finished.stdout + finished.stderr, flush=True)
        if finished.returncode != 0:
            sys.exit("memory probe run %d failed" % (run + 1))
        summary = json.loads(next(line for line in finished.stdout.splitlines() if line.startswith("memory-probe ")).split(" ", 1)[1])
        peaks.append(summary["VmHWM"])
    print("VmHWM over %d runs: %s MiB; highest %d MiB" % (runs, ", ".join(map(str, peaks)), max(peaks)), flush=True)


def main():
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--binary")
    mode.add_argument("--docker", type=int, metavar="RUNS")
    arguments = parser.parse_args()
    if arguments.docker:
        in_docker(arguments.docker)
        return
    if not Path("/proc/self/status").exists():
        parser.error("the probe reads VmHWM from /proc; on another system run it with --docker")
    if not process_review.SOURCE:
        parser.error("AI_TEST_DATABASE_URL must name a disposable PostgreSQL cluster")
    with tempfile.TemporaryDirectory(prefix="wm-ai-memory-") as scratch:
        process_review.SUITE_SCRATCH = scratch
        pinned_binary = Path(scratch) / "windmill-ai"
        shutil.copy2(Path(arguments.binary).resolve(), pinned_binary)
        process_review.BINARY = str(pinned_binary)
        print("AI memory probe binary SHA256: " + hashlib.sha256(pinned_binary.read_bytes()).hexdigest(), flush=True)
        probe = MemoryProbe("test_the_bounds_full_with_answers_in_flight_up_to_their_total")
        outcome = unittest.TextTestRunner(verbosity=2).run(probe)
        sys.exit(0 if outcome.wasSuccessful() else 1)


if __name__ == "__main__":
    main()
