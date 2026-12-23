# Talk through the real door

`talk_stack.py` runs the iPhone's `JournalTalkIntegrationFlowTests` against Journal Talk's whole path on a local stack
([Journal Talk](../../docs/foundation/journal-talk.md) §9): the C++ backend signing passes for `journal.talk`, the Rust
AI service's live door, a realtime transcription provider the stack plays on loopback (`AI_OPENAI_URL`), and one origin
in front of the backend and the AI service through which every byte of the app passes. The app runs its own driver, sync
engine and AI client over the origin, with the played microphone `-talk-microphone played` gives it. The databases, the
listeners, the processes and the session file come from [`tools/local-stack`](../local-stack/local_stack.py), which the
Coach room's stack shares. The stack never reads a provider credential and never calls a provider. The web's Talk runs
on the same stack through `web_talk_stack.py` ([The web](#the-web)).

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
named by `--database-prefix` (`wm_talk_e2e_`) on the Postgres socket in `/tmp`, on the port `PGPORT` names or 5432.

The stack starts the server and no journal service, so a page syncs nowhere on it: it waits for the journal service beside the
server.

## Stopping

The run removes the session file first, then releases the origin's holds and connections, tells every process group it
started (the backend's, the AI service's and the suite's) to stop at once and kills those still running 6 s later, then
stops its listeners and drops its databases; once it has begun, a further TERM, INT, HUP or ALRM is ignored. It does so
at its own end and on TERM, INT, HUP or ALRM (what `perl -e 'alarm shift; exec @ARGV'` sends), and so finishes inside the
10 s the house `timeout.sh` gives between its TERM and its KILL. A run killed with SIGKILL leaves them: stop the backend and the AI service still listening on its ports and the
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
  One marked `mayCome` turns on a race the case does not decide: it may be missing, and where it comes it is held to its
  place and its properties as the others are.
  `reports` names the Sentry reports the case must cause, each `{"operation", "kind"}`; none by default. It clears the
  faults, starts the provider's sessions afresh and notes the ledger. A case begun again, as a retried test is, keeps
  its earlier attempt in the evidence, marked retried.
- `GET /case/<name>/state` answers what the provider said in each of the case's sessions, settled and still arriving,
  and whether the service has closed it; the results of the case's sessions the phone has read; and the live door's
  connections the origin holds unconnected (`held`) and carries (`live`).
- `GET /case/<name>/events` answers the `journal_talk_` events the case's account has posted so far, in the order the
  client stamped them, by name with their properties and seconds since the case's begin.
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

## The web

`web_talk_stack.py` runs `web_talk.e2e.mjs`, a Playwright suite in Chromium, on the same backend, AI service, played
provider, origin and control listener, with a built web app served by `web/scripts/serve-built.mjs`, which sends every
API route to the origin. The backend takes the web origin as the app's and allows it beside the origin's: the pass door
believes a cookie only under an allowed `Origin`. Chromium's fake microphone plays `speech.wav`, which the stack writes
into its scratch folder: two seconds of silence and two and a half of loud noise, four times over, on a loop, so the
provider hears a turn of speech between pauses.

Build the app from `web/` with no `VITE_API_BASE_URL`, so every request is the page's own origin's, and with a Sentry DSN
on any host whose key is hexadecimal, as the web reads one (`web/src/telemetry/sentry.js`); the stack refuses a bundle
that holds no such DSN, which would send no report. The suite takes each envelope the page sends there and posts it to the
origin, which reads it as it reads the phone's.

```sh
VITE_SENTRY_DSN=https://0123456789abcdef@sentry.invalid/1 node node_modules/vite/bin/vite.js build --outDir <folder> --emptyOutDir
python3 tools/talk-e2e/web_talk_stack.py --backend-binary <build>/windmill_server --ai-binary <target>/debug/windmill-ai \
  --web-root <folder> --scratch <empty folder> --ports 8422 8423 8424 8425 8426 8427 --web-port 5303
```

`--cases` runs some of the cases, every one by default; the run fails when the cases begun are not those it names. The
origin removes the session cookie and `X-Windmill-Installation` from every request to the AI service's routes, as
production's proxy does (`backend/deploy/Caddyfile`, `ai_doors`). A browser adds its cookie to every WebSocket of its own
origin, so the live door's upgrades carry it: the evidence counts those removed. Any other request to the AI service that
carries one fails the run, since the AI client sends its requests without credentials.

Each case begins with an account of its own and names the events and reports it must cause, which the stack ties to the
case by the page's session cookie; the suite closes a case's browser once the control listener answers as many events as
the case names, since a browser closed sooner drops the events it still holds:

- `take`: words arrive while the microphone speaks, drawn apart from the field, and settle into it at the pauses; the
  field takes no typing and the screen is kept awake; a second tab shows the take running elsewhere; a cut connection is
  bridged to a new session, the dropped socket counted as the take's `bridge_1` `transport` and reported nowhere, and
  the field holds every sentence settled in either, once, in order; Stop lets the wake lock and every microphone track go, the page is saved on the server, and Undo takes it back on both; Escape ends a second
  take.
- `blocked`: in a browser that blocks the microphone, the press is refused in the band and opens no session.
- `allowance`: under an allowance of one `LIVE_SLICE`, the service ends the take once a minute of audio is heard; the
  band says the allowance is used, the take's words stay on the page and on the server, and the browser's standing for
  the account turns slow. A second press in a browser whose standing still says quick, as one whose allowance another
  device used up, opens the microphone at the press; the check refuses it with the same sentence, the microphone
  closes, and no session opens.
- `recovered`: the tab killed while a turn's words arrive and opened again: the recovery waits for this load's pull of
  the journal, the page holds what the take saved while the service's answer is held at the origin, then that answer in
  its place, saved; no microphone opens, and a fresh browser pulls the recovered page.
- `stale`: the tab killed mid-turn, the page typed on in another browser, then the tab opened again while its sync is
  slow: the recovery reads no result and writes nothing until this load's pull has landed; then it reads the service's
  answer and, the page no longer the one its mark was saved with, writes nothing, so the other browser's typing survives.
- `early`: a press as the room appears, before the browser's copy of the journal is bound to the account, waits as
  Connecting, shows no sign-in door, and listens once the journal is pulled.
- `returning`: a browser that comes back after another browser wrote today's page presses while this load's pull is
  held: the press waits as Connecting and opens no session, and once the pull lands the take writes after the other
  browser's words.
- `tabs`: a second tab presses beside a first that holds the journal open, leading and idle, followed live with no
  pull due, and listens within seconds, the leader pulling the journal once the tab starts; then a third tab, left
  leading when the first two close, presses and listens within seconds too.
- `asking`: Stop while the browser asks for the microphone; the stream it hands over afterwards is stopped at once, and
  the press opens no session.
- `press`: the room at rest; a first press opens slow, Connecting while its live door is held at the origin and Stop in
  Talk's place, then Listening; quick presses after it open the microphone at the touch before any session: a hold
  raised 54 px locks and runs on with Stop, at the desktop's width and at 390, a hold let go ends its take, and Enter
  presses Talk as a tap with no lock and ends the take on Stop, which keeps the focus.

The suite's browser allows the microphone already (`--use-fake-ui-for-media-stream`, so the permission query answers
`granted`), but `blocked`'s, so a press after a check that passed opens quick, as a returning browser's does: the second
take of `take` and `tabs` opens quick. Granting the microphone with `grantPermissions` would deny every permission it does
not name, the screen's wake lock among them.

The run checks what the phone's does but the unified log: each case's money, its events exactly as it names them, the
Sentry reports, and the scan of the backend's, the AI service's, the origin's, the provider's, the stack's, the web
server's (`web.log`) and the suite's (`suite.log`) logs, the bodies posted to `/v1/events` and to Sentry, the suite's
`shots/report.json` and `evidence.json`. A case need not open a session. A clean run sends no envelope: the page
sends one only for a failure, so the cases show that no failure was reported, not that a report is delivered. The suite never writes the page's words: an
assertion on them names what failed. Its screenshots are in `shots`; `press` and `allowance` take theirs at 1440 and at
390.
