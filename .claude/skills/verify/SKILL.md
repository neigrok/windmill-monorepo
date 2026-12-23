---
name: verify
description: Run the full Windmill stack locally (Postgres + the C++ server + the roadmap service + vite) and drive it end-to-end, including MCP edits against a live browser page.
---

# Verifying Windmill locally

## Launch

```sh
# 1. Postgres — db `windmill`; schema.sql is idempotent, re-apply after pulling
pg_isready
psql windmill -f backend/db/schema.sql

# 2. Backend — rebuild first; a stale binary silently lacks newer wiring
cmake --build backend/build --target windmill_server -j 8
cd backend && set -a && . ./.env && set +a && ./build/windmill_server
# Override one variable for a session by sourcing first, then prefixing just that one:
cd backend && set -a && . ./.env && set +a && WINDMILL_LOG_LEVEL=DEBUG ./build/windmill_server

# 3. The roadmap service, when the change touches a roadmap: this starts it on 8086 beside the server, in place of step 2,
#    with secrets of their own for the run. Its database first (backend/RUNNING.md §2)
cargo build --manifest-path services/roadmap/Cargo.toml --bin windmill-roadmap
web/scripts/roadmap-rig/start-backend.sh

# 4. Frontend — vite.config.js pins port 5173. The last two send it to the roadmap service
cd web && npm run dev
cd web && VITE_ROADMAP_API_BASE_URL=http://localhost:8086 VITE_ROADMAP_RAILS=own npm run dev

# 5. Subscription service, when the change touches it — its own database and role first
#    (backend/RUNNING.md §2); it migrates the ledger before it listens. The test root lets its App
#    Store door believe what app_store_test_signer signs; without it the door trusts Apple's root alone
cd services/subscriptions && SUBSCRIPTIONS_PUBLIC_ADDRESS=127.0.0.1:8082 \
  SUBSCRIPTIONS_INTERNAL_ADDRESS=127.0.0.1:8083 SENTRY_ENVIRONMENT=local \
  SUBSCRIPTIONS_DATABASE_URL="postgresql:///windmill_subscriptions?host=/tmp&user=windmill_subscriptions" \
  SUBSCRIPTIONS_APP_STORE_TEST_ROOT=tests/fixtures/app_store/test-chain/root.cer \
  cargo run --bin subscriptions
curl -s localhost:8083/health   # {"status":"ready"} while the ledger answers, 503 otherwise

# 6. A notification as Apple posts it, from services/subscriptions/: 200, kept and applied
#    (backend/RUNNING.md, "The subscription service", reads the inbox and events back)
SIGNED=$(cargo run -q -p app_store_test_signer < tests/fixtures/app_store/test-payloads/started.json)
curl -s -w '%{http_code}\n' localhost:8082/v1/stores/app-store/notifications \
  -H 'content-type: application/json' -d "{\"signedPayload\":\"$SIGNED\"}"

# 7. AI service, when the change touches what the backend asks of it — its own database and role first
#    (backend/RUNNING.md §2). With AI_INTERNAL_URL=http://127.0.0.1:8085 and the same AI_FUNDING_SECRET in
#    backend/.env, each paid production period the feed records is funded there: a payload signed with
#    "environment": "Production" in its notification's data, its hint naming a real account, lands a period_grants
#    row the backend's `subscription.grant.deliver` line calls `funded` and the service's `grant.fund` line `ok`
cd services/ai && AI_ENVIRONMENT=development AI_PUBLIC_ADDRESS=127.0.0.1:8084 AI_INTERNAL_ADDRESS=127.0.0.1:8085 \
  AI_DATABASE_URL="postgresql:///windmill_ai?host=/tmp&user=windmill_ai" AI_PASS_KEYS='{}' \
  AI_CARRY_KEY=<43 base64url characters> AI_FUNDING_SECRET=<32+ characters> AI_OPERATOR_SECRET=<another> \
  cargo run --bin windmill-ai
curl -s localhost:8085/health
```

