# Coach against the local services

`run.py` drives a surface's actual engine and HTTP client through the accounts service, which signs its
passes, the AI service and a loopback provider fixture; it needs no product's service. It creates UTF-8 databases, starts isolated listeners and
removes its databases and processes when it finishes. It never reads provider credentials from the
environment or calls a paid provider.

Build `windmill-accounts` and `windmill-ai` first. Build the native probe before running it with `--skip-build`.
The web command is `node web/test/platform/agent/service-probe.mjs`. The iOS command is
`swift test --package-path apps/ios/WindmillKit --skip-build --filter CoachLocalProbeTests`;
use the same scratch and cache paths as the build. Each command runs from its checkout root.

Store the command as a JSON argv array in a file. A private database configuration file supplies
`DATABASE_URL` for a PostgreSQL role that can create throwaway databases. Neither file is committed.

```sh
python3 tools/coach-e2e/run.py \
  --database-admin-file /private/tmp/coach/database.json \
  --accounts-binary services/accounts/target/debug/windmill-accounts \
  --ai-binary services/ai/target/debug/windmill-ai \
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

## Roadmap Coach on the local stack

`room_stack.py` is the [local stack](../local-stack/local_stack.py) for a phone's suite or for the web, with a provider of its own
in front of the AI service. It signs a throwaway account in, and has `room_seed.mjs`, a browser on the web's domain and sync
engine, plant *Learn to sail* with roadmap's service and begin two conversations about it, the second answered by a proposal the
web's domain mints, of a new step and a rewritten description. The provider reads the roadmap a conversation is about with
`get_tree`, then answers in words, for a question "add a subtask: <words>" calls `update_node` and then says nothing, and for any
question asked from the New step form calls `draft_step` and then says nothing.

```sh
python3 tools/coach-e2e/room_stack.py --scratch <empty folder> --command-file <argv.json> --web <a built web app>
```

The programs, the ports, what stops a run and what it removes are the local stack's
([verify skill](../../.claude/skills/verify/SKILL.md#launch)). With no `--command-file` it prints `serving` with the variables below and
stays up until it is stopped.

A suite reads `WM_COACH_E2E_SERVER`, `WM_COACH_E2E_SESSION` (a file of the account, its session and its email),
`WM_COACH_E2E_EMAIL` and, where `--web` names an app, `WM_COACH_E2E_WEB`, all on the one origin, and the `TEST_RUNNER_` copies Xcode
forwards. The iPhone's is `RoadmapCoachIntegrationFlowTests`, skipped without them. Once the suite has run,
`room_seed.mjs read-back`, a second browser of the account, reads by sync the proposal applied and its new step.

`evidence.json` counts the passes the server signed, the calls through the origin and the Coach and proposal events sent to
`/v1/events`, names each line a program logged at `ERROR`, and says whether the browser read the proposal applied. The run fails
where a client sent a credential of the server's toward the AI service (the origin removes it there, as production's proxy does),
the browser did not read the proposal applied, no review opening or decision of a proposal arrived, or a `.log` or `.json` file in
the scratch folder holds the session, a pass or an installation credential. A read-back that runs past its time reads nothing,
and the evidence is written all the same. The seed's output is in `seed.log`, the suite's in `suite.log`.

Signed-out AI is on. A signed-out browser asks as the pass door's refusals table says
([Coach engine](../../docs/foundation/coach-engine.md) §4.1):

```sh
curl -X POST <origin>/v1/ai/installations -H 'Content-Type: application/json' -d '{}'
curl -X POST <origin>/v1/ai/passes -H 'Content-Type: application/json' -H 'X-Windmill-Installation: <credential>' \
  -d '{"client":"web","use":"roadmap.coach","version":1}'
curl <origin>/v1/allowance -H 'Authorization: Bearer <pass>'
```

## Gym Coach on the local stack

`gym_stack.py` is the same stack with a provider for gym Coach. It signs a throwaway account in that holds no Windmill One, so its
month is the free tier's, and seeds nothing: each story makes what it needs through Coach's own calls.

```sh
python3 tools/coach-e2e/gym_stack.py --scratch <empty folder> --command-file <argv.json>
```

The provider plays a story by the question a turn's first content ends with (`Provider` names each): a question
answered in words, `create_routine`, `propose_routine_change` on the routine it made after `list_routines` names it,
`share_session` of the newest workout after `list_sessions` names it (Coach is not offered a workout's writes, so the
suite trains the routine first), a picture seen,
three full-body days created signed out and a change to the second, a round slow enough to stop, to lose the connection under or
to end the app in, and one after which the stack spends the rest of the account's month in its throwaway ledger, so the next
question is refused `subject_exhausted`. The origin cuts the stream of the round asked to lose the connection after its third text
event, once, so the client reads the round's result from where it broke.

The suite reads `WM_COACH_E2E_SERVER`, `WM_COACH_E2E_SESSION`, `WM_COACH_E2E_SENTRY`, `WM_ANONYMOUS_COACH_SERVER` and
`WM_GYM_E2E_SENTRY`, and the `TEST_RUNNER_` copies Xcode forwards: the iPhone's are `GymCoachIntegrationFlowTests`, skipped
without the first three, and `GymAnonymousCoachFlowTests.testSignedOutCoachCreatesRoutinesKeepsAndContinuesSignedIn`, which signs in with the
code the stack puts in place of each one mailed, `482913`. Both Sentry values name a DSN on the origin, so the phone's reports
reach the stack. `evidence.json` counts the passes signed, the calls, the pictures put and
the shares through the origin, the results read again, the Coach events and the Sentry reports the phone sent, and names each
line a program logged at `ERROR`. The run fails where the phone sent a credential of the server's toward the AI service,
one the origin took off an upgrade included, a log holds
the session, a pass or a credential, a log other than the suite's holds a question, an answer or a name the stories wrote
or the account's email, no pass was signed, the phone told no `coach_turn`, or it sent any Sentry report or one the stack could not
read: no story causes one. A story asked must also have left what it leaves (`LEAVES`): the workout shared, the broken or
unfinished round's result read again, the picture with its question. A run owes nothing for a story no case asked, so either suite
passes alone.
