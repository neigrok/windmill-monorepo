# Coach's server contract

Gym Coach runs on the device: the web, Android and the iPhone run their Coach turn there ([Gym Coach on the AI service](foundation/gym-coach-on-ai-service.md)), and phone builds released before that move speak the turn routes of [Gym Coach on the client](foundation/mobile/gym_coach.md). The server Coach's conversation is gone: `POST /v1/gym/ask` and every `/v1/gym/threads` route answer `410 client-update-required` before authentication, as the backend's other retired routes do ([gym architecture §8.1](../backend/products/gym/ARCHITECTURE.md#81-http-routes)).

The turn wire and anonymous onboarding call Anthropic's Messages API at `COACH_ANTHROPIC_BASE_URL`, `https://api.anthropic.com` unless set; tests point it at a loopback endpoint speaking the same protocol. This document holds the anonymous dialogue the server still answers.

## Anonymous Coach dialogue

The installation-scoped API supports dialogue and routine drafts before sign-in. It reads the public
seed exercise catalog, makes one bounded model call, and returns an assistant message with optional
validated routine drafts. It
does not create an account, a Coach conversation, a server routine or a stored photo. Account tools still
require account authentication. Neither phone's source starts
this installation-scoped dialogue: signed out, iOS and Android hold the whole conversation as phone turns
([gym_coach.md](foundation/mobile/gym_coach.md)), and keep the onboarding answers earlier builds stored so
that their drafts can still be saved. The published Android 0.14.0 still starts it.

Obtain a credential from `POST /v1/ai/installations` with `{}` and retain its opaque `credential`.
Send it as `X-Windmill-Installation` on the following requests. Malformed or conflicting account
credentials are refused even when an installation credential is valid. The installation is a
server-issued signal, not hardware attestation; resetting local credentials can evade device identity.
IP admission and shared free budgets bound that exposure.

`POST /v1/gym/coach/onboarding` accepts exactly one of these shapes:

```json
{"requestId":"12345678-1234-1234-1234-123456789abc","mode":"conversation","text":"Hello","context":[]}
{"requestId":"12345678-1234-1234-1234-123456789abc","mode":"goal","goal":"Build general strength","daysPerWeek":3,"equipment":"gym"}
{"requestId":"12345678-1234-1234-1234-123456789abc","mode":"program","program":"Bench Press 3x8"}
{"requestId":"12345678-1234-1234-1234-123456789abc","mode":"photo","image":{"mimeType":"image/png","data":"<base64>"},"note":"Preserve my program"}
```

Conversation text is at most 4,000 UTF-8 bytes and may be empty only with an image. `context` holds
at most twelve `{role:"user"|"assistant",text}` messages, each nonblank and at most 4,000 bytes,
with a total 16,000-byte text bound. An optional `image` uses the same validated photo shape below.
The goal/program/photo modes remain supported for existing clients.

The conversation model output requires `errorCode:null|"account_required"` beside `message` and
`routines`. New drafts from supplied words/photos, ordinary dialogue and revisions of an unsaved
draft remain anonymous. Reading or changing an existing account routine/log, saving a note or
another account-only operation returns `account_required` with no drafts. The adapter validates
the exact shape and enum; unknown codes, extra fields, malformed messages or policy plus drafts
produce `invalid_result`. A valid null member is removed before the existing routine decoder.
Legacy modes keep their schema. The public response shape is unchanged: the policy result is a
durable `failed` response with `errorCode:"account_required"`, empty message and empty routines,
available through the same POST replay and GET recovery. Clients use the typed code, never model
prose, to show the fixed account-required Sign in state.

Persist a lowercase UUID `requestId` before sending; reuse it and the exact input after a timeout or
relaunch. Goal text is 1–1,000 UTF-8 bytes and requires 1–6 weekly days plus equipment. Supported goal
equipment is `gym`, `dumbbells`, `barbell` or `bodyweight`. `bands` and `other` produce the durable
`unsupported_equipment` failure before provider dispatch. Program text is 1–4,000 bytes. Photo notes
are optional and at most 1,000 bytes. Photos are base64 JPEG or PNG, at most 1 MiB decoded, at most
4,096 pixels on either edge and 16,777,216 pixels total. The backend checks signature, PNG checksums
and complete image decoding. Accepted JSON bodies remain below Drogon's 2 MiB in-memory threshold;
accepted photos are held in memory and sent inline to the provider, with no application upload file.

New work returns `202` with `status:"pending"`. A terminal POST replay returns `200`.
`GET /v1/gym/coach/onboarding/{requestId}` returns `200` for every stored state and `404` for an absent
or another installation's request. Both routes return this shape with private/no-store caching:

```json
{
  "requestId":"12345678-1234-1234-1234-123456789abc",
  "resultId":"onb_<stable digest>",
  "status":"completed",
  "expiresAtMs":1800000000000,
  "message":"Here is a draft to review before saving.",
  "routines":[{"name":"Push","entries":[{"exerciseId":"bench-press","sets":[{"reps":8,"weightKg":null}],"restSeconds":120}]}],
  "errorCode":null,
  "allowance":{"code":"ok","currency":"USD","period":"lifetime","tier":"anonymous","configured":true,"limit":"0.250000000","used":"0.012000000","reserved":"0.000000000","remaining":"0.238000000","resetsAtMs":null,"budgetResetsAtMs":null}
}
```

`status` is `pending`, `completed`, `failed` or `expired`. `message` is the assistant reply, at most
4,000 UTF-8 bytes for conversation mode: the model is asked for at most 1,200 characters, and a longer
reply is clipped after its last whole word within the bound and ends with `…`. `routines` is empty until completed and may remain empty
for ordinary dialogue;
`errorCode` is null unless failed or expired. Poll at one-second intervals with the same credential.
Pending work becomes terminal after a 15-minute lease, including after a server restart. Replaying a
request never dispatches it again, including terminal failures. Changing input under the same ID
returns `409 request_conflict`. Clients must not automatically mint a new ID after failure.
The rollout switch stops new claims with `503 anonymous_ai_unavailable`; existing POST replays and
GET recovery remain available. Binding also preserves GET recovery.

A result with routine drafts contains 1–3 reusable routines, at most six distinct seed exercises per routine and at
most eight explicit set targets per exercise. It does not promise a six-day calendar. Names are
nonblank and at most 80 UTF-8 bytes. Reps are 1–100 or null, rest is 15–600 seconds or null, and kg
weights are finite numbers within the domain's −500 to 500 range, with at most two decimal places,
or null. Negative loads represent explicitly supplied assistance. Goal generation always returns
null weights. Program/photo instructions preserve supplied targets and leave unknown values null;
an empty `sets` array means the source omitted a set count. Unreadable, unsupported or oversized
programs return `insufficient_details`; incomplete model output returns `output_truncated` without
partial routines. Domain validation rejects invented IDs, duplicate exercises and malformed values.

The installation receives $0.25 of lifetime actual provider cost. Every call reserves its estimated
maximum before dispatch against that allowance and the free $5/day and $100/calendar-month pools,
then settles actual usage, including charged failures. Unknown provider outcomes retain their hold.
The current allowance accompanies stored results; an original refusal retains its own code and
original global reset time in `budgetResetsAtMs`. This distinguishes a shared daily/monthly pause from
lifetime exhaustion. A separate technical bound admits eight new request IDs per installation per
UTC day (`429 request_limit`); it does not renew the lifetime dollar allowance.

The server retains validated result content for seven days. A compact request digest and terminal
identity remain after expiry so an old request can never redispatch. No prompt or image is persisted.
iOS and Android retain those completed drafts for review. Only explicit Save atomically imports the selected
result’s routines into the local engine together with a `resultId` replay receipt. A retained draft
can also be saved after account adoption. They can start a workout before sign-in after saving. Keep/sign-in and the existing
Add/Discard flow adopt those local records through sync. `POST /v1/ai/installations/bind` attributes
anonymous spend to the verified account; sign-up grants no second anonymous allowance.

The model is `claude-sonnet-5` with adaptive thinking, low effort, structured JSON output and a
2,000-token total output ceiling, reduced when the remaining allowance requires it. The provider's
[model overview](https://platform.claude.com/docs/en/models/sonnet-5/overview) lists it as active
(legacy), supports image input and adaptive thinking, and prices input/output at $2/$10 per million
tokens. [Effort guidance](https://platform.claude.com/docs/en/build-with-claude/effort) explicitly
supports low effort for Sonnet 5.
[Structured-output compatibility](https://platform.claude.com/docs/en/build-with-claude/structured-outputs)
includes Sonnet 5 and defines `output_config.format` with `type:"json_schema"`.
[Thinking cost controls](https://platform.claude.com/docs/en/build-with-claude/thinking-steering-and-cost)
make `max_tokens` the hard ceiling for thinking plus response text. These capabilities do not prove
routine quality or completion within the ceiling; the manual live verification exercises a
representative three-routine goal and two-routine program/photo without automatic paid retries.

## Structure observations

Anonymous onboarding is one feature package: pure input/result bounds, durable operation repository,
service orchestration, provider and HTTP boundaries. Explicit `seedCatalog()` prevents account-shaped
placeholder IDs from entering public catalog reads. The result receipt belongs to the local engine;
the server stores generation outcomes and cost accounting without a second routine ownership path.
