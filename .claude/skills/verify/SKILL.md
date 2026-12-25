---
name: verify
description: Run the whole of Windmill locally (the C++ server, the roadmap, gym, journal and AI services and the web app behind one origin) and drive it end-to-end, including MCP edits against a live browser page.
---

# Verifying Windmill locally

One command starts everything, once its programs are built ([Launch](#launch)), for you to look at or call by hand:

```sh
python3 tools/local-stack/local_stack.py --scratch <empty folder> --web vite
```

A drive starts the same stack, runs one suite on it, says what the stack saw and stops it all again:

| Drive | Its suite |
|---|---|
| `tools/web-e2e/web_stack.py` | the web in Chromium: made signed out, joined to an account, seen in a second browser |
| `tools/talk-e2e/web_talk_stack.py` | the web's Talk in Chromium |
| `tools/local-stack/local_stack.py` | the iPhone's `JournalIntegrationFlowTests` |
| `tools/gym-e2e/drive_stack.py` | the iPhone's `GymIntegrationFlowTests` and `WorkoutActivityFlowTests` |
| `tools/roadmap-e2e/drive_stack.py` | the iPhone's `RoadmapIntegrationFlowTests`, `RoadmapSyncIntegrationFlowTests`, `RoadmapCoachIntegrationFlowTests` and `RoomsIntegrationFlowTests` |
| `tools/coach-e2e/gym_stack.py` | the iPhone's `GymCoachIntegrationFlowTests` and `GymAnonymousCoachFlowTests` |
| `tools/talk-e2e/talk_stack.py` | the iPhone's `JournalTalkIntegrationFlowTests` |
| `tools/release-e2e/drive_stack.py` | the iPhone's `ReleaseFlowTests`, over a Release build, and the update from an earlier one |

A drive prints `suite exit <code>: <n> run, <n> failed, <n> skipped`, then what its stack saw. Its own exit code is the one to
judge by: 0 only if the suite passed, a case ran of every suite asked for, and the stack's own checks held. Where a suite
skipped whole, the drive names the variables it missed and the script that sets them.

## Launch

The stack is every program behind one origin, which routes as production's Caddy does: it reads `backend/deploy/Caddyfile`.
Postgres must be up (`pg_isready`); every program gets a throwaway database of its own.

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

Coach's and Talk's stacks play the AI provider, so no key is needed and nothing is paid. What each story and case does is in
[Coach](../../../tools/coach-e2e/README.md) and [Talk](../../../tools/talk-e2e/README.md). `tools/coach-e2e/room_stack.py` serves
Roadmap's Coach alone, for the web or for a phone.

## The iPhone

Three steps, for any suite of the table above.

1. Build the tests, into a DerivedData folder of your own:

   ```sh
   export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
   cd apps/ios/App && python3 Tools/generate_project.py
   xcodebuild build-for-testing -project Windmill.xcodeproj -scheme Windmill -destination 'generic/platform=iOS Simulator' \
     -derivedDataPath <DerivedData> ARCHS=arm64
   ```

2. Write the suite's command as a JSON array. Name a simulator of your own and the drive's suites:

   ```json
   ["xcodebuild", "test-without-building", "-xctestrun", "<DerivedData>/Build/Products/<the one .xctestrun there>",
    "-destination", "id=<your simulator>", "-resultBundlePath", "<folder>/drive.xcresult",
    "-parallel-testing-enabled", "NO", "-testLanguage", "en", "-testRegion", "US",
    "-only-testing:WindmillUITests/GymIntegrationFlowTests"]
   ```

3. Run the drive with it, from the repository root:

   ```sh
   python3 tools/gym-e2e/drive_stack.py --scratch <empty folder> --command-file <folder>/drive.json --suite-seconds 3600
   ```

   Talk's also needs `--simulator` and `--cases` ([Talk](../../../tools/talk-e2e/README.md)).

The drive hands the suite its variables; you set none. A suite that runs past `--suite-seconds` ends with 124. `suite.log` in the
scratch folder is the suite's own; the drive's last lines, and where there is one its `evidence.json`, say what the stack saw. Every
run fails where a client sent a credential of the server's to the AI service, or where a log holds a session, a pass or a credential.

A case uses up the account it is given, so start a fresh stack for a second run.

### Gym

The stack makes an account for each case, with the open workout, the routines and the proposals it needs. It has no AI. One case has
its mail fail on purpose, so a clean run logs two `ERROR` lines and one `auth_request_code` report. Any other report fails the run.

### Roadmap, and the three rooms together

This drive needs `web/node_modules` (`npm ci` or a clone, never a symlink) and Chromium (`npx playwright install chromium` in
`web/`). With no `--command-file` it serves for driving by hand: `<scratch>/suite.json` then holds the variables.

The phone has an origin of its own here (`phone` in `LISTENERS`), which a case can take away, make fail a route, or make answer as
if one product's service were stopped or the phone too old. A case asks for that, for accounts, and for a browser or an agent of an
account at the control listener, `WM_ROADMAP_E2E_CONTROL`; `Control` in `drive_stack.py` lists what it answers.

The stack has 80 accounts. The Roadmap suites take 17 and `RoomsIntegrationFlowTests` one a case. When they are spent a case fails
and says so.

A case leaves what it did in `<scratch>/cases/<test>/` (`-2`, `-3` for a rerun): the phone's events, what the server and roadmap's
service wrote, the origin's requests, the Sentry reports, and its browsers' errors. It fails where an event it must cause did not
arrive, or where an event or a report holds a title, an id, an email or an address of the stack (`leaks.json`).

### The iPhone's Release build

The one drive that launches the app optimised, run before every TestFlight upload. It needs `web/node_modules` to fill its account.
Build the `WindmillRelease` scheme in place of `Windmill`, with this machine's addresses in the app:

```sh
export IOS_SENTRY_DSN=https://nonproduction@127.0.0.1:1/1
xcodebuild build-for-testing -project Windmill.xcodeproj -scheme WindmillRelease -configuration Release \
  -destination 'generic/platform=iOS Simulator' -derivedDataPath <DerivedData> -clonedSourcePackagesDirPath <packages> ARCHS=arm64 \
  WM_SERVER_BASE_URL=http://127.0.0.1:18590
```

A Release build holds production's address, and `-server` is an argument of the suite's own launches. iOS starts an app by itself
too, without arguments, as it does after an update: such an app would take the account it holds to production. The drive reads every
address in the `Info.plist` files of the apps it is given and refuses one that is not on 127.0.0.1, before the simulator is touched.
It serves the built-in address as it does its origin, counts the requests there as `unasked`, and names them in `built-in.log`. The
update ends the open workout's Live Activity and iOS starts the app to tell it so; if that comes just before the suite's own
launch, the suite goes on in the process iOS started, and its `unasked` requests are no fault. Never start a Release build that
holds production's address on a simulator by hand either.

Name `-only-testing:WindmillUITests/ReleaseFlowTests` in the command, and give the drive the same simulator, which it clears of the
app and of its keychain:

```sh
python3 tools/release-e2e/drive_stack.py --scratch <empty folder> --command-file <folder>/drive.json --simulator <your simulator> \
  --app <DerivedData>/Build/Products/Release-iphonesimulator/Windmill.app
```

Then drive the update a phone takes. Build the app it holds today, by default the newest build in TestFlight, from its own commit:

```sh
git worktree add --detach <older> "$(gh run list --workflow ios-release.yml --status success --limit 1 --json headSha --jq '.[0].headSha')"
cd <older>/apps/ios/App && python3 Tools/generate_project.py
xcodebuild build -project Windmill.xcodeproj -scheme Windmill -configuration Release \
  -destination 'generic/platform=iOS Simulator' -derivedDataPath <older DerivedData> -clonedSourcePackagesDirPath <packages> ARCHS=arm64 \
  WM_SERVER_BASE_URL=http://127.0.0.1:18590
```

`<packages>` is one folder for both builds, since a copy of the packages takes 3.7 GB. The drive needs only the older build's
`Windmill.app`; the rest of its DerivedData can go. Give the app to the same drive, which then runs both cases, or the update alone
where the command names `-only-testing:WindmillUITests/ReleaseFlowTests/testAnUpdateKeepsWhatTheOlderAppHeldAndSendsItOnce`:

```sh
python3 tools/release-e2e/drive_stack.py --scratch <empty folder> --command-file <folder>/drive.json --simulator <your simulator> \
  --app <DerivedData>/Build/Products/Release-iphonesimulator/Windmill.app \
  --older <older DerivedData>/Build/Products/Release-iphonesimulator/Windmill.app
```

The older app fills its store through its own screens, so the suite that drives it is the newer one's: a control that has changed
since needs its older name there too. Not covered: work made signed out whose question *Add to your account?* was put off with
*Cancel sign-in*; the copy of a store cut short, or on a full disk, which the engine's own tests hold; and any real phone.

## What the servers saw

The server logs one `write {…}` line for each write, with its `operation`, `product`, `door`, `outcome` and `duration_ms`, and no
content; each service logs JSON lines of its own, the same way. Product events land in the server's `events` table, in the
stack's database `wm_stack_server`: `psql -h /tmp wm_stack_server -c "select name, props from events order by id desc limit 20"`.
No program has a Sentry sink here.
