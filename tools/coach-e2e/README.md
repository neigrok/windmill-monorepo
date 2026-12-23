# Coach against the local services

`run.py` drives a surface's actual engine and HTTP client through the C++ pass issuer, the Rust AI
service and a loopback provider fixture. It creates UTF-8 databases, starts isolated listeners and
removes its databases and processes when it finishes. It never reads provider credentials from the
environment or calls a paid provider.

Build the backend and AI binaries first. Build the native probe before running it with `--skip-build`.
The web command is `node web/test/platform/agent/service-probe.mjs`. The iOS command is
`swift test --package-path apps/ios/WindmillKit --skip-build --filter CoachLocalProbeTests`;
use the same scratch and cache paths as the build. Each command runs from its checkout root.

Store the command as a JSON argv array in a file. A private database configuration file supplies
`DATABASE_URL` for a PostgreSQL role that can create throwaway databases. Neither file is committed.

```sh
python3 tools/coach-e2e/run.py \
  --database-admin-file /private/tmp/coach/database.json \
  --backend-binary /private/tmp/coach/backend/windmill_server \
  --ai-binary /private/tmp/coach/ai/windmill-ai \
  --command-file /private/tmp/coach/web-command.json \
  --client-cwd "$PWD" --surface web --scratch /private/tmp/coach/web-proof
```

The scratch directory must be empty. The harness bounds each client process to 60 seconds and each
provider barrier to 90 seconds. It kills the driver's complete process tree before recovery, including
native test runners that start their own process group. Run the whole command under the build coordinator's bounded gate
when another task shares the machine.

Eight cases cover two rounds with a read and a write, a transient refusal with an identical retry,
a cut stream resumed by cursor, an admitted first request replaced by an HTML 502, an HTML 502
while reading by cursor, Stop before a tool terminal, a process killed during the final
round and a process killed before a tool terminal. Recovery starts a new client process and reads
the existing call; it cannot dispatch a new call or repeat an ability. Every case checks one settled
ledger charge per call, no duplicate visible text, no unexpected client failure report, and a cleared
terminal mark. The proxy cases replace a successful upstream response after admission, so a passing
retry proves the client read the same charged call.

`evidence.json` holds bounded outcomes, request methods and paths, and ledger assertions. The pass
issuer and AI logs are scanned for the synthetic private question, session credential and issued
passes. Probe configuration files containing the session are removed during cleanup. Remaining
scratch files contain only synthetic test data and can be removed after reading the evidence.

The probe host persists only its visible values, execution identities and recovery mark. Working
requests, prompts, passes, carries and full tool results stay in memory. Product integration and
paid-provider acceptance are separate from this library proof.

## Roadmap Coach on a local stack

`room_stack.py` and `gym_stack.py` start the server and no product's service, so nothing on them syncs: they wait for the
roadmap and gym services beside the server. `run.py` above needs neither.

`room_stack.py` runs Roadmap Coach's local stack for a phone's suite or for the web: the C++ backend serving roadmap
through the sync engine, signing passes for `roadmap.coach` and issuing installations, the Rust
AI service, a provider it plays and one origin in front of both, its databases, listeners and processes those of
[`tools/local-stack`](../local-stack/local_stack.py), which Talk's stack shares. It creates its databases
(`--database-prefix`), signs a throwaway account in, and has `room_seed.mjs`, a browser on the web's domain and sync
engine, plant *Learn to sail* and begin two conversations about it, the second answered by a proposal the web's domain
mints, of a new step and a rewritten description. The provider reads the roadmap a conversation is about with `get_tree`,
then answers in words, for a question "add a subtask: <words>" calls `update_node` and then says nothing, and for any
question asked from the New step form calls `draft_step` and then says nothing.

```sh
python3 tools/coach-e2e/room_stack.py --backend-binary <build>/windmill_server --ai-binary <target>/windmill-ai \
  --scratch <empty folder> --command-file <argv.json> --ports 8302 8303 8304 8305 8306
```

The ports are, in this order, the backend's, the AI service's, the provider's, the AI service's internal and the phone's
origin; a port already taken stops the run before it starts anything. At its end and on TERM, INT, HUP or ALRM the run removes
its session file, then stops the processes it started by their process groups and drops its databases; a run killed
with SIGKILL leaves them, as the Talk stack's README says.

### A phone's suite

The suite the command file names reads `WM_COACH_E2E_SERVER` and `WM_COACH_E2E_SESSION` (a file of the account, its session
and its email), and the `TEST_RUNNER_` copies Xcode forwards; the iPhone's is `RoadmapCoachIntegrationFlowTests`, skipped
without them. Once the suite has run, `room_seed.mjs read-back`, a second browser of the account, reads by sync the proposal
applied and its new step.

