#!/usr/bin/env python3
# The build that ships, over an account that holds a year of work, on the local stack (tools/local-stack/local_stack.py):
# grown.mjs fills the account through the web's own engine and domain, and the suite, the iPhone's `ReleaseFlowTests` over a
# Release build, signs in to it on a fresh install, opens the app again after an end, signs out and signs in again. With the
# app of an earlier build (`--older`) the suite takes the update a phone takes too: the older app fills its store through its
# own screens, most of it away from the server, and the app under test is installed over it. Run before every TestFlight
# upload: no other suite launches the app optimised, where alone a fault of the optimiser stands, and none opens a store an
# earlier build wrote.
import filecmp
import http.server
import json
import os
from pathlib import Path
import plistlib
import random
import shutil
import struct
import subprocess
import sys
import urllib.parse
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "coach-e2e"))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from doors import ROOT  # noqa: E402
import gym_stack  # noqa: E402
from local_stack import SIGN_IN_CODE, LocalStack  # noqa: E402
from origin import Origin, route  # noqa: E402

APP = "works.windmill.app"
# The account that holds a year of work, and another person's, whose unsent page the phone keeps beside it.
GROWN, NEIGHBOUR = "grown@example.com", "neighbour@example.com"
FILL_SECONDS = 20 * 60
PHOTO_EDGE = 1180


# The addresses a built app's own files name, its extension's among them, by the key that holds each. iOS starts an app by
# itself with no arguments, as it does after an update, and the app then goes where these say.
def built_in(app):
    def addresses(key, value):
        if isinstance(value, dict):
            return [found for name, part in value.items() for found in addresses(name, part)]
        if isinstance(value, list):
            return [found for part in value for found in addresses(key, part)]
        return [(key, value)] if isinstance(value, str) and "://" in value else []

    return [found for info in sorted(app.rglob("Info.plist")) for found in addresses("", plistlib.loads(info.read_bytes()))]


# The port of the server built into an app, which must be this machine's own, as must every other address in it: a Release
# build names production's unless it is told otherwise, and an app signed in here would take its account there.
def built_in_port(app):
    if not (app / "Info.plist").is_file():
        raise SystemExit("not an app: " + str(app))
    addresses = built_in(app)
    abroad = [key + " " + address for key, address in addresses if urllib.parse.urlsplit(address).hostname != "127.0.0.1"]
    server = dict(addresses).get("WMServerBaseURL")
    if abroad or not server:
        raise SystemExit(str(app) + " would leave this machine when it starts without arguments: " + (", ".join(abroad) or "no WMServerBaseURL")
                         + ". Build it with WM_SERVER_BASE_URL and IOS_SENTRY_DSN on 127.0.0.1.")
    return urllib.parse.urlsplit(server).port


# A photo of about 4 MB however it is packed: a PNG of `PHOTO_EDGE` pixels a side, each of any colour.
def photo():
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    grain = random.Random(1)
    rows = b"".join(b"\0" + grain.randbytes(3 * PHOTO_EDGE) for _ in range(PHOTO_EDGE))
    header = struct.pack(">IIBBBBB", PHOTO_EDGE, PHOTO_EDGE, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows, 1)) + chunk(b"IEND", b"")


# The phone's origin, which the suite takes away as a phone's connection goes: every request is closed unanswered and every
# socket ended, until the suite gives it back.
class PhoneOrigin(Origin):
    def forward(self):
        if self.server.stack.away:
            self.close_connection = True
            return
        super().forward()

    def carry(self):
        if self.server.stack.away:
            self.close_connection = True
            return
        super().carry()


# The address built into the apps, where the suite's own launches never go: a request here is of an app that was started
# without arguments. It is answered as at the origin, and counted.
class BuiltInOrigin(PhoneOrigin):
    def forward(self):
        self.count()
        super().forward()

    def carry(self):
        self.count()
        super().carry()

    def count(self):
        self.server.stack.unasked += 1
        self.server.stack.log("built-in", self.command, route(self.path))


# Coach's provider, which answers every question in the same words and tells the stack the question and how many pictures
# came with it.
class Provider(gym_stack.Provider):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        if self.path.endswith("count_tokens"):
            return self.json({"input_tokens": 10})
        question, _ = gym_stack.first_content(body)
        pictures = sum(1 for block in body["messages"][0]["content"] if block.get("type") == "image")
        self.server.stack.asked.append({"question": question, "pictures": pictures})
        self.server.stack.log("provider", "round")

        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        self.events([{"type": "message_start", "message": {"id": "msg_local", "role": "assistant", "content": [],
            "usage": {"input_tokens": 10, "output_tokens": 0, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}}}])
        self.said(["One small task a day is enough."])