Env comes from `backend/.env` (gitignored; `.env.example` documents every variable). Do not paste
a multi-variable incantation onto the command line.

- Stop the server **by port**: `lsof -ti tcp:<port> -sTCP:LISTEN | xargs kill`. Never `pkill -f windmill_server`
  — several agents share this machine and it takes all of their backends too.
- Stop a test run you started **by the PID you started**, or by the full path of the binary in your own build
  directory (`pgrep -f "$PWD/build-x/windmill_adapters_tests"`). Never by its name alone: other sessions run the same
  suites, and `pgrep -f windmill_adapters_tests | xargs kill` kills their runs and the shells that hold them.
- **Pin the two ports: backend 8088, vite 5173.** Outside a production build
  `web/src/shell/apiBase.js` falls back to `http://localhost:8088` unless `VITE_API_BASE_URL` is set, and the server's own origin
  for the app — `WINDMILL_APP_URL`, `http://localhost:5173` when unset — is what lets the page's
  credentialed fetches through CORS and what every link it hands out starts with. Either one wrong and the page renders chrome and says *"Couldn't load this
  roadmap…"*, which reads like a broken tree. A second full stack therefore needs both overridden
  (`VITE_API_BASE_URL` at its backend, `WINDMILL_APP_URL` at its vite origin); otherwise
  give parallel agents disjoint ports for backend-only probing (curl/MCP) and keep 8088+5173 for
  whoever needs a browser.
- A throwaway database keeps a probe's rows away from everyone else's: `createdb -h /tmp <name>`,
  apply `schema.sql` to it, point `DATABASE_URL` at it, and `dropdb -h /tmp <name>` once the server
  on it is stopped.

## Backend suites

Run each recipe from the repository root. The first runs without Postgres, even if the shell has
database settings; the second creates and removes an isolated database. Both run serially.

The agent that launches a gate waits for its exit before handing work back. Keep the checked commit,
command, exit code and log in task scratch; an active process session id is not completion evidence.

Build a commit checked out into a reused worktree in a fresh build directory
(`cmake -S backend -B backend/build-<sha>`). A build directory carried across many commits can link
a `windmill_server` that corrupts its own memory while every suite still passes.

```sh
cmake -S backend -B backend/build
cmake --build backend/build -j8
env -u WM_PG_TEST -u DATABASE_URL \
  ctest --test-dir backend/build --parallel 1 -V
```

The four C++ suites are `domain`, `adapters`, `period_grants` and `carried_answer`;
the script checks beside them are listed in `backend/RUNNING.md` §7.

Each binary ends with `N/M cases passed, X stopped before the end, Y skipped, Z assertion(s)
failed`. Read all four numbers: *skipped* is never a pass, and a case a `REQUIRE` cut short counts
as *stopped before the end*. `--output-on-failure` prints nothing while green, so use `-V` when the
skip count is what you came for.

Postgres cases in `adapters` and `period_grants`, and the script checks that start the server, skip without
`WM_PG_TEST`. They require a fresh database, `DATABASE_URL` with `schema.sql`, share its tables and must run serially. Set
`WM_VERIFY_DB` to choose its name; the default includes the shell's process id.

```sh
(
  set -eu
  cmake -S backend -B backend/build
  cmake --build backend/build -j8
  WM_VERIFY_DB=${WM_VERIFY_DB:-wm_verify_$$}
  createdb -h /tmp "$WM_VERIFY_DB"
  trap 'dropdb -h /tmp "$WM_VERIFY_DB"' EXIT
  DATABASE_URL="postgresql:///$WM_VERIFY_DB?host=/tmp"
  psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f backend/db/schema.sql
  WM_PG_TEST=1 DATABASE_URL="$DATABASE_URL" ctest --test-dir backend/build --parallel 1 -V
)
```

