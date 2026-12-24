---
name: verify
description: Run the whole of Windmill locally (the C++ server, the roadmap, gym, journal and AI services and the web app behind one origin) and drive it end-to-end, including MCP edits against a live browser page.
---

# Verifying Windmill locally

## Launch

`tools/local-stack/local_stack.py` starts everything behind one origin, which routes as production's Caddy does: it reads
`backend/deploy/Caddyfile`. Postgres must be up (`pg_isready`); every program gets a throwaway database of its own.

```sh
# 1. Build what changed; a stale program silently lacks newer wiring
cmake -S backend -B backend/build && cmake --build backend/build --target windmill_server -j 8
for service in roadmap gym journal ai; do (cd services/$service && cargo build --bin windmill-$service); done   # each on its own toolchain

# 2. Run it, with the web app on vite (or `--web <the folder of a built one>`)
python3 tools/local-stack/local_stack.py --scratch <empty folder> --web vite
```

It prints `serving` with what the recipes below use, and serves until TERM, INT, HUP or ALRM, when it stops what it started and
drops its databases:

- `WM_STACK_ORIGIN`, `http://127.0.0.1:18600`: the web app and every door, `/roadmap/…`, `/gym/…` and `/journal/…` of the three
  services, `/v1/calls` and the AI service's others, and everything else the server's.
- `WM_STACK_SESSION`: a file `{account, token, email}` of `john@example.com`, signed in and holding Windmill One.
- `WM_STACK_MAIL`: the played mail provider, which answers the last link an address was sent.

The programs listen on the 17 ports from `--first-port`, in the order `LISTENERS` lists them; ask one alone only to see past the
origin. A second stack needs a `--first-port` and a `--database-prefix` of its own. `--programs <folder>` takes the five programs
from one folder instead of where the checkout builds them. Each program's log is in the scratch folder, by its name.

- Stop the stack, a server or a test run **by the process id you started**. Never `pkill -f windmill_server`: several agents
  share this machine and it takes all of theirs too. A stack killed with SIGKILL leaves its programs and its databases: stop them
  by port (`lsof -ti tcp:<port> -sTCP:LISTEN | xargs kill`) and `dropdb -h /tmp` each one of its prefix.
