#!/usr/bin/env python3
# The web app in Chromium against the whole local stack (tools/local-stack): web.e2e.mjs, and then the stack's own logs,
# where no session and no line at ERROR may stand. `--web` is `vite` unless it names the folder of a built app.
# Run: python3 tools/web-e2e/web_stack.py --scratch <folder>
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from local_stack import ROOT, LocalStack  # noqa: E402


def main():
    args = LocalStack.arguments("wm_stack_web_", 300, web="vite").parse_args()
    LocalStack.stop_on_signals()
    stack = LocalStack(args)
    try:
        stack.start()
        code = stack.run_suite(["node", "--test", "tools/web-e2e/web.e2e.mjs"], ROOT, {
            "WM_WEB_E2E_ORIGIN": stack.origin, "WM_WEB_E2E_MAIL": "http://" + stack.address("mail"),
            "WM_WEB_E2E_SHOTS": str(stack.scratch / "shots")})
    finally:
        stack.close()

    evidence = {**stack.exposed(), "errors": stack.errors()}
    print("suite exit", code, json.dumps(evidence))
    if any(evidence.values()):
        raise SystemExit("the stack's evidence fails; its logs are in " + str(stack.scratch))
    raise SystemExit(code)


if __name__ == "__main__":
    main()
