# Planted mistakes

A test is worth what it catches. `mistakes.py` plants one mistake after another in the code, runs the tests, puts the code back
and says which mistake no test has seen. It plants on GitHub's machines alone.

1. On a throwaway branch `try/…`, copy `.github/mistakes-workflow.yml` to `.github/workflows/trial.yml`.
2. Write the list, `tools/mistakes/list.py`:

   ```python
   from mistakes import Cargo, Gradle, Mistake

   APP = Cargo("-p device_app --lib", "packages/device")
   SYNCING = Cargo("-p device_testing --test syncing", "packages/device", minutes=4)
   JOURNAL = Gradle(":journal:testDebugUnitTest")

   DESK = "packages/device/crates/app/src/talk/desk.rs"
   KEY = "apps/android/journal/src/main/kotlin/works/windmill/journal/talk/TalkKey.kt"

   MISTAKES = [
       Mistake("a press outlives the front", ((DESK, "        self.drop_check();\n", ""),), APP.only("talk::desk"), (APP, SYNCING)),
       Mistake("a hold begins too late", ((KEY, "500L", "700L"),), JOURNAL.only("TalkTest"), (JOURNAL,)),
       Mistake("a wait is a second longer", ((DESK, "…", "…"),), APP, harmless="the service ends it before"),
   ]
   ```

   A mistake has a name, its changes (file, text, what goes there), the tests named for it, and the suites that decide once it
   lives there. `harmless` says why nothing can catch it. A suite that takes minutes says how many.
3. `python3 tools/mistakes/mistakes.py check tools/mistakes/list.py` takes a second and plants nothing: is every text there once,
   does every named test exist, how long are the four jobs likely to take.
4. Push. The job `table` ends the run with one table.

| It says | which means |
|---|---|
| caught | a test named for it failed |
| caught by a test that was not named | the named ones let it pass, and a test of the suites failed twice |
| lived, and a test that is unsteady failed once | a test that was not named failed, and passed when it ran again with the mistake still there. Mend that test: the job's log says how it failed |
| lived | every test passed: one is missing, or the mistake changes nothing and belongs under `harmless` |
| hung | the tests ran three times as long as they usually do, two minutes at least, and were ended. No test has said a word |
| did not build, not there | the list is wrong, or the code has moved on |
| not tried | its tests were red with nothing planted, or did not run, or the job was cut off |

The run is red unless each was caught or lives as the list says.
