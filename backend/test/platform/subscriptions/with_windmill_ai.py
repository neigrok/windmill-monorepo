#!/usr/bin/env python3
# Runs a command beside a windmill-ai of its own (services/ai): the service started on loopback over the database it is
# given, which it migrates as it starts, with test secrets; the command handed its grants door and database as
# WM_AI_GRANTS_URL, WM_AI_FUNDING_SECRET and WM_AI_DATABASE_URL; then the service stopped. The run fails with the
# command, and the service's log is printed when it does. RUNNING.md §7 runs the period grants suite through it.
import argparse
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request

SERVICE = Path(__file__).resolve().parents[4] / "services" / "ai"
FUNDING = "period-grants-test-funding-secret-0000"
OPERATOR = "period-grants-test-operator-secret-000"
READY_SECONDS = 30
STOP_SECONDS = 15


def free_port():
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


def ready(service, internal):
    deadline = time.monotonic() + READY_SECONDS
    while time.monotonic() < deadline and service.poll() is None:
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{internal}/health", timeout=2) as answer:
                if answer.status == 200:
                    return True
        except OSError:
            time.sleep(0.1)
    return False


def main():
    parser = argparse.ArgumentParser(description="Run a command beside a windmill-ai of its own.")
    parser.add_argument("--binary", required=True, help="a windmill-ai built from services/ai")
    parser.add_argument("--database", required=True, help="the service's own database, never the backend's")
    parser.add_argument("--service", default=str(SERVICE), help="the services/ai whose config/ the service reads")
    parser.add_argument("--public-port", type=int, default=0, help="a free one when unset")
    parser.add_argument("--internal-port", type=int, default=0, help="a free one when unset")
    parser.add_argument("--deadline", type=int, default=900, help="seconds the command may run")
    parser.add_argument("command", nargs=argparse.REMAINDER, help="after --, the command to run")
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("name the command to run after --")

    public, internal = args.public_port or free_port(), args.internal_port or free_port()
    environment = {"PATH": os.environ["PATH"], "AI_ENVIRONMENT": "development", "AI_DATABASE_URL": args.database,
                   "AI_PUBLIC_ADDRESS": f"127.0.0.1:{public}", "AI_INTERNAL_ADDRESS": f"127.0.0.1:{internal}",
                   "AI_PASS_KEYS": "{}", "AI_CARRY_KEY": "A" * 43, "AI_FUNDING_SECRET": FUNDING,
                   "AI_OPERATOR_SECRET": OPERATOR}
    with tempfile.TemporaryDirectory(prefix="windmill-ai-") as folder:
        log_path = Path(folder) / "windmill-ai.log"
        with log_path.open("wb") as log:
            service = subprocess.Popen([os.path.abspath(args.binary)], cwd=args.service, env=environment, stdout=log,
                                       stderr=subprocess.STDOUT)
        try:
            if not ready(service, internal):
                stopped = service.poll()
                print(f"windmill-ai exited with {stopped} before it was ready" if stopped is not None else
                      f"windmill-ai was not ready on 127.0.0.1:{internal} within {READY_SECONDS} s", file=sys.stderr)
                code = 1
            else:
                print(f"windmill-ai ready, its grants door on 127.0.0.1:{internal}", flush=True)
                handed = dict(os.environ, WM_AI_GRANTS_URL=f"http://127.0.0.1:{internal}", WM_AI_FUNDING_SECRET=FUNDING,
                              WM_AI_DATABASE_URL=args.database)
                try:
                    code = subprocess.run(command, env=handed, timeout=args.deadline).returncode
                except subprocess.TimeoutExpired:
                    print(f"the command ran past its {args.deadline} s deadline and was killed", file=sys.stderr)
                    code = 1
        finally:
            service.send_signal(signal.SIGTERM)
            try:
                service.wait(timeout=STOP_SECONDS)
            except subprocess.TimeoutExpired:
                service.kill()
                service.wait()
        if code != 0:
            print("--- windmill-ai log ---", file=sys.stderr)
            print(log_path.read_text(errors="replace"), file=sys.stderr)
    return code


if __name__ == "__main__":
    sys.exit(main())