The Docker build runs the first gate without a database; backend CI then runs the C++ suites
with Postgres cases in that image against Postgres 16. A change to a repository,
write door or table gets its full run there, on the pull request; run the Postgres recipe here to chase
a case that failed. The subshell removes its database on success or failure.

## Signing in without mail

`sessions.token_hash` is a plain `sha256(secret)` hex digest, so mint a session directly and skip
the magic-link flow:

```sh
SECRET=$(openssl rand -hex 24); HASH=$(printf '%s' "$SECRET" | shasum -a 256 | awk '{print $1}')
PROBE_USER_ID=$(uuidgen | tr 'A-Z' 'a-z')
NOW=$(python3 -c "import time;print(int(time.time()*1000))")
psql windmill -q -c "INSERT INTO users (id,email) VALUES ('$PROBE_USER_ID','probe-$RANDOM@example.com')"
psql windmill -q -c "INSERT INTO sessions (token_hash,user_id,expires_ms) \
  VALUES ('$HASH','$PROBE_USER_ID',$((NOW+86400000)))"
# either credential works — the caller seam reads the cookie OR the bearer:
curl -s localhost:8088/v1/me -H "Authorization: Bearer $SECRET"
```

Deleting the `users` row cascades to its sessions, keys and grants. A product's records are its service's, in the service's own
database: `DELETE /v1/me` and the erasure that follows take them (backend/RUNNING.md §4), a `DELETE` in `psql` does not. For
complete teardown, stop the server and drop its throwaway database as described under Launch.

## Driving MCP

Each product's MCP is its service's: HTTP JSON-RPC, roadmap's at `localhost:8086/roadmap/mcp`. A **personal MCP key** opens it
and acts as the account that minted it, with no restart. Mint one with any session of that account: the server's
`POST /v1/mcp-keys` answers the key's `token` once. A session is required: `initialize` returns the `Mcp-Session-Id` every
later call must carry.

```sh
MCP=$(curl -s -X POST localhost:8088/v1/mcp-keys -H "Authorization: Bearer $SECRET" \
  -H 'content-type: application/json' -d '{"name":"verify"}' \
  | python3 -c 'import json,sys;print(json.load(sys.stdin)["token"])')
SID=$(curl -si localhost:8086/roadmap/mcp -H "Authorization: Bearer $MCP" -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"verify","version":"0"}}}' \
  | grep -i mcp-session-id | tr -d '\r' | awk '{print $2}')
mcp() {   # mcp <tool> '<arguments JSON>'
  curl -s localhost:8086/roadmap/mcp -H "Authorization: Bearer $MCP" -H "Mcp-Session-Id: $SID" -H 'content-type: application/json' \
    -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"$1\",\"arguments\":$2}}"
  echo
}
mcp roadmap_create_tree '{"title":"Scratch"}'
```

`tools/list` lists what the bearer's grant
allows. A refused call still answers JSON-RPC success: `result.isError` is true and the content is a
sentence naming the next call, with no machine code.

### Scratch trees

Make scratch trees with `roadmap_create_tree`, never raw SQL. Open at `localhost:5173/#/app/<treeId>`.
Clean up afterwards with `roadmap_delete_tree`.

A tree belongs to the account MCP acts as, and the page must be that same user or the tree reports
"Couldn't load this roadmap". Act as the browser's user rather than doing ownership surgery in SQL:

1. **Mint a browser session.** Local mail can't send (502, no Resend key), but
   `magic_links.token_hash` is a plain `sha256(secret)`, so write your own row and redeem it:
   ```sh
   LINK=$(openssl rand -hex 24); HASH=$(printf '%s' "$LINK" | shasum -a 256 | awk '{print $1}')
   NOW=$(python3 -c "import time;print(int(time.time()*1000))")
   psql windmill -q -c "INSERT INTO magic_links (token_hash,email,created_ms,expires_ms) \
     VALUES ('$HASH','dev@example.com',$NOW,$((NOW+900000)))"
   curl -si -X POST localhost:8088/v1/auth/verify -H 'content-type: application/json' \
     -H 'Origin: http://localhost:5173' -d "{\"token\":\"$LINK\"}"   # → Set-Cookie: wm_session=…
   ```
   Use a domain with a dot — the email validator rejects `dev@localhost` as unfinished.