# The listener the suite's test process calls, on a port the stack tells the suite alone.
class Control(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        stack = self.server.stack
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        acts = {"/older": stack.install_older, "/newer": stack.install_newer, "/away": stack.go_away, "/back": stack.come_back,
                "/held": stack.held, "/asked": lambda: {"questions": stack.asked}}
        try:
            self.answer(200, acts[self.path](**body))
        except (KeyError, TypeError, OSError, subprocess.SubprocessError, SystemExit) as error:
            self.answer(500, {"error": str(error)})

    def answer(self, code, value):
        data = json.dumps(value).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


class DriveStack(LocalStack):
    ORIGIN = PhoneOrigin

    # An app that would leave this machine ends the run here, before it is on the phone.
    def __init__(self, args):
        self.built_in_ports = {built_in_port(app) for app in (args.app, args.older) if app}
        super().__init__(args)
        self.away = False
        # The questions Coach's provider was asked, in order.
        self.asked = []
        # The requests of an app the suite did not start.
        self.unasked = 0

    def start(self):
        self.simctl("bootstatus", "-b", seconds=600)
        self.clear()
        self.serve(Provider, "provider")
        self.serve(Control, "control")
        for port in self.built_in_ports:
            self.ports["built-in"] = port
            self.serve(BuiltInOrigin, "built-in")
        super().start(providers={"AI_ANTHROPIC_KEY": "local-fixture", "AI_ANTHROPIC_URL": "http://" + self.address("provider")})
        if self.args.older:
            self.give_photo()
        self.fill()

    def simctl(self, act, *arguments, seconds=120):
        return subprocess.run(["xcrun", "simctl", act, self.args.simulator, *arguments], check=True, capture_output=True, text=True,
                              timeout=seconds).stdout.strip()

    # The photo the suite shows both Coaches, in the phone's library and among its files.
    def give_photo(self):
        taken = self.scratch / "photo.png"
        taken.write_bytes(photo())
        self.simctl("addmedia", str(taken))
        groups = dict(line.split("\t") for line in self.simctl("get_app_container", "com.apple.DocumentsApp", "groups").splitlines())
        files = Path(groups["group.com.apple.FileProvider.LocalStorage"]) / "File Provider Storage"
        files.mkdir(exist_ok=True)
        shutil.copy(taken, files)

    # A phone keeps its session in the keychain, which outlives the app: with neither, the suite meets a fresh install.
    def clear(self):
        self.simctl("uninstall", APP)
        self.simctl("keychain", "reset")

    def fill(self):
        account = {"WM_GROWN_ORIGIN": self.origin, "WM_GROWN_EMAIL": GROWN, "WM_GROWN_CODE": SIGN_IN_CODE}
        fill = self.start_process(["node", "tools/release-e2e/grown.mjs"], {"PATH": os.environ["PATH"], "TZ": "UTC", **account}, "fill", ROOT)
        if fill.wait(timeout=FILL_SECONDS) != 0:
            raise SystemExit("the account could not be filled; see " + str(self.scratch / "fill.log"))

    # Whether the app on the phone is `app`, by its program.
    def stands(self, app):
        return filecmp.cmp(Path(self.simctl("get_app_container", APP, "app")) / "Windmill", app / "Windmill", shallow=False)

    # The older app on a phone that never held one, in place of the app under test, which Xcode installs at its first launch.
    def install_older(self):
        if not self.stands(self.args.app):
            raise SystemExit("the app the suite started is not the one of --app")
        self.clear()
        self.simctl("install", str(self.args.older))
        return {}

    # The app under test over the older one, as an update takes its place: what the older one kept on the phone stays, whose
    # size is the answer. Were the older one not there, nothing would be updated.
    def install_newer(self):
        if not self.stands(self.args.older):
            raise SystemExit("the app on the phone is not the older one")
        kept = Path(self.simctl("get_app_container", APP, "data")) / "Library/Application Support"
        size = sum(file.stat().st_size for file in kept.rglob("*") if file.is_file())
        self.simctl("install", str(self.args.app))
        return {"megabytes": size / 1_000_000}

    def go_away(self):
        self.away = True
        self.network.close()
        return {}

    def come_back(self):
        self.away = False
        return {}

    # The records a product's service holds for an account, each as the text a pull carries.
    def held(self, product, email):
        account = self.sql(self.databases["server"], "SELECT id FROM users WHERE email = '" + email + "'")
        rows = self.sql(self.databases[product], "SELECT coalesce(json_agg(convert_from(wire, 'UTF8')), '[]') FROM sync.rows "
                        "JOIN sync.scopes ON scopes.id = scope_id WHERE owner = '" + account + "' AND rows.state = 'present'")
        return {"records": json.loads(rows)}

    def values(self):
        update = {"WM_RELEASE_NEIGHBOUR": NEIGHBOUR, "WM_RELEASE_CONTROL": "http://" + self.address("control")} if self.args.older else {}
        return {"WM_RELEASE_SERVER": self.origin, "WM_RELEASE_EMAIL": GROWN, "WM_RELEASE_CODE": SIGN_IN_CODE, **update}


def main():
    parser = LocalStack.arguments("wm_stack_release_drive_", 2700)
    parser.add_argument("--simulator", required=True, help="the suite's simulator, which the drive clears of the app and its keychain")
    parser.add_argument("--app", type=Path, required=True, help="the Windmill.app the suite was built with")
    parser.add_argument("--older", type=Path, help="the Windmill.app an earlier build made for the simulator, which the suite updates from; "
                        "without it the suite takes no update")
    args = parser.parse_args()
    LocalStack.stop_on_signals()
    stack = DriveStack(args)
    code = 1
    try:
        stack.start()
        code = stack.run(stack.values())
    finally:
        stack.close()

    evidence = {**stack.exposed(), "errors": stack.errors(), "asked": stack.asked, "unasked": stack.unasked}
    print(json.dumps(evidence))
    if evidence["leaks"] or evidence["logged"]:
        raise SystemExit("the stack's evidence fails: " + json.dumps(evidence))
    raise SystemExit(code)


if __name__ == "__main__":
    main()
