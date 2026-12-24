# AI client

`AiClient` supplies `text`, GET-only `result`, `allowance`, the live door (`openLive`, `liveResult`), `clearPass` and
`forgetPass`. It is independent of the
turn runner's records. A text request is serialized once and retried with the same call ID and
identical body. Event IDs deduplicate replay; the first observed event changes later requests to
result GET. Admission certainty only rises. Initial and resent PUTs retry transient refusals for
30 seconds from the first PUT. After an ambiguous dispatch, lost transport, temporary pass refresh
failures, busy, rate-limited and accounting-unavailable replies keep asking for 20 minutes from
the first PUT, or from recovery start. Temporary preparation loss also enters that recovery window
when a prior busy or accounting-unavailable refusal left admission possible. Other transient PUT
refusals retain the 30-second deadline; they do not restart it. A preparation result or failure
observed after the active deadline cannot extend it or dispatch text. A pass-expired or picture-gone
repair happens once; a lost repair upload retries only when admission is already possible.

Stop cancels retry waits, pass and picture preparation, and repeated text/result requests waiting
for headers or an error body. The initial in-flight text request drains. Once a successful event
response arrives, the transport detaches Stop so the stream and awaited host callbacks finish.
An event response exposes idempotent `dispose()` alongside its event iterator. The client disposes
every response in `finally`, including a seat change before iteration starts; the transport also
disposes rejected headers and completed iterators. Disposal clears the deadline, aborts the request
and cancels an unread body.

`connected()` answers whether the device reports a connection: the constructor's `connected`, by
default `navigator.onLine`, and a browser that cannot tell counts as connected. The runner asks it
once, before a turn's first round, and withdraws a turn begun with none, so the client is never
called for it. The client itself never asks: offline behavior after that follows dispatch evidence. A pass or picture preparation failure before
the first text request restores the draft promptly. An attempted text request can have reached the
service whatever the browser reports, so a failed send moves the call into uncertain recovery.
No persisted conversation is required. HTTP errors without a complete,
known service refusal envelope with its matching HTTP status are ambiguous transport loss, including
proxy HTML, unknown JSON and a lost error body. Pass refusals require exactly a known `code` and
string `error`, with the matching status. Malformed successful event streams remain wire defects and keep their
admission evidence. Recovery `call_unknown` interrupts quietly; the live equivalent is a defect.

Passes are in-memory and cached by use/version with a 60-second refresh margin. A generation fence
discards late pass responses after a seat change, so a caller clears the pass (`clearPass`) whenever
its seat changes; `clearPass` also closes every live connection. `forgetPass` drops the cached pass alone, for a caller
whose next request must read the plan the account holds now, and the client does so itself once the allowance or a shared
pool answers that it is spent. Service text, result, allowance and picture requests use only the Bearer pass, omit
cookies, and refuse redirects without following them. Picture uploads carry raw PNG/JPEG bytes;
requests reference their picture IDs. The SSE decoder validates complete event shapes and handles
split UTF-8 and CRLF frames.

## The live door

`openLive({ callId, use, version, label, liveness, signal })` opens `GET /v1/calls/{callId}/transcription?label=` as a
WebSocket on the API's origin, its pass carried as the second subprotocol beside `wm-live.v1`, since a browser sets no
header on an upgrade (AI service §5.5). The browser adds the session cookie to the upgrade, as to every same-origin
WebSocket, and the proxy removes it before the service (AI service §6.1). A socket that opens without `wm-live.v1` is
closed and read as a defect. A browser cannot read an upgrade's refusal: one that closes before it opens is `offline`
where the browser reports no connection, and otherwise is tried once more under a new pass; refused again, it answers
`{ kind: 'lost', loss: 'refused' }`, which its caller reads as busy. The opening answers `started` with its
`AiLiveConnection`, `failed` with the service's first `failed` (`LiveEnd`), `refused` with a pass refusal, or
`lost`/`dropped` with what ended it; `cancelled` is the caller's own signal or a seat change.

`AiLiveConnection` (`live.js`) sends binary audio frames, `commit` and `end`, and reads `started`, `text`, `turn` and the
last message, `end` with its `LiveEnd`, or `lost` with `closed`, `offline`, `transport`, `wire`, `backlog` or `cancelled`.
A browser cannot ping, so liveness is the audio still in the socket's buffer: a frame sent and not drained within
`liveness` loses the connection as `backlog`. `LiveEnd` checks every field the contract names. `liveResult` reads
`GET /v1/calls/{callId}/result` once: `answered` with its end, `open` while the session runs, `gone`, `unknown`, or
`unread` for a read that found no answer; an expired pass is refreshed once.

## Who asks the pass door

`HttpAiTransport` is built with `seat` and `installation`:

```js
new HttpAiTransport({ base: API_BASE, seat: () => 'anon' /* or 'bound' */, installation: installationOf(API_BASE).credential });
```

- `seat()` answers the seat that asks now, in the engine's words: `bound` for an account, `anon` signed
  out. With none given every request is an account's.
- `installation({ issue })` answers the credential the seat presents, or null. With none given the
  request presents none. It is not handed the request's signal.

