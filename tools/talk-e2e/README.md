# Talk through the real door

`talk_stack.py` runs the iPhone's `JournalTalkIntegrationFlowTests` against Journal Talk's whole path on a local stack
([Journal Talk](../../docs/foundation/journal-talk.md) §9): the C++ backend signing passes for `journal.talk`, the Rust
AI service's live door, a realtime transcription provider the stack plays on loopback (`AI_OPENAI_URL`), and one origin
in front of the backend and the AI service through which every byte of the app passes. The app runs its own driver, sync
engine and AI client over the origin, with the played microphone `-talk-microphone played` gives it. The databases, the
listeners, the processes and the session file come from [`tools/local-stack`](../local-stack/local_stack.py), which the
Coach room's stack shares. The stack never reads a provider credential and never calls a provider.

Build the backend and the AI service first, and the app for testing. The command file holds the suite's command as a
JSON argv array, run from `--client-cwd`; `--simulator` names its simulator, whose unified log the scan reads; `--cases`
names every case the run must hold. The scratch folder must be empty.

```sh
python3 tools/talk-e2e/talk_stack.py --backend-binary <build>/windmill_server --ai-binary <target>/debug/windmill-ai \
  --scratch <empty folder> --command-file <argv.json> --client-cwd apps/ios/App --simulator <udid> \
  --cases testATakeEndsWithItsWordsOnThePage testATakeTheAllowanceCutsKeepsItsWords \
    testACutConnectionsTakeGoesOnInANewSession testAConnectionThatDiesSilentlyIsBridged \
    testATakeTheAppWasEndedDuringIsRecoveredFromTheService \
  --ports 8412 8413 8414 8415 8416 8417
```

The ports are, in this order, the backend's, the AI service's public and internal, the provider's, the origin's and the
control listener's. A port already taken stops the run before it starts anything, naming the port. Its databases are
named by `--database-prefix` (`wm_talk_e2e_`) on the Postgres socket in `/tmp`.

## Stopping

The run removes the session file first, then releases the origin's holds and connections, tells every process group it
started (the backend's, the AI service's and the suite's) to stop at once and kills those still running 6 s later, then
stops its listeners and drops its databases; once it has begun, a further TERM, INT or HUP is ignored. It does so at its
own end and on TERM, INT or HUP, and so finishes inside the 10 s the house `timeout.sh` gives between its TERM and its
KILL. A run killed with SIGKILL leaves them: stop the backend and the AI service still listening on its ports and the
suite's `xcodebuild`, drop the databases named by its prefix and delete `session.json` from its scratch folder.

## The provider

The played provider speaks OpenAI's realtime transcription session as the service's adapter speaks it. Each turn whose
audio holds speech is a sentence of three made-up tokens, numbered by the turn's place in the run, so every turn of
every session says its own words: two arrive as deltas while the speech does, the last after the commit, then the turn's
final transcript with its audio's duration as usage. A turn of silence is an empty transcript, and a commit of nothing
is the provider's `input_audio_buffer_commit_empty` error. It joins a fragmented message, refuses an upgrade with no
`Sec-WebSocket-Key` with 400, and ends a session whose frame passes 1 MiB.

## The suite's environment and the control listener

The suite reads `WM_TALK_E2E_SERVER` (the origin), `WM_TALK_E2E_SESSION` (a file of the account, its session and its
email, as the journal suite's `-code-file` reads it), `WM_TALK_E2E_CONTROL` (the control listener) and
`WM_TALK_E2E_SENTRY` (a Sentry DSN on the origin, which the suite passes as `-sentry-dsn`), each also as the
`TEST_RUNNER_` copy Xcode forwards; without them it skips. The control listener answers JSON on a port the stack tells
the suite alone:

- `POST /case/<name>/begin` with `{"allowance", "events", "reports"}` signs a new account in, writes it to the session
  file and gives it Windmill One as an owner: a pass the backend signs for it and a read of its allowance open its owner
  grant. `allowance` `funded` leaves the grant whole; `short` leaves it one `LIVE_SLICE`, a minute of audio, the least a
  session is admitted under. `events` names every `journal_talk_` event the case's account must post, in the order the
  phone stamps them, each with the properties that must equal the event's; what else an event may carry is said below.
  `reports` names the Sentry reports the case must cause, each `{"operation", "kind"}`; none by default. It clears the
  faults, starts the provider's sessions afresh and notes the ledger. A case begun again, as a retried test is, keeps
  its earlier attempt in the evidence, marked retried.
- `GET /case/<name>/state` answers what the provider said in each of the case's sessions, settled and still arriving,
  and whether the service has closed it; the results of the case's sessions the phone has read; and the live door's
  connections the origin holds unconnected (`held`) and carries (`live`).
- `POST /fault/cut` closes the live door's connections at the origin now, both ways.
- `POST /fault/silence` stops carrying bytes on the live door's connections both ways without closing them, and holds
  one opened meanwhile unconnected. A silenced connection stays dead.
- `POST /fault/hold` holds every read of a call's result at the origin, unanswered.
- `POST /fault/clear` lets held connections and reads go on, and new ones pass.
- `POST /case/<name>/end` waits up to 60 s for every session the case opened to end, then answers `{sessions, settled,
  open, charges, boundSeconds}`. A charge is a settled session whose one spend event is its charge.

The faults reach the AI service's live door (`/v1/calls/…` WebSockets) alone; the sync engine's live connection and
every other request pass untouched.

## What the run checks

After the suite the stack reads every case's ledger again, each retried attempt's too: every session settled with one
charge, the grant's spending moved by exactly the charges and holding nothing, the charges within the allowance, as many
sessions as the provider opened, and each session's seconds of audio equal to what the provider heard. A read that
differs from what the case's `end` answered fails. It awaits the events for up to 90 s and requires each case's, a
retried attempt's excepted, to be exactly those its begin named: the same names in the same order, each named property
equal, and no property the case does not name but the labels the app's telemetry puts on every event (`platform`,
`version`, `build`, `release`, `environment`) and those of a take's end that follow the clock (`seconds`, `turns`,
`commits`). It lists every Sentry report by its static operation and kind, an event that names no kind with an empty
one, and fails on any report no case names and on one a case names that did not arrive; an envelope it cannot read (an
encoding it does not know, a body that does not decompress or passes 8 MiB, an item that does not parse) is kept nowhere
and fails the run. A clean run sends no envelope: the app sends one only for a failure, so the five cases show that no
failure was reported, not that a report is delivered. It fails when the cases begun are not the cases `--cases` names,
or the suite failed, and its message names each failure.