2. **Mint a personal MCP key with that cookie's value as the bearer**, then `roadmap_create_tree` +
   `roadmap_import_subgraph`. The tree is natively owned by the signed-in browser user, so
   `#/app/<id>` works and shows the owner surfaces (edit rows, add-step, share).
3. Set the cookie before navigating — over CDP that is `Network.setCookie {name:'wm_session',
   value:…, domain:'localhost', path:'/'}`.

## Browser checks

Use the [roadmap capture rig](../../../web/scripts/roadmap-rig/APPARATUS.md) for authenticated
desktop/phone screenshots, selection checks and caption measurements. It waits for explicit scene
settlement; the canvas's continuous animation loop makes page-idle checks unsuitable.
Use its [shared browser proof contract](../../../web/scripts/roadmap-rig/APPARATUS.md#shared-browser-proof)
for visible-font/finite-animation settlement, current-subscribe baselines, live HTTP read-only
guards and bounded confirmation polls. Confirm the requested theme/view before settling pixels.

The rig uses SwiftShader and cannot establish hardware frame rate. Use a hardware-backed browser
for timing and native interactions. Check the reduced-motion preference before judging animation.
Keep browser sessions bound to the account MCP acts as.

## Gym and journal

Their services, `services/gym` and `services/journal`, have no binary to run yet, so neither product can be driven end to end
against a backend: their own suites, the shared vectors and the clients' suites on fakes are what there is.

## The iPhone against a backend

`apps/ios/App/UITests/GymIntegrationFlowTests.swift` and `JournalIntegrationFlowTests.swift` read a server from
`WM_GYM_E2E_SERVER` and `WM_JOURNAL_E2E_SERVER` and skip without them, or run on the app's in-process model server. Leave them
unset until the product's service runs.

### The iOS Roadmap room against the backend

The stack below starts no roadmap service yet: its phone and browsers would sync at the server, which serves no product. Until
`tools/coach-e2e/room_stack.py` starts one beside the server, no case that syncs a roadmap can pass on it.

Three suites drive the room end to end (roadmap-ios.md §10) on `tools/roadmap-e2e/drive_stack.py`:
`RoadmapIntegrationFlowTests` (Share, Export and links), `RoadmapSyncIntegrationFlowTests` (a roadmap
joined at sign-in, a browser and the phone editing at once, Set Aside, a held delete as the app leaves, a pasted plan,
pasted steps and their Undo, Activity) and `RoadmapCoachIntegrationFlowTests` (Coach's turns, direct write and Undo, a
proposal applied away from the server, a signed-out conversation joined at sign-in). The stack is Roadmap Coach's
(`tools/coach-e2e/room_stack.py`): the backend over throwaway databases, the AI service and the provider it plays, and
the phone's one origin; beside them the web app on vite, a mail sink noting which address the backend mailed a sign-in
code, and a control listener. It runs a `windmill_server` built as *Backend suites* above builds it (`cmake -S backend -B
<build>`, then `cmake --build <build> --target windmill_server`) and a `windmill-ai` built in `services/ai` (`cargo build
--release --bin windmill-ai`, the binary *Launch* step 6 runs). It needs `web/node_modules` (clone it or `npm ci`, never a
symlink) and Chromium (`npx playwright install chromium` in `web/`).

A case begins at the control with accounts of its own. The stack has 80, every one named in the backend's owner list
when it starts, so each holds Windmill One; a full drive takes 17, the sharing suite's owner and reader and the 15 its
cases begin with, and a case begun once they are spent fails saying so: start a fresh stack. A case signs in with the
fixture code `482913`: once the backend has mailed the account a code, the stack adds a newer one as the backend's
resend does, so the code the backend minted reaches no test and no log. Each launch names one of two scenarios,
`gym-e2e-roadmap` signed in or `gym-e2e-anonymous-roadmap` signed out, and a scenario's fresh launch removes its storage
and its keychain's sessions and AI installation, so the cases run in any order and again against one stack, and a drive
leaves the phone one of each. The sharing suite's first case and the Coach suite's first three change the stack's shared
accounts, so they run once on a fresh stack. A browser of an account plants, edits, deletes or reads its roadmaps
(`browser.mjs`, the web's sync engine and roadmap domain in Node), and a page of the web app opens in Playwright's
Chromium signed out (`page.mjs`); each runs in a process group of its own for 150 s at most, and a call it outlasts
fails naming it.

Write the suite's command as a JSON argv array, then run the stack with it from the repository root, on a simulator of
your own with the tests built (`build-for-testing`) into your own DerivedData. The suite inherits the stack's
environment, so `DEVELOPER_DIR` names Xcode where `xcode-select` names the Command Line Tools:

```sh
cat > <folder>/drive.json <<'EOF'
["xcodebuild", "test-without-building",
 "-xctestrun", "<DerivedData>/Build/Products/Windmill_iphonesimulator27.3-arm64.xctestrun",
 "-destination", "id=<your simulator>", "-resultBundlePath", "<folder>/drive.xcresult",
 "-only-testing:WindmillUITests/RoadmapIntegrationFlowTests", "-only-testing:WindmillUITests/RoadmapSyncIntegrationFlowTests",
 "-only-testing:WindmillUITests/RoadmapCoachIntegrationFlowTests",
 "-test-timeouts-enabled", "YES", "-default-test-execution-time-allowance", "600"]
EOF
DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer perl -e 'alarm shift; exec @ARGV' 9000 python3 tools/roadmap-e2e/drive_stack.py \
  --backend-binary <build>/windmill_server --ai-binary <target>/release/windmill-ai --scratch <empty folder> \
  --database-prefix wm_drive_<yours>_ --command-file <folder>/drive.json --suite-seconds 7200 > <folder>/drive.log 2>&1
```

The stack starts, runs the command with each variable below in its environment, and again prefixed `TEST_RUNNER_` as
Xcode passes it to the tests, then closes and prints `suite exit` with the suite's code and what it found in its logs; it
exits with the suite's code, 124 where the suite ran past `--suite-seconds`, and fails where a client sent a backend
credential toward the AI service or a log holds a session, a pass or a credential.
Its variables reach the suite whole; a shell that expands them word by word splits *E2E Plan*. The ports are 18088
(backend), 18092 (AI), 18094 (provider), 18093 (AI internal) and 18091 (the phone's origin), set with `--ports` in that
order, then 18095 (`--control-port`) and 15173 (`--web-port`). With no `--command-file` the stack serves until it is
stopped, for driving it by hand: once it prints `serving`, `<scratch>/suite.json`, readable by its owner alone from the
moment it exists, holds the same variables. A suite skips without them:

- `WM_ROADMAP_E2E_SERVER` and `WM_COACH_E2E_SERVER`: the phone's origin.
- `WM_ROADMAP_E2E_SENTRY`: the DSN `http://ios@127.0.0.1:18091/42`, whose envelopes the origin keeps.
- `WM_ROADMAP_E2E_CONTROL`: the control listener. The cases that begin there skip without it, *requires
  tools/roadmap-e2e/drive_stack.py*; the sharing suite's first case also runs on the isolated backend above, and the
  Coach suite's first three on `room_stack.py`.
- `WM_ROADMAP_E2E_WEB`: the web app's origin.
- `WM_ROADMAP_E2E_OWNER` and `WM_ROADMAP_E2E_READER`: session files of two accounts, the owner's holding
  `WM_ROADMAP_E2E_ROADMAP`, *E2E Plan*, which a browser planted with *Learn to sail*'s steps.
- `WM_COACH_E2E_SESSION` and `WM_COACH_E2E_EMAIL`: the Coach suite's account, with *Learn to sail* and its two
  conversations seeded.

The phone launches with `-telemetry -sentry-dsn $WM_ROADMAP_E2E_SENTRY`, so its events land in the stack's `events`
table and its reports at the origin. A case can take the phone's connection away (every request to the origin closed
unanswered and every socket ended, so the phone meets a server that does not answer, not *Offline*), give it back, and
answer a route 500 a number of times. When a case ends, the stack waits for the phone's events and reports to stop, then
writes `<scratch>/cases/<test>/` (`-2`, `-3` for a rerun): `events.json`, the phone's events (`props->>'platform'='ios'`);
`writes.log`, the server's `write {…}` lines; `requests.log`, the origin's; `sentry.json`, the Sentry events that
arrived; `leaks.json`; `browser.log`, the errors of the case's `browser.mjs` runs; `seed.log`, its Coach seeds and
read-backs (`room_seed.mjs`); and `page.log` and `page.png`, what `page.mjs` printed and showed. The case fails where its
events' labels, or its envelopes with their header's DSN aside, hold a title or step text it wrote, an id its browsers
planted, the email of an account the stack signed in, or `127.0.0.1` or `localhost`, the hosts every address of the stack
names; and where an event its steps emit did not arrive. When the stack closes, every `.log` and `.json` file in its
scratch folder, each case's among them, is searched for each session it signed in and each AI pass and installation
credential the origin carried, and any found fails the run.

The sharing suite's first case makes the owner's roadmap public in Share, copies its link, exports it and waits for
*Backed up*; signed in as the reader, it makes a roadmap, pastes the owner's link into its step's *Attach a Roadmap*, forks
it there and attaches the copy once it has arrived by sync; its events are `roadmap_verb`, `roadmap_export`,
`roadmap_tree_attach`, `fork_attempt` and `fork_claim` with mode instant. On the isolated backend above it reads `WM_ROADMAP_E2E_SERVER`, the session files
`WM_ROADMAP_E2E_OWNER` and `WM_ROADMAP_E2E_READER` (`account`, `email`, `token`, minted as *Signing in without mail* does) and `WM_ROADMAP_E2E_ROADMAP`,
a roadmap planted for the owner through MCP (`roadmap_create_tree`, then `roadmap_import_subgraph` with steps, links and
`progress`).

Beside the suites, the sharing case's export lands in the app's temporary folder (`xcrun simctl get_app_container
<simulator> works.windmill.app data`, then `tmp/roadmap-e2e.md`) and goes through the web's importer in Node
(`parsePlan`, `plantedRoadmap` and `ReplicaBirth.creation`). `curl http://127.0.0.1:18091/t/<id>` with no credential
answers the share route, a page that sends a browser to the web app's `/#/t/<id>`; the case of a roadmap made public on
the phone opens the web app's `/t/<id>` in Chromium and finds the roadmap's title and steps there.

The stack closes at its own end, on TERM, INT, HUP or ALRM, or once `--suite-seconds` pass: it removes its session files,
stops its processes and every script a control call is running, each by its process group, and drops its databases. A
stack killed with SIGKILL leaves them: stop its listeners by port and `dropdb -h /tmp` each `wm_drive_<yours>_` database.

## What the server saw

Every write logs one `write {…}` line with its `operation`, `product`, `door` (`rest`, `internal`,
`background`), `outcome` and `duration_ms`, and no content. Read them back from the server's output
(`grep 'write {'`). A product's service logs its own. Product events land in the `events` table:
`psql windmill -c "select name, props from events order by id desc limit 20"`. The backend's Sentry
client posts only to an `https` DSN, so a local run has no Sentry sink: leave `SENTRY_DSN` unset.
