# A stack with no program running, for the tests of what a stack makes of a run: they need nothing built, so CI runs them.
from pathlib import Path
import signal
import tempfile

from local_stack import PROGRAMS, STOPPING, LocalStack


# One of `kind` in a scratch folder of its own, every program's log empty; the test's end takes it all away.
def idle_stack(test, kind):
    scratch = tempfile.TemporaryDirectory(prefix="idle-stack-")
    test.addCleanup(scratch.cleanup)
    for program, built in PROGRAMS.items():
        (Path(scratch.name) / Path(built).name).touch()
        (Path(scratch.name) / (program + ".log")).touch()
    for number in STOPPING:
        test.addCleanup(signal.signal, number, signal.getsignal(number))

    arguments = ["--programs", scratch.name, "--scratch", scratch.name, "--first-port", "18680"]
    stack = kind(LocalStack.arguments("wm_stack_test_", 60).parse_args(arguments))
    test.addCleanup(stack.close)
    return stack
