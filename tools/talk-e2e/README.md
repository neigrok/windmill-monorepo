# Talk through the real door

`talk_stack.py` runs the iPhone's `JournalTalkIntegrationFlowTests` against Journal Talk's whole path on a local stack
([Journal Talk](../../docs/foundation/journal-talk.md) §9): the C++ backend signing passes for `journal.talk`, the Rust AI
service's live door, a realtime transcription provider the stack plays on loopback (`AI_OPENAI_URL`), and one origin in
front of the backend and the AI service through which every byte of the app passes. The app runs its own driver, sync
engine and AI client over the origin, with the played microphone `-talk-microphone played` gives it. The databases, the
listeners and the processes come from [`tools/local-stack`](../local-stack/local_stack.py), which the Coach room's stack
shares; they are removed when the run ends, whatever happened. The stack never reads a provider credential and never
calls a provider.

Build the backend and the AI service first, and the app for testing. The command file holds the suite's command as a JSON
argv array, run from `--client-cwd`; `--simulator` names its simulator, whose unified log the scan reads. The scratch
folder must be empty.

```sh
python3 tools/talk-e2e/talk_stack.py --backend-binary <build>/windmill_server --ai-binary <target>/debug/windmill-ai \
  --scratch <empty folder> --command-file <argv.json> --client-cwd apps/ios/App --simulator <udid> \
  --ports 8412 8413 8414 8415 8416 8417
```

The ports are the backend's, the AI service's public and internal, the provider's, the origin's and the control
listener's. Its databases are named by `--database-prefix` (`wm_talk_e2e_`) on the Postgres socket in `/tmp`.

## The provider

The played provider speaks OpenAI's realtime transcription session as the service's adapter speaks it. Each turn whose
audio holds speech is a sentence of three made-up tokens, numbered by the turn's place in the run, so every turn of every
session says its own words: two arrive as deltas while the speech does, the last after the commit, then the turn's final
transcript with its audio's duration as usage. A turn of silence is an empty transcript, and a commit of nothing is the
provider's `input_audio_buffer_commit_empty` error.

## The suite's environment and the control listener

The suite reads `WM_TALK_E2E_SERVER` (the origin), `WM_TALK_E2E_SESSION` (a file of the account, its session and its
email, as the journal suite's `-code-file` reads it) and `WM_TALK_E2E_CONTROL` (the control listener), each also as the
`TEST_RUNNER_` copy Xcode forwards; without them it skips. The control listener answers JSON to the test process only:

| Call | Does |
|---|---|
| `POST /case/<name>/begin` | Begins the case again where a test is retried, the earlier attempt kept in the evidence as retried. Signs a new account in and writes it to the session file, holding Windmill One as an owner; a pass the backend signs for it and a read of its allowance open its owner grant. Body `allowance`: `funded` leaves the grant whole, `short` leaves it one `LIVE_SLICE`, a minute of audio, the least a session is admitted under. `ends`: the cause the case's `journal_talk_ended` must give, or null where the app was ended during the take and no such event may arrive; `recovered`: the pages `journal_talk_recovered` must say it wrote. Clears the faults, starts the provider's sessions afresh and notes the ledger. |
| `GET /case/<name>/state` | What the provider said in each of the case's sessions, settled and still arriving, and whether the service has closed it; the live connections held unconnected at the origin, and those passing. |
| `POST /fault/cut` | Closes the app's live connections at the origin now, both ways. |
| `POST /fault/silence` | Stops carrying bytes on the app's live connections both ways without closing them, and holds a live connection opened meanwhile unconnected. A silenced connection stays dead. |
| `POST /fault/hold` | Holds every read of a call's result at the origin, unanswered. |
| `POST /fault/clear` | Held connections and reads go on, and new ones pass. |
| `POST /case/<name>/end` | Waits up to 60 s for every session the case opened to end, then answers `{sessions, settled, open, charges, boundSeconds}` and records the case. A charge is a settled session whose one spend event is its charge. |

## Evidence

`evidence.json` holds, for each case, its sessions with their state, stop, code, seconds of audio and charge in
nano-USD, whether the grant's spending moved by exactly the charges and held nothing, whether the charges stayed within
the allowance, the faults injected, the `journal_talk_` events its session posted with their properties and seconds since
its begin, whether they say what the case expects, how long it took, and whether the test was retried after it; a retried attempt's checks do not fail the run. The events are awaited for up to 90 s after the
suite. No word, pass, session, `callId` or account id is written into it.

After the suite the stack scans the backend's log, the AI service's, the origin's (`origin.log`), the provider's
(`provider.log`), its own (`stack.log`), the app's own lines of its unified log over the suite's window
(`app-unified.log`, read from the simulator booted again) and the simulator's `system.log` for every token the provider
said, every case's session, every pass the backend issued and every `callId` the service admitted. A hit names the file
and the kind of secret and fails the run. The lines the system's frameworks write in the app's process, those of a
`com.apple.` subsystem (`app-frameworks.log`: the network stack's, which name each request's URL, and XCTest's agent's,
which describe the screen), and the suite's `xcodebuild` output (`suite.log`) are scanned too and reported apart, as the
platform's and the test's. A log file of the app's holding a hit is removed once scanned. The run fails when the suite fails, a case's sessions are not each settled
with one charge, the grant's spending does not balance, an expected event did not arrive, the app's unified log could not
be read, the scan has a hit, or a backend credential reached the AI service.
