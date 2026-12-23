#!/usr/bin/env python3
# The web's Journal Talk through the real door (README, "The web"): talk_stack's stack with a built web app behind its
# origin, and web_talk.e2e.mjs, a Playwright suite in Chromium whose fake microphone plays the stack's own speech. Once the
# suite has run, the stack reads every case's ledger again, checks the events and the Sentry reports the page sent, and
# that no log holds a word the provider said, a session, a pass or a callId, and writes `evidence.json`.
import array
import json
from pathlib import Path
import random
import re
import wave

from talk_stack import LOGS, ROOT, LocalStack, TalkStack, scan

CASES = ("take", "blocked", "allowance", "recovered", "stale", "early", "returning", "tabs", "asking", "press")
SPEECH_RATE = 48_000


# The fake microphone's speech, which Chromium plays on a loop: two seconds of silence, then two and a half of loud noise,
# four times over, mono 16-bit at 48 kHz; the played provider hears each burst as a turn of speech, each pause as its end.
def write_speech(path):
    noise = random.Random(7)
    samples = array.array("h")
    for _ in range(4):
        samples.extend([0] * (SPEECH_RATE * 2))
        samples.extend(noise.randint(-10_400, 10_400) for _ in range(SPEECH_RATE * 5 // 2))
    with wave.open(str(path), "wb") as speech:
        speech.setnchannels(1)
        speech.setsampwidth(2)
        speech.setframerate(SPEECH_RATE)
        speech.writeframes(samples.tobytes())


def main():
    parser = LocalStack.arguments("wm_stack_web_talk_", 1500)
    parser.add_argument("--cases", nargs="+", choices=CASES, default=list(CASES), help="the cases to run, every one by default")
    parser.add_argument("--accounts", type=int, default=14, help="accounts holding Windmill One, one a case or attempt")
    args = parser.parse_args()
    scripts = Path(args.web or "").glob("assets/*.js")
    if not any(re.search(rb"https://[0-9a-fA-F]+@[^/\"'`]+/[0-9]+", script.read_bytes()) for script in scripts):
        raise SystemExit("--web names no app built with a Sentry DSN the web reads, so it would send no report; see the README")
    LocalStack.stop_on_signals()
    stack = TalkStack(args)
    code, secrets_by_kind, money = 1, {}, {}
    try:
        stack.start()
        speech = stack.scratch / "speech.wav"
        write_speech(speech)
        code = stack.run_suite(["node", str(Path(__file__).with_name("web_talk.e2e.mjs"))], ROOT, {
            "WM_TALK_E2E_SERVER": stack.origin, "WM_TALK_E2E_SESSION": str(stack.session_file),
            "WM_TALK_E2E_CONTROL": "http://" + stack.address("control"), "WM_TALK_E2E_SPEECH": str(speech),
            "WM_TALK_E2E_SHOTS": str(stack.scratch / "shots"), "WM_TALK_E2E_CASES": " ".join(args.cases)})
        stack.await_events()
        money = {name: stack.money(case) for name, case in stack.cases.items()}
        secrets_by_kind = stack.unlogged()
    finally:
        stack.close()
    products = [stack.scratch / name for name in (*LOGS, "web.log", "suite.log", "shots/report.json")]
    hits = scan(products, secrets_by_kind)
    for path in (stack.scratch / "events.log", stack.scratch / "sentry.log"):
        if path.exists() and any(hit["file"] == path.name for hit in hits):
            path.unlink()
    expected_reports = [report for case in stack.cases.values() for report in case.reports]
    unexpected_reports = [report for report in stack.reports if report not in expected_reports]
    missing_reports = [report for report in expected_reports if report not in stack.reports]
    cases = {}
    for name, case in stack.cases.items():
        counts, record = money.get(name, ({}, {"moneyHolds": False}))
        events = stack.events_of(case)
        # Every `started` tells how long from the touch it waited (web/OBSERVABILITY.md), whatever the bucket.
        cases[name] = {**counts, **record, "answeredAtEnd": case.answered,
                       "readAgainAsAnswered": None if case.answered is None else all(case.answered[key] == counts[key] for key in counts),
                       "allowance": case.allowance, "faults": case.faults, "resultsRead": case.results,
                       "events": events, "eventsHold": stack.events_hold(case), "retried": case.retried,
                       "startedTellsWait": all("wait" in event["props"] for event in events if event["name"] == "journal_talk_started")}
    if any(hit["file"] == "events.log" for hit in hits):
        for case in cases.values():
            case["events"] = [{"name": event["name"]} for event in case["events"]]
    evidence = {"suiteExit": code, "casesNamed": args.cases, "cases": cases, "leaks": stack.leaks,
                "cookiesRemovedFromUpgrades": len(stack.removed), "reports": stack.reports,
                "unexpectedReports": unexpected_reports, "missingReports": missing_reports, "unreadableEnvelopes": stack.unreadable,
                "passesIssued": len(stack.passes), "callIds": len(secrets_by_kind.get("callId", ())),
                "wordsPlayed": len(secrets_by_kind.get("word", ())),
                "scan": {"files": [path.name for path in products if path.exists()], "hits": hits}}
    evidence_path = stack.scratch / "evidence.json"
    evidence_path.write_text(json.dumps(evidence, indent=1))
    evidence_hits = scan([evidence_path], secrets_by_kind)
    failures = []
    if code != 0:
        failures.append("the suite exited " + str(code))
    if {name for name, case in cases.items() if not case["retried"]} != set(args.cases):
        failures.append("the cases begun are not the cases named")
    for name, case in cases.items():
        if not case["moneyHolds"] or case["readAgainAsAnswered"] is False:
            failures.append(name + ": its money")
        if not case["retried"] and not case["eventsHold"]:
            failures.append(name + ": its events")
        if not case["retried"] and not case["startedTellsWait"]:
            failures.append(name + ": a journal_talk_started with no wait")
    failures += [hit["file"] + " holds a " + hit["kind"] for hit in hits + evidence_hits]
    failures += ["a " + (report["operation"] or "nameless") + " report no case names" for report in unexpected_reports]
    if stack.unreadable:
        failures.append(str(stack.unreadable) + " Sentry envelope(s) the stack could not read")
    failures += ["a " + report["operation"] + " report named and not sent" for report in missing_reports]
    if stack.leaks:
        failures.append("the page sent a credential of the server's to the AI service outside a WebSocket's upgrade")
    if failures:
        raise SystemExit("the stack's evidence fails: " + "; ".join(failures) + "; see " + str(evidence_path))
    print("the suite and the stack's checks passed; see " + str(evidence_path))


if __name__ == "__main__":
    main()