`evidence.json` counts the passes the backend signed, the calls through the origin and the Coach and proposal events the
phone sent to `/v1/events`, says whether the browser read the proposal applied, and fails the run where a client sent a
backend credential toward the AI service (the origin removes it there, as production's proxy does), the browser did not read the proposal applied, no review opening or decision of a proposal arrived,
or a log holds what it must not. Every log the stack writes (`backend.log`, `ai.log`, `web.log`, `seed.log`, `suite.log`,
`origin.log`, `provider.log`, `events.log`, `sentry.log`) is searched for the session, for each pass signed through the
origin and for each installation credential issued through it. A read-back that runs past its time reads nothing, and the evidence is written all the same. The seed's
output is in `seed.log`, the suite's in `suite.log`.

### The web

`--web-root <a built web app>` serves it on `--web-port` (5302) with `web/scripts/serve-built.mjs`, which sends every API
route to the stack's origin. That origin sends the AI service's routes to it and every other route to the backend, a
socket's upgrade among them, so the page, the pass door, the installation routes and the AI routes answer on one origin, as
production's do. The backend takes the web origin as the app's (`WINDMILL_APP_URL`) and allows it beside the phone's
(`WINDMILL_ALLOWED_ORIGINS`): the pass door believes a cookie only under an allow-listed `Origin`. A suite reads the web
origin in `WM_COACH_E2E_WEB`.

Build the app from `web/` with no `VITE_API_BASE_URL`, so every request is the page's own origin's:

```sh
node node_modules/vite/bin/vite.js build --outDir <folder> --emptyOutDir
```

With no `--command-file` the stack runs no suite: it prints `serving` with its two origins and the session file, and stays
up until it is sent TERM, INT, HUP or ALRM or `--suite-seconds` pass. It then removes what it made, the session file with
it, writes `evidence.json`, and fails only where a client sent a backend credential toward the AI service or a `.log` or
`.json` file in its scratch folder holds the session, a pass or an installation credential.

```sh
python3 tools/coach-e2e/room_stack.py --backend-binary <build>/windmill_server --ai-binary <target>/windmill-ai \
  --scratch <empty folder> --web-root <folder> --web-port 5302 --ports 8302 8312 8322 8332 8342
```

Signed-out AI is on, and the backend reads the client's address from the connection (`AI_INSTALLATION_PROXY_MODE=direct`):
a request that carries `X-Forwarded-For` is refused, the issue route as `invalid_client_address`, and neither origin adds
one. A signed-out browser asks as the pass door's refusals table says
([Coach engine](../../docs/foundation/coach-engine.md) §4.1):

```sh
curl -X POST <web origin>/v1/ai/installations -H 'Content-Type: application/json' -d '{}'
curl -X POST <web origin>/v1/ai/passes -H 'Content-Type: application/json' -H 'X-Windmill-Installation: <credential>' \
  -d '{"client":"web","use":"roadmap.coach","version":1}'
curl <web origin>/v1/allowance -H 'Authorization: Bearer <pass>'
```

## Gym Coach on a local stack

`gym_stack.py` runs gym Coach's local stack for the iPhone's suite: the C++ backend serving the gym through the sync engine
and its Share door, signing passes for `gym.coach` and issuing installations, the Rust AI service, a provider it plays and
one origin in front of both, on the parts of [`tools/local-stack`](../local-stack/local_stack.py). It signs a throwaway
account in that holds no Windmill One, so its month is the free tier's, and seeds nothing: each story makes what it needs
through Coach's own calls.

```sh
python3 tools/coach-e2e/gym_stack.py --backend-binary <build>/windmill_server --ai-binary <target>/windmill-ai \
  --scratch <empty folder> --command-file <argv.json> --ports 8402 8403 8404 8405 8406
```

The ports are those of `room_stack.py`, in its order; the databases are on the Postgres socket in `/tmp`, on the port
`PGPORT` names or 5432. The provider plays a story by the question a turn's first content ends with (`Provider` names each): a question
answered in words, `create_routine`, `propose_routine_change` on the routine it made after `list_routines` names it,
`share_session` of the newest workout after `list_sessions` names it (Coach is not offered a workout's writes, so the
suite trains the routine on the phone first), a picture seen,
three full-body days created signed out and a change to the second, a round slow enough to stop, to lose the connection under or to end the app in,
and one after which the stack spends the rest of the account's month in its throwaway ledger, so the next question is
refused `subject_exhausted`. The origin cuts the
stream of the round asked to lose the connection after its third text event, once, so the phone reads the round's result
from where it broke. The provider takes the backend's mail too (`RESEND_BASE_URL`): a mailed code's row in `magic_links` takes
`482913` before the phone hears of it, so a suite signs in with the code every played server takes.

The suite reads `WM_COACH_E2E_SERVER`, `WM_COACH_E2E_SESSION`, `WM_COACH_E2E_SENTRY`, `WM_ANONYMOUS_COACH_SERVER` and
`WM_GYM_E2E_SENTRY`, and the `TEST_RUNNER_` copies Xcode forwards: the iPhone's are `GymCoachIntegrationFlowTests`, skipped
without them, and
`GymAnonymousCoachFlowTests.testSignedOutCoachCreatesRoutinesKeepsAndContinuesSignedIn`. Both Sentry values name a DSN on the
origin, so the phone's reports reach the stack. `evidence.json` counts the passes signed, the calls, the pictures put and
the shares through the origin, the results read again, the Coach events and the Sentry reports the phone sent, and fails
the run where the phone sent a backend credential toward the AI service,
one the origin took off an upgrade included, a log holds
the session, a pass or a credential, a log other than the suite's holds a question, an answer or a name the stories wrote
or the account's email, no pass was signed, the phone put no picture, shared nothing, read no cut round's result or told no
`coach_turn`, or it sent any Sentry report or one the stack could not read: no story causes one.