The scan searches the backend's log, the AI service's, the origin's (`origin.log`), the provider's (`provider.log`), its
own (`stack.log`), the bodies the app posted to `/v1/events` (`events.log`) and to Sentry (`sentry.log`), the app's own
lines of its unified log over the suite's window (`app-unified.log`, read from the simulator booted again), the
simulator's `system.log` and `evidence.json` for the exact values: every token the provider said, every case's session,
every pass the backend issued, whole and its payload and signature apart, and every `callId` the service admitted. A hit
names the file and the kind of secret and fails the run. A window in which the app process wrote no line, its own and
its frameworks' counted together, fails it too. A line whose own subsystem field is a `com.apple.` one is the system's,
in `app-frameworks.log`: a hit there keeps its subsystem and category in the evidence and is the platform's only under
`com.apple.network` and `com.apple.CFNetwork` for a `callId` (the network stack names each request's URL, the `callId`
in its path) and `com.apple.dt.xctest` for a word (XCTest's agent describes the screen); any other fails the run. The
suite's `xcodebuild` output (`suite.log`) is scanned and reported apart, as the test's. A log file of the app's, its
unified log's or its posted bodies', holding a hit is removed once scanned. The scan does not read the app's standard
output, which no device keeps, nor the logs of other processes.

## What the cases do not prove

The provider says fresh words for any audio, so no case shows that the audio a take keeps while it reconnects reaches
the new session, or that none is sent twice: a bridge that drops or repeats it passes. The cut and silent cases show
that the take goes on in a new session and that every sentence settled in either session is on the page once, in order;
the kept audio is pinned by the driver's stories. The charge's size against the price is the service's own rule and is
not repeated here.

## Evidence

`evidence.json` holds, for each case and attempt, its sessions with their state, stop, code, seconds of audio and charge
in nano-USD, the provider's seconds and turns, whether its money holds and reads as its `end` answered, the faults
injected, the results read, the `journal_talk_` events its session posted with their properties and seconds since its
begin, and whether they hold; for the run, the cases named, the Sentry reports, the app log's line counts and the scans'
files and hits. No word, pass, session, `callId` or account id is written into it, which its own scan checks.
