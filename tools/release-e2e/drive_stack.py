#!/usr/bin/env python3
# The build that ships, over an account that holds a year of work, on the local stack (tools/local-stack/local_stack.py):
# grown.mjs fills the account through the web's own engine and domain, and the suite, the iPhone's `ReleaseFlowTests` over a
# Release build, signs in to it on a fresh install, opens the app again after an end, signs out and signs in again. Run before
# every TestFlight upload: no other suite launches the app optimised, where alone a fault of the optimiser stands.
import json
import os
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from doors import ROOT  # noqa: E402
from local_stack import SIGN_IN_CODE, LocalStack  # noqa: E402

APP = "works.windmill.app"
GROWN = "grown@example.com"
FILL_SECONDS = 20 * 60


class DriveStack(LocalStack):
    # A phone keeps its session in the keychain, which outlives the app: with neither, the suite meets a fresh install.
    def start(self):
        subprocess.run(["xcrun", "simctl", "bootstatus", self.args.simulator, "-b"], check=True, capture_output=True, timeout=600)
        subprocess.run(["xcrun", "simctl", "uninstall", self.args.simulator, APP], check=True, capture_output=True, timeout=120)
        subprocess.run(["xcrun", "simctl", "keychain", self.args.simulator, "reset"], check=True, capture_output=True, timeout=120)
        super().start()
        account = {"WM_GROWN_ORIGIN": self.origin, "WM_GROWN_EMAIL": GROWN, "WM_GROWN_CODE": SIGN_IN_CODE}
        fill = self.start_process(["node", "tools/release-e2e/grown.mjs"], {"PATH": os.environ["PATH"], "TZ": "UTC", **account}, "fill", ROOT)
        if fill.wait(timeout=FILL_SECONDS) != 0:
            raise SystemExit("the account could not be filled; see " + str(self.scratch / "fill.log"))

    def values(self):
        return {"WM_RELEASE_SERVER": self.origin, "WM_RELEASE_EMAIL": GROWN, "WM_RELEASE_CODE": SIGN_IN_CODE}


def main():
    parser = LocalStack.arguments("wm_stack_release_drive_", 1800)
    parser.add_argument("--simulator", required=True, help="the suite's simulator, which the drive clears of the app and its keychain")
    args = parser.parse_args()
    LocalStack.stop_on_signals()
    stack = DriveStack(args)
    code = 1
    try:
        stack.start()
        code = stack.run(stack.values())
    finally:
        stack.close()

    evidence = {**stack.exposed(), "errors": stack.errors()}
    print(json.dumps(evidence))
    if evidence["leaks"] or evidence["logged"]:
        raise SystemExit("the stack's evidence fails: " + json.dumps(evidence))
    raise SystemExit(code)


if __name__ == "__main__":
    main()
