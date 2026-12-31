# What a suite's log tells of its cases, xcodebuild's, `node --test`'s or a drive's of apps/android. The first two end with 0
# though every case skipped, so a stack reads here what ran before it takes its suite's word.
from collections import Counter
import re

# xcodebuild writes a line as a case begins and one as it ends, and why it skipped on a line before that.
CASE = re.compile(r"Test Case '-\[(\w+)\.(\w+) (\w+)\]' (started|passed|failed|skipped)")
SKIP = re.compile(r"-\[(\w+)\.(\w+) (\w+)\] : Test skipped - (.+)")
# node writes its counts at its end, each after a sign of its reporter's.
COUNT = re.compile(r"^\S (tests|fail|cancelled|skipped) (\d+)$", re.MULTILINE)
# A drive says what it saw in a line each.
SEEN = re.compile(r"^  (ok  |FAIL) ", re.MULTILINE)


class SuiteLog:
    def __init__(self, command, text):
        # What the command asks xcodebuild for, as `Target/Suite` or `Target/Suite/case`.
        self.named = [argument.removeprefix("-only-testing:").removesuffix("()") for argument in command if argument.startswith("-only-testing:")]
        self.reasons = {"/".join(case): reason.strip() for *case, reason in SKIP.findall(text)}

        # A case's last end counts, since a retry begins it again; one that began and never ended failed.
        self.cases = {}
        for *case, state in CASE.findall(text):
            self.cases["/".join(case)] = "failed" if state == "started" else state

        self.counts = Counter()
        for name, count in COUNT.findall(text):
            self.counts[name] += int(count)
        for state in SEEN.findall(text):
            self.counts["tests"] += 1
            self.counts["fail"] += state == "FAIL"

    def ran(self):
        return sum(1 for state in self.cases.values() if state != "skipped") + self.counts["tests"] - self.counts["skipped"]

    def summary(self):
        states = Counter(self.cases.values())
        failed = states["failed"] + self.counts["fail"] + self.counts["cancelled"]
        skipped = states["skipped"] + self.counts["skipped"]
        return str(self.ran()) + " run, " + str(failed) + " failed, " + str(skipped) + " skipped"

    # What no case ran of, a sentence each with the reasons its cases gave: every suite and case the command names, or the
    # whole run where it names none.
    def unrun(self):
        if not self.named and self.ran():
            return []

        sentences = []
        for name in self.named or [""]:
            under = [case for case in self.cases if not name or (case + "/").startswith(name + "/")]
            if any(self.cases[case] != "skipped" for case in under):
                continue
            suite = name.partition("/")[2] or name or "the suite"
            reasons = sorted({self.reasons[case] for case in under if case in self.reasons})
            sentences.append(suite + " ran no case" + (": " + "; ".join(reasons) if reasons else ""))
        return sentences