- The subscription service is not in the stack, which answers its doors 502: [RUNNING.md](../../../backend/RUNNING.md#the-subscription-service)
  runs it. To run one program with a setting of your own, start it by hand as RUNNING.md says.

`tools/web-e2e/web_stack.py --scratch <empty folder>` runs the web on that stack in Chromium: a roadmap, a finished workout and a
page made signed out join the account signed in to, a second browser shows them, and signing out leaves nothing behind.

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

## Signing in

The stack's `john@example.com` is signed in already. Every door takes his session as a bearer or as the `wm_session` cookie:

```sh
ORIGIN=http://127.0.0.1:18600; MAIL=http://127.0.0.1:18612
ACCOUNT=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["account"])' <scratch>/session.json)
SECRET=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["token"])' <scratch>/session.json)
curl -s $ORIGIN/v1/me -H "Authorization: Bearer $SECRET"
```

In a browser, set the cookie before the first page opens (over CDP, `Network.setCookie {name:'wm_session', value:…,
url:'http://127.0.0.1:18600'}`), or sign in as a person does: ask for a link in the app, then open what the mail provider holds,
which it answers once. A phone types a code instead, `482913` for every address.

```sh
curl -s $MAIL/links/jane@example.com      # {"link": "http://127.0.0.1:18600/#/auth?token=…"}
```

## Driving MCP

Roadmap's MCP is at `/roadmap/mcp` and gym's at `/gym/mcp`; journal has none. A **personal MCP key** opens both and acts as the
account that minted it. `initialize` answers the `Mcp-Session-Id` every later call to that service must carry.

```sh
KEY=$(curl -s $ORIGIN/v1/mcp-keys -H "Authorization: Bearer $SECRET" -H 'content-type: application/json' -d '{"name":"verify"}' \
  | python3 -c 'import json,sys;print(json.load(sys.stdin)["token"])')
mcp() {   # mcp <roadmap|gym> <tool> '<arguments JSON>'
  SID=$(curl -si $ORIGIN/$1/mcp -H "Authorization: Bearer $KEY" -H 'content-type: application/json' \
    -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"verify","version":"0"}}}' \
    | grep -i '^mcp-session-id' | tr -d '\r' | awk '{print $2}')
  curl -s $ORIGIN/$1/mcp -H "Authorization: Bearer $KEY" -H "Mcp-Session-Id: $SID" -H 'content-type: application/json' \
    -d "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"$2\",\"arguments\":$3}}"
  echo
}
mcp roadmap roadmap_create_tree '{"title":"Scratch"}'      # its page is $ORIGIN/#/app/<treeId>, open to the same account alone
mcp gym gym_list_routines '{}'
```

`tools/list` lists what the bearer's grant allows. A refused call still answers JSON-RPC success: `result.isError` is true and
the content is a sentence naming the next call, with no machine code. `gym_start_session` joins a workout already open, so
compare the id it answers with the one you sent.

## As a device syncs

Each product syncs with its own service: `/<product>/v1/sync/hello`, `push`, `pull` and the `live` WebSocket. Every request
carries `Sync-Schema`, the version in `packages/api-contract/<product>/sync/<product>.registry.json`; without it the answer is
400, and a version below the registry's minimum is refused. A push names a replica (`rp_` + 32 hex) and numbered intents; a stamp
is `ms:counter:actor`, the actor `r_` + 12 `[a-z0-9]`. A weigh-in is the smallest record:

```sh
SCHEMA="Sync-Schema: $(python3 -c 'import json; print(json.load(open("packages/api-contract/gym/sync/gym.registry.json"))["version"])')"
NOW=$(python3 -c 'import time;print(int(time.time()*1000))'); STAMP="$NOW:0:r_verifyprobe"
sync() { curl -s $ORIGIN/gym/v1/sync/$1 -H "Authorization: Bearer $SECRET" -H "$SCHEMA" -H 'content-type: application/json' -d "$2"; echo; }
sync push "{\"replica\":\"rp_$(openssl rand -hex 16)\",\"account\":\"$ACCOUNT\",\"ackThrough\":0,\"intents\":[{\"n\":1,\"scope\":\"self/gym\",\"d\":[
  {\"t\":\"weighin\",\"id\":\"$(date -u +%F)\",\"life\":[\"alive\",\"$STAMP\"],\"f\":{\"kg\":[80.4,\"$STAMP\"],\"recordedAt\":[$NOW,\"$STAMP\"]}}]}]}"
sync pull '{"scopes":[{"scope":"self/gym","cursor":null}]}'      # every row as a new device reads it
```

A result is `ok` with its `seq`, or `refused` with a `code`. The records are in each product's registry, and admitted examples in
the `corpus` beside it.

## Browser checks

Use the [roadmap capture rig](../../../web/scripts/roadmap-rig/APPARATUS.md) for authenticated
desktop/phone screenshots, selection checks and caption measurements, on the stack above. It waits for explicit scene
settlement; the canvas's continuous animation loop makes page-idle checks unsuitable.
Use its [shared browser proof contract](../../../web/scripts/roadmap-rig/APPARATUS.md#shared-browser-proof)
for visible-font/finite-animation settlement, current-subscribe baselines, live HTTP read-only
guards and bounded confirmation polls. Confirm the requested theme/view before settling pixels.

The rig uses SwiftShader and cannot establish hardware frame rate. Use a hardware-backed browser
for timing and native interactions. Check the reduced-motion preference before judging animation.
Keep browser sessions bound to the account MCP acts as.

## Coach and Talk

Their stacks are the same one with a provider they play in front of the AI service, for a phone's suite or for the web:
`room_stack.py` and `gym_stack.py` ([Coach](../../../tools/coach-e2e/README.md)), `talk_stack.py` and `web_talk_stack.py`
([Talk](../../../tools/talk-e2e/README.md)).

## The iPhone against the stack

A suite is told the stack by variables, each prefixed `TEST_RUNNER_` for `xcodebuild`, and skips without them.
`JournalIntegrationFlowTests` reads the server from `WM_JOURNAL_E2E_SERVER` and a session file from `WM_JOURNAL_E2E_SESSION`: the
origin and the session of the stack above.

Gym's run on `python3 tools/gym-e2e/drive_stack.py --scratch <empty folder> --command-file <argv.json>`, the command written as the
Roadmap room's below. Each case that reads the server has an account of its own in the file `WM_GYM_E2E_IDENTITIES` names, with the
session file its launch signs in from (`session`) and the key it reads gym's MCP with (`key`): `signed`, whose log is empty; `adopt`
and `conflict`, with the link the server mailed, `conflict` with a workout open; `proposal` and `removal`, with what an agent proposed
(`WM_GYM_E2E_PROPOSAL`, `WM_GYM_E2E_REMOVAL`); and `loads`, with a routine a load (`WM_GYM_LOAD_CASES`). A case uses up what it is
given, so a second run needs a fresh stack. The server has no AI, as the routine case expects, and its mail to
`gym-mail-failure@example.com` fails, as the adopt case expects: that request's two `ERROR` lines are the only ones a clean run logs.
`WorkoutActivityFlowTests` runs there too; Coach's own, `GymCoachIntegrationFlowTests` and `GymAnonymousCoachFlowTests`, on `gym_stack.py`.

### The iOS Roadmap room against the backend

Three suites drive the room end to end (roadmap-ios.md §10) on `tools/roadmap-e2e/drive_stack.py`:
`RoadmapIntegrationFlowTests` (Share, Export and links), `RoadmapSyncIntegrationFlowTests` (a roadmap
joined at sign-in, a browser and the phone editing at once, Set Aside, a delete as the app leaves at once, a pasted plan,
pasted steps, Activity) and `RoadmapCoachIntegrationFlowTests` (Coach's turns, a direct write, a
proposal applied away from the server, a signed-out conversation joined at sign-in). It needs `web/node_modules` (clone it or
`npm ci`, never a symlink) and Chromium (`npx playwright install chromium` in `web/`).

Write the suite's command as a JSON argv array, then run the stack with it from the repository root, on a simulator of
your own with the tests built (`build-for-testing`) into your own DerivedData. The suite inherits the stack's
environment, so `DEVELOPER_DIR` names Xcode where `xcode-select` names the Command Line Tools:

```sh
cat > <folder>/drive.json <<'EOT'
["xcodebuild", "test-without-building",
 "-xctestrun", "<DerivedData>/Build/Products/Windmill_iphonesimulator27.3-arm64.xctestrun",
 "-destination", "id=<your simulator>", "-resultBundlePath", "<folder>/drive.xcresult",
 "-only-testing:WindmillUITests/RoadmapIntegrationFlowTests", "-only-testing:WindmillUITests/RoadmapSyncIntegrationFlowTests",
 "-only-testing:WindmillUITests/RoadmapCoachIntegrationFlowTests",
 "-test-timeouts-enabled", "YES", "-default-test-execution-time-allowance", "600"]
EOT
DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer perl -e 'alarm shift; exec @ARGV' 9000 python3 tools/roadmap-e2e/drive_stack.py \
  --scratch <empty folder> --command-file <folder>/drive.json --suite-seconds 7200 > <folder>/drive.log 2>&1
```

It exits with the suite's code, 124 where the suite ran past `--suite-seconds`, and fails where a client sent a credential of the
server's toward the AI service or a log holds a session, a pass or a credential. With no `--command-file` it serves for driving by
hand: once it prints `serving`, `<scratch>/suite.json` holds the variables.

- `WM_ROADMAP_E2E_SERVER` and `WM_COACH_E2E_SERVER`: an origin of the phone's own (`phone` in `LISTENERS`), which a case can take
  away, every request closed unanswered and every socket ended, give back, or have answer a route 500 a number of times.
- `WM_ROADMAP_E2E_WEB`: the origin nothing breaks, where the web app is.
- `WM_ROADMAP_E2E_SENTRY`: a DSN on the phone's origin, which keeps its envelopes.
- `WM_ROADMAP_E2E_CONTROL`: the control listener. A case that begins there skips without it.
- `WM_ROADMAP_E2E_OWNER` and `WM_ROADMAP_E2E_READER`: session files of two accounts, the owner's holding
  `WM_ROADMAP_E2E_ROADMAP`, *E2E Plan*, which a browser planted with *Learn to sail*'s steps.
- `WM_COACH_E2E_SESSION` and `WM_COACH_E2E_EMAIL`: the Coach suite's account, with *Learn to sail* and its two
  conversations seeded.

`RoomsIntegrationFlowTests` runs there too, the phone's three rooms against their services: a door from outside over a changed
form, what a sign-in's Discard and two refused workouts leave, and gym's service alone stopped or finding the phone too old,
which a case asks of the control (`fault/service`).

A case begins at the control with accounts of its own, of the stack's 80, which all hold Windmill One; the room's suites take 17
and `RoomsIntegrationFlowTests` one a case, and once they are spent a case fails saying so: start a fresh stack. The sharing
suite's first case and the Coach suite's first two change the stack's shared accounts, so they run once on a fresh stack. A
browser of an account plants, edits, deletes or reads its roadmaps (`browser.mjs`, the web's sync engine and roadmap domain in
Node), an agent of it trains (`train`), a product's service is read for what it holds of the account (`held`), and a page of the
web app opens signed out in Chromium (`page.mjs`), each for 150 s at most.

A case ends by writing `<scratch>/cases/<test>/` (`-2`, `-3` for a rerun): the phone's events (`events.json`), what the server and
roadmap's service wrote (`writes.log`), the origin's requests, the Sentry events, the errors of its browsers, and what `page.mjs`
showed. It fails where an event its steps emit did not arrive, and where its events or its envelopes hold a title or a step it
wrote, an id its browsers planted, an email the stack signed in, or an address of the stack (`leaks.json`).

## What the servers saw

The server logs one `write {…}` line for each write, with its `operation`, `product`, `door`, `outcome` and `duration_ms`, and no
content; each service logs JSON lines of its own, the same way. Product events land in the server's `events` table, in the
stack's database `wm_stack_server`: `psql -h /tmp wm_stack_server -c "select name, props from events order by id desc limit 20"`.
No program has a Sentry sink here.