| Seat | The pass request sends |
|---|---|
| `bound` | the cookie, and `X-Windmill-Installation` beside it where the browser holds a credential. It is never issued one |
| `anon` | `X-Windmill-Installation` alone and no cookie. A browser that holds no credential asks no door: the answer is the failure `unauthenticated` |

The cookie and the credential go to the backend's pass door and installation routes, never to the AI
service. Only a question issues a credential: `text`, before anything of it can have been admitted.
`allowance` and `result` present what the browser holds. A signed-out browser that has asked nothing
therefore reads no allowance, and a caller shows nothing from an allowance read that failed.

## The browser's installation

`Installation` (`installation.js`) is the credential the AI service's anonymous allowance belongs to.
It is the browser's: no account's and no product's, and it stays through every sign-in and sign-out.
A page holds one for an API base, `installationOf(base)`: the shell's sign-in and every product's ask
use it, and nothing else constructs one. Its storage, fetch, Web Locks and telemetry are constructor
collaborators, by default the browser's own, looked up at each use.

- **Kept** in `localStorage` under `windmill:ai-installation`, which is also the name of the Web Lock
  every tab issues and binds under, so tabs asking at once issue one. A browser without Web Locks
  runs without the lock.
- **Issued** by `POST /v1/ai/installations` with no cookie, once, for a signed-out question. The
  browser first proves it can keep a credential, writing and removing a value of a credential's size:
  one that cannot is issued none and asks as `installation-unkeepable`.
- **No question's to cut.** An issue under way runs to its own thirty seconds whatever becomes of the
  question that began it: Stop and a seat change end the question at once, the issue goes on, and the
  credential it brings is kept for the next question.
- **Never replaced.** A credential the pass door refuses (`invalid_installation`, or `device_bound` once
  a sign-in has bound it) stays, and so does a stored value that is no credential, which is reported
  and asks as `invalid_installation`.
- **Bound** by `POST /v1/ai/installations/bind` with the cookie and the credential, when the shell
  says an account holds the seat (`signedInAs(account)`, and `signedInAs(null)` signed out). The
  shell says so as it settles the account, which for a sign-in is once the engine's sign-in has
  completed and the device is the account's: a sign-in whose question still stands, or is cancelled,
  binds nothing. A pass the account asks before the bind lands is its own and names no installation.
  The bind waits for the lock, so it binds the credential an issue under way brings. It is asked
  once while the account stays. `installation_bound` and `invalid_installation` settle it as a bound
  answer does, and a settled bind is marked beside the credential (`windmill:ai-installation:settled`)
  so no later page asks. Any other answer is remembered while the account stays and asked again at
  the next sign-in or on the next page; one that found no answer is asked again at the next read of
  the account. `signedInAs` never rejects.

A refused issue leaves the seat no credential to ask with. The client gives the engine a code
[Coach engine](../../../../docs/foundation/coach-engine.md) §7 reads, the network's limit and a
browser that cannot keep a credential each under its own:

| What happened | The client's failure code | Access state | Reported |
|---|---|---|---|
| 429 `installation_rate_limited` | `installation_rate_limited` | Sign in | no |
| the browser cannot read or write its storage | `installation-unkeepable` | Sign in | no; `storage` where a write failed after the proof |
| the stored value is no credential | `invalid_installation` | Sign in | `storage` |
| 503 `anonymous_ai_unavailable` | `anonymous_ai_unavailable` | Switched off | no |
| 503 `ai_accounting_unavailable`, 503 `unavailable` | `unavailable` | Did not answer | no |
| 400 `invalid_client_address`, 409 `installation_already_present`, 400 `invalid_request` | `invalid_request` | Did not answer | `issue` |
| 201 with no credential, or one already bound | `invalid-answer` | Did not answer | `issue` |
| anything else that answered | none | Did not answer | no |
| no answer | none, from the transport | Offline | no |

## Reporting

The default failure reporter uses `telemetry/sentry.js` under static `ai-pass`, `ai-call`, `ai-live` or
`ai-installation`. Injected telemetry receives that operation and, where one was caught, the error that
raised it, for the reporter to scrub; for `ai-installation` it also receives what failed, `issue`, `bind`
or `storage`, and for `ai-live` `wire`, `code`, `refusal` or `upgrade` (a live door's upgrade refused twice), which
the default reporter sends as the tag
`failure_kind`. A live socket lost with no last message is never reported: a browser cannot tell a dropped network
from another socket error, so it is a loss its caller counts. The page's installation
reports through the default, once, whichever product asked. A bind refused `unauthenticated`, its
session having ended meanwhile, or by a server that keeps no installations files no Issue. No reporter
receives a credential, a header, request, call ID, content or service error text. Expected actionable
refusals return to the caller and do not produce Issues. Temporary pass unavailability and ambiguous
HTTP errors are quiet. Product turn events are the runner's telemetry port, not named by this client.

Tests replay the shared Coach stories through the real client, check every AI terminal, allowance
and refusal fixture, exercise clock deadlines without sleeping, and drive the installation through
the real client and transport against a played backend: each seat's pass request, every issue
refusal's access state, a credential never replaced, a browser that cannot keep one, an issue that
outlives its question, and a bind asked once. Chromium verifies cookie isolation for both seats, the
turn lock, and that two tabs asking signed out issue one installation under the lock they share. No
CI test calls a provider.
