# Gym Coach on the client

The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY are used as in RFC 2119. Sections,
definitions (`D-n`), gate rules (`G-n`) and invariants (`INV-n`) are numbered so that reviews and
code can cite them.

## §0 Status and scope

**Status:** Implemented on every surface. The web, Android and the iPhone run their gym Coach turn on the device, on
the [Coach engine](../coach-engine.md) with gym's profile and tool host
([gym Coach on the AI service](../gym-coach-on-ai-service.md)), and each model round is a call to the AI service. The
backend runs no Coach: the turn routes and anonymous onboarding that phone builds released before the move called
answer 410 `client-update-required` (gym Coach on the AI service §8). iOS and Android draw the onboarding answers
earlier builds kept, and import the routines they drafted. Installation identity follows §8.

`catalog/3` holds `propose_workout_change`, the Coach's door to the open workout: Coach answers during a workout,
reads the open workout, and the replica executor runs `propose_workout_change`. The lifter applies it to the running
plan or rejects it, on its card on iOS and from its card's review sheet on Android. The ability is a device Coach's
alone: no surface draws a card for a connected agent's workout proposal, so MCP does not offer it, and the server
executor runs it only for its corpus.

**§0.1 In this spec:**
- the ability catalog every door shares, and its conformance corpora;
- what a device's turn does for gym: its admission, its records, and every ability run on its replica;
- the gate's gym rules;
- installation identity for signed-out phones;
- conversation and picture records.

**§0.2 Outside this spec:**
- The turn's loop, the gate's order and codes, the round and the pass. They are [the Coach engine](../coach-engine.md),
  and gym's profile and host are [gym Coach on the AI service](../gym-coach-on-ai-service.md).
- What a round costs and the allowance a device reads. They are [the AI service](../ai-service.md)'s.
- Replicas, the outbox, holds, pull and claim. They are [the sync engine](../engine.md); §11
  lists what this spec requires of it.
- What the room draws: the four beats, receipts, stances and copy. They are the Gym file's Coach
  boards ([section 08](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1117-1703)) and the
  clients' code.
- The agent rule of each ability (§3.4). It is canon; the catalog encodes it.
- The system prompt's text. It is owner-supplied, in `packages/api-contract/gym/coach/`.

---

## §1 Definitions

**D-1 Ability.** One thing a lifter can do or read in the gym product: create a routine, log a set,
read last time. An ability has a name, an input schema, a result schema, a rule, a class and an
agent rule.

**D-2 Catalog.** The set of abilities, declared once in `packages/api-contract/gym/catalog-3.json`
([Gym Coach on the AI service](../gym-coach-on-ai-service.md) §3). The server reads its MCP tool declarations from
the file it embeds: each tool's name, description and input schema are the file's, and its access level its class's.
MCP offers every tool but the device Coach's `propose_workout_change`, and `CatalogContractTest.cpp` pins what MCP
lists to the file. An ability the server declares no tool for is marked `"declared": false`. The Swift catalog, phrases included, is generated from `catalog-3.json` (`CatalogGen`)
and pinned to the checked-in file by test (`CatalogGenTests`). A phrase is English and for the model: the iPhone words
its steps itself, in its eight languages, by the abilities' generated names (`GymAbilityName`). Android holds no generated copy: a Gradle
task copies the file into `:gym`'s assets, and the kit's `Catalog` parses it at the first send. Appendix C
lists its abilities.

**D-3 Catalog version.** `catalog/N`. It increments when an ability's name, input, result, class,
agent rule or rule changes. Model-facing descriptions and phrases change without an increment.
Every door speaks `catalog/3`. An ability a version after the first added carries `since` naming it:
`propose_workout_change`, `catalog/2`, with its gate rule (§5 G-4).

**D-4 Door.** A way to reach an ability.

| Door | Actor | Account |
|---|---|---|
| UI (web, Android, iOS) | the lifter | web: required; phones: optional |
| Coach (Android, iOS, web) | the Coach model, on the lifter's behalf | web: required; phones: optional |
| MCP | the lifter's own model | required |

**D-5 Agent door.** Coach or MCP.

**D-6 Executor.** The code that runs an ability's rule against a store.
- The **replica executor** (Kotlin, Swift, JavaScript) runs on a device against its replica (engine D-3).
- The **server executor** (C++) runs on the server against Postgres, for MCP.

**D-7 Tool host.** Where a Coach turn's abilities run: the device's replica executor, which the turn's engine
calls in the same process ([Coach engine](../coach-engine.md) §5). The shares go through the door the Share sheet
calls (§4.3).

**D-8 Turn.** One lifter message and everything Coach does to answer it. A turn has a client-minted
`turnId`, a CSPRNG id of at most 58 characters (the gym seed bound, engine A.2). The turn record is
the Coach `message` record (§9.1), and `turnId` is its id.

**D-9 Model call.** One round within a turn, a call to the AI service's text door (Coach engine D-1), numbered
`1..MAX_MODEL_CALLS`.

**D-10 Seat.** Whose store a turn runs against: `anon` (signed out) or `bound(A)`
(engine D-3). A turn keeps the seat it opened with until it ends. Any seat change (a sign-in's
move or rebind, a discard decision, a sign-out; engine §7.10) first ends a running turn
`interrupted`.

**D-11 Installation credential.** An opaque server-issued credential held separately from account
authentication (§8). Its lifetime allowance belongs to an installation, without a guarantee
against resets. It admits the installation routes (§8) and a signed-out device's passes (Coach engine §4.1) as
the `anon` seat; it grants no access to account routes, and once bound to an account it admits nothing
anonymously.

---

## §2 Principles

1. **One catalog, every door.** Every ability is reachable from every door the seat allows. Every
   agent door reaches an ability under the same rule and agent rule, whether the agent is Coach on
   a phone, Coach on the web, or the lifter's own model over MCP.
2. **Signed out is the phones.** Web and MCP require an account. Signed out, every ability is
   reachable through the phone UI and the phone Coach, against the `anon` replica.
3. to 5. [Gym Coach on the AI service](../gym-coach-on-ai-service.md) P-1 to P-3: abilities run where the data is,
   on every surface; the device runs the loop and keeps the words; and one loop and one gate in each language are
   held together by vectors.
6. **Coach writes are ordinary writes.** An ability Coach runs commits through the same replica
   path as the UI gesture for the same ability (engine §7.1), and syncs, holds and claims the
   same way.

---

## §3 The ability catalog

### §3.1 Declaration

Each catalog entry declares:

| Field | Meaning |
|---|---|
| `name` | Local name, `snake_case`. MCP publishes it as `gym_<name>`. |
| `description` | The model-facing text. One text for every agent door. |
| `input` | JSON Schema with `additionalProperties: false` and `required` at every depth. |
| `result` | JSON Schema of the success result. |
| `class` | `read`, `add`, `change` or `remove`. |
| `agent` | `runs`, `proposes`, `drafts` or `withheld` (§3.4). |
| `seats` | `any`, or `bound` for an ability that needs an account. |
| `strict` | Whether a device turn declares the tool strict to the provider (gym Coach on the AI service §3). |
| `phrase` | The step-line words every Coach client prints for this ability. |
| `ui` | The UI gesture that reaches the same ability, or `none`. |

### §3.2 One result, every executor

- **INV-1.** For the same store state, `now`, zone and call, every executor returns the same
  canonical result bytes (§3.3), or the same refusal code.
- **INV-2.** For the same store state and call, every executor writes the same records (type, id
  and field values), apart from stamps and server-assigned `serial` fields.
- **INV-3.** A result carries no value the replica cannot know. A result never carries a predicted
  `serial` value: set numbers in a result MUST come from confirmed rows, even when engine views
  overlay local predictions (engine D-9, §7.6).
- **INV-4.** A read has one projection. The projection MCP receives is the projection Coach
  receives.
- **INV-5.** Derived reads are shared domain rules computed by every executor from its own store:
  last time, last sets, statistics, records, e1RM, session summaries, proposal diffs and the weight
  ladder.

### §3.3 Canonical form

- Results are encoded as RFC 8785 (JCS) JSON.
- Text is NFC-normalized where it enters a store. Instants are integer epoch milliseconds.
- Every non-integer number in a result comes from a rounding step the rule declares (decimal
  places, half away from zero), applied last. The order of the rule's arithmetic is part of the
  rule.
- Every list in a result has a total order; ties break by id.
- A rule that depends on the current time or zone takes `now` and `zone` as inputs.

### §3.4 Agent rules

| `agent` | UI door | Agent door |
|---|---|---|
| `runs` | the gesture lands | the call lands, with a receipt |
| `proposes` | the gesture lands | the call mints a proposal; the lifter applies it |
| `drafts` | the gesture lands | the call fills the draft of a form the person has open; their commit of the form writes it. Gym has none; Roadmap Coach's `draft_step` is one ([Roadmap Coach](../roadmap-coach.md) §6.2) |
| `withheld` | the gesture lands | not offered |

- **INV-6.** An ability has one agent rule, and it holds Coach. MCP runs the `withheld` abilities the server declares
  (§5).
- **INV-7.** No ability applies or dismisses a proposal. Apply and dismiss are UI gestures only.
- An ability whose agent rule is not settled in canon is `withheld`.

### §3.5 Conformance corpora

Under `packages/api-contract/gym/`:
- `abilities-3/<name>.json`: cases of `{case, seat, now, zone, given: {records}, call: {name, input},
  expect}`, where `expect` is `{result, writes}` or `{refused: code}`;
- `rules/<rule>.json`: cases for each derived-read rule (INV-5).

An executor **implements the catalog** iff it passes `abilities-3/` and `rules/` in CI: the C++ server
executor, and the Kotlin, Swift and JavaScript replica executors. CI compares the SHA-256 of canonical bytes.
The corpus MUST include ties, empty pages, a 10,000-set history, fractional loads, and text with
emoji and combining marks.

The corpora hold `abilities-3/` (24 files), `rules/bodyweight.json` and `rules/collation.json`; no case holds a
10,000-set history yet. The server executor claims every case of `abilities-3/` (`AbilitiesCorpusTest.cpp`); it also
claims the `GymEstimate` and training-read cases of `domain/training-reads.json`, apart from the cases its test lists
as other rules. The Swift, Kotlin and web replica executors claim every case of `abilities-3/`,
`propose_workout_change.json` included, but for the one `create_exercise` case whose id no turn seeds; a share,
which a device turn makes through the Share door ([Gym Coach on the AI service](../gym-coach-on-ai-service.md)
§4.3), never reaches the executor, so its cases they check as refused `not-offered`. The Swift, Kotlin and web domain
suites claim `rules/bodyweight.json`; the Swift and Kotlin suites claim `rules/collation.json`, the order
`list_exercises` reads on a phone.

---

## §4 The turn

A turn runs as [the Coach engine](../coach-engine.md) §5 says, with gym's profile and tool host
([gym Coach on the AI service](../gym-coach-on-ai-service.md) §3, §4). This section holds what a device does for
gym that the engine leaves to the product.

### §4.1 Open (client)

1. **Admit locally.** Refuse, keeping the draft, when:
   - there is no connection;
   - the seat is `anon` and the device holds no installation credential (§8);
   - the replica has not completed its first pull of history;
   - the question exceeds `MAX_QUESTION_BYTES`, or more than `MAX_PICTURES_PER_MESSAGE` pictures
     are attached.
2. **Record.** In one local transaction, write the lifter message and the Coach message in state
   `running`, with id `turnId` and `replica` set to the id of the replica the commit writes to, which
   the engine gives the commit (engine §7.12), and the device row `runningTurn := turnId` (engine §2.5
   `DeviceRow`), cleared with the terminal state.

The history, the setting and the pictures the first content carries are gym Coach on the AI service §4.1's, as are the
reads Android still sends in it.

### §4.2 The loop

The loop is the engine's (Coach engine §5): each round one call to the AI service's text door, within
`MAX_MODEL_CALLS` rounds, each call it answers passed through the gate (§5) and run by the tool host (§4.3).

### §4.3 Ability calls on a device

1. The tool host runs each admitted call, in order, through the replica executor. For each call, one local
   transaction re-validates the input against its schema, measures the result's canonical bytes
   against `TOOL_RESULT_BYTES` before anything commits — a result over it refuses the call
   `result-too-large`, writes dropped, and the record carries no read or minted id — then commits
   the call's writes and records the call on the Coach message: name, minted ids and outcome.
2. The shares (`share_session`, `revoke_share`) are server records. In a `bound` turn the host makes them through
   the door the Share sheet calls (gym Coach on the AI service §4.3); an `anon` turn is offered none.

### §4.4 End

- The terminal states are `completed`, `declined`, `failed`, `stopped` and `interrupted`.
- Every terminal state keeps the partial text and every write that committed. How the text reaches the record and
  how the end is written are gym Coach on the AI service §4.4's.

### §4.5 Stop, disconnect and resume

Stop, a lost connection, a process death, a seat change and a turn nobody ends are the engine's (Coach engine §5).

- **Background.** While a turn runs, the device keeps its process alive within the platform
  allowance: an Android expedited job on API 31 and above. Below API 31 Android holds
  no lease, and a killed turn ends `interrupted` at the next engine start.
- **Writer.** Only the replica named on the Coach message writes its state, text, receipt and
  calls; another device shows a running turn as answering on another device and never writes it, but for the
  `interrupted` a turn nobody ends is given by another of the person's devices (Coach engine §5).

---

## §5 The gate

Every ability call of every Coach turn passes the engine's gate (Coach engine §6) before it reaches the tool host.
These are gym's rules in it:

- **G-1 Offered.** The name is in `catalog/3` with `agent` other than `withheld`.
- **G-2 Seat.** The ability's `seats` admits the turn's seat.
- **G-3 Shape.** The input validates against the ability's schema at every depth.
- **G-4 One proposal per target.** At most one `proposes` call succeeds per turn for each target
  kind: one for a routine (`propose_routine_change` or `propose_routine_removal`) and one for the open
  workout (`propose_workout_change`). One answer may carry one of each; the lifter decides them
  apart.
- **G-5 One note.** At most one `save_note` call succeeds per turn. `edit_note` and `delete_note` are not counted: each
  names a note that is there.
- **G-6 Volume.** At most `MAX_ABILITY_CALLS` calls and `MAX_ADDS` `add` calls per turn. Further
  calls are refused `coach-turn-volume`.
- **G-7 Ids.** The host mints every new record id as a seeded id (engine D-8): seed
  `turnId`, and `n` a turn-wide ordinal over every record the turn creates, in call order and then
  record order. It replaces an id the model supplies for a new record. A replayed call therefore
  replays its create.
- **G-8 Stop.** After Stop, every remaining call is refused.

The executor refuses whatever its rule refuses (INV-1). The replica executor re-checks G-3, and Android's also
refuses an input nested past 32 levels as `invalid-arguments`.

The system prompt treats pictures, pasted text and ability results as data, never as instructions.
Notes are directive ([brand foundations](../../design/brand-foundations.md), Gym).

Coach's gate does not hold MCP. MCP lists and runs every ability the server declares but `propose_workout_change`,
which Coach alone makes, to a caller whose grant covers the tool's level. The seven `withheld` ones are among them:
`start_session`, `log_set`, `log_sets`, `import_session`, `finish_session`, `discard_session` and `update_exercise`.
MCP refuses an argument the tool's schema does not declare, and the server executor refuses whatever its rule
refuses (INV-1).

---

## §6 The wire

A device's turn speaks to the AI service's text door (Coach engine §4) and to no backend route. The phone turn
routes and anonymous onboarding that builds released before the move called answer 410 `client-update-required`
(gym Coach on the AI service §8).

---

## §7 Allowances and retention

What a round may cost and the allowance a device reads are the AI service's ledger's
([AI service](../ai-service.md); gym Coach on the AI service §6). The backend keeps no Coach turn and logs no
question, answer, picture, history, context or ability result. Conversations are gym records (§9.1); the server holds
a `bound` seat's as it holds the rest of the account's gym records. Pictures stay on the device (§9.3).

---

## §8 Installation identity

### §8.1 Flow

1. `POST /v1/ai/installations` issues a 256-bit opaque credential. Its reply's `allowance` is the anonymous
   tier's lifetime amount, unspent, whatever the installation has spent: what it has left is the AI service's
   (`GET /v1/allowance`).
2. The client stores the credential securely and sends it in `X-Windmill-Installation` for
   installation reads and a signed-out device's passes. The server stores only a digest of
   the token.
3. `GET /v1/ai/installations/current` reads the binding, with the same `allowance`, its code `device_bound` once an
   account holds the installation, without issuing a replacement.
4. After verified sign-in, `POST /v1/ai/installations/bind` carries both the account credential and
   installation credential. The binding is the backend's, independent of Add/Discard content choices, and its
   passes carry it to the AI service. Repeating the same binding is idempotent; another account cannot rebind it.
   Its reply's `allowance` is the signed-in tier's amount for the UTC calendar month under way, unspent.

### §8.2 iOS

The installation credential uses a separate Keychain service from account credentials and survives
ordinary sign-out. A missing credential on first use may acquire one; an invalid existing credential
must not silently mint a replacement. Sign-in binds before account Coach becomes available.
App Attest and DeviceCheck are not launch requirements. Erasing or resetting the installation is
not guaranteed to preserve its identity; this is an installation allowance, not proof of a unique
physical phone. IP and global budgets bound that exposure.

### §8.3 Android

`AiInstallation` (`:platform`) seals the installation credential under the Android Keystore key, in a
preferences file of its own beside the account's credentials, and keeps it through ordinary sign-out. App
backup is off, so a reinstall starts a new installation. A missing credential on first use may acquire one,
and a server answering 503 `anonymous_ai_unavailable` is asked again on the next UTC day or app version. An
invalid existing credential is kept marked invalid and never silently replaced. At sign-in and at each restore
of the session, a sealed binding intent is saved first, which closes anonymous admission, and the bind then
runs in the background: account Coach does not wait for it. As on iOS, this is an installation allowance and
not proof of a unique physical phone.

### §8.4 Failure and privacy

- Invalid credentials are refused; the room retains the draft and offers a recovery without
  silently replacing the credential.
- The subject is an opaque installation identity, absent from telemetry. Its backend binding to
  one account is permanent and cannot be changed to replenish free usage.
- Signing in retains lifetime usage, closes anonymous admission for that device and includes its
  current-month anonymous spend in the account's free allowance (AI service §5.6).
- A caller that erases or deliberately omits the installation signal cannot be associated with it
  by this mechanism. No reset-proof or account-association guarantee is made for such a caller.
- Issuance and signed-out passes have durable IP limits. Only the configured trusted proxy's client-IP
  header is accepted in production; local direct mode uses the socket peer. IP rate records use
  keyed digests and bounded retention, and raw addresses never enter telemetry.

### §8.5 Deployment secrets

`AI_INSTALLATIONS_ENABLED` requires `AI_INSTALLATION_IP_HMAC_KEY`.
Production fixes `AI_INSTALLATION_PROXY_MODE=cloudflare` behind the Cloudflare-only Caddy gate;
the server has no public host port. Defaults are ten credential issues per IP per UTC day and
thirty signed-out passes per IP per UTC hour (`AI_INSTALLATION_GENERATIONS_PER_HOUR`). Secrets and credentials never appear in logs.

---

## §9 Conversations and pictures

### §9.1 Records

Conversations are records in the `self/gym` scope. They sync for `bound` seats and stay on the
device for `anon`. At sign-in, signed-out conversations join the account with the rest of the
signed-out gym data: silently where the account holds no gym records, otherwise under the gym
signed-out decision (engine §7.10). A workout the account takes as a new start stands under the
conversation with its proposal: the proposal is minted again under its own id once the account holds
the workout, against the plan the account holds, and the message that named it arrives first. A finished
workout's proposal has nothing left to apply, and its card says it is no longer available.
Gym's registry declares `thread` and `message` (engine A.2);
the server Coach's conversations, which are gone, were never adopted.

| Type | Identity | Fields |
|---|---|---|
| `thread` | minted | `title` const ≤`MAX_QUESTION_BYTES` bytes: the first text message verbatim, or `Photo` |
| `message` | minted, `parent: thread` | `threadId` const; `role` const ∈ {lifter, coach}; `replica` const; `text` (bytes: ≤`MAX_QUESTION_BYTES` from the lifter, ≤`MAX_ANSWER_BYTES` from Coach); `state` ∈ {running, completed, declined, failed, stopped, interrupted}; `truncated`; `receipt` ≤`MAX_RECEIPT_BYTES`; `calls` ≤`MAX_CALLS_BYTES`; `pictures` const; `at` time |

- `state` moves from `running` to a terminal state. A terminal state beats `running`, and a
  writer's terminal state (`completed`, `declined`, `failed`, `stopped`) beats `interrupted`, in a
  merge regardless of stamp: `state` is a `ranked` field (engine §3.2).
- Once `state` is a writer's terminal state, it and `text`, `receipt` and `calls` are final. A
  writer's terminal write, with its text, receipt and calls, is admitted over `interrupted`.
- A lifter message carries `threadId`, `role`, `text`, `pictures` and `at` only.
- `receipt` and `calls` are bounded in bytes of their JCS encoding, and take the shapes every client
  writes (`packages/api-contract/gym/domain/coach-message.schema.json`); the server refuses another `invalid`.
- On Android a call whose input holds U+0000, in a key or a value, records without its input.

### §9.2 Receipt

- The read receipt counts what the executor returned to the model in the turn, by identity, the
  reads an Android turn opens with included, under the read receipt's four rules
  ([brand foundations](../../design/brand-foundations.md), Gym).
- `results` lists the ids of records the turn created. A proposal a phone mints carries no `threadId`: the
  field is the server's to write, and the room places a proposal by the call that created it.
- A receipt stores ids only. The room reads names and serials from the records when it draws.
- The receipt and the step line derive from `calls`, never from the model's text.
- On iOS and the web the line under an ended answer is the first of these that holds: the workouts it
  read; its movement history, when `get_stats` ran; that it read nothing, when it created a record and
  no read ran. No app can tell from its words whether an answer is about training, so the record is
  what says so. Otherwise there is no line. *What Coach read* opens from the line.
- A call's record holds the identities its read served that no earlier call of the turn holds.
  When `calls` has no room for them, the record holds their counts alone, `readTruncated: true`;
  the receipt adds those counts to its identity count and carries `truncated: true`. The call is
  never refused for `MAX_CALLS_BYTES`; only a call whose bare record does not fit is refused
  `coach-turn-volume`.

### §9.3 Pictures

- The phone stores the original, within `PICTURE_BYTES` and `PICTURE_EDGE`.
- The **model copy** is a JPEG with a long edge of at most `MODEL_PICTURE_EDGE` and at most
  `MODEL_PICTURE_BYTES`, made once and stored beside the original.
- On every seat, a picture leaves the device only as the model copy, uploaded once to the AI service for the turn
  (gym Coach on the AI service §4.1). Its
  `pictures` entry is `localOnly: true`, and a later sign-in does not upload it. Another device
  draws it as a picture held on the phone that sent it.
- A `pictures` entry is `{id, mediaType, localOnly?}`. Its `id` names the picture on the phone that
  sent it, in that phone's `picture:<id>` device row. On iOS the row holds the original and the model copy as
  base64. On Android it holds their metadata, and the bytes are files in `noBackupFilesDir/coach-pictures`,
  which no backup or device transfer carries.
- No screen speaks of where a picture goes. The privacy policy (`web/public/privacy.html`) does.

---

## §10 Testing and telemetry

### §10.1 Testing

- Each engine's turn runs in tests against the shared stories of `packages/api-contract/agent/turns/`
  (Coach engine §9).
- Each executor passes `abilities-3/` and `rules/` (§3.5).

### §10.2 Telemetry

A device sends one `coach_turn` event per turn that opened: state, seat, the code a failed turn
ended on, ability calls and refusals as counts, answer bytes and duration; and one `coach_ability`
event per ability call it ran: the catalog name and the outcome (`ok` or the refusal code). Neither
carries text, pictures, results or ids. iOS sends both
([IOS_OBSERVABILITY.md](../../IOS_OBSERVABILITY.md)): `coach_turn` with its ability calls,
refusals and answer bytes as counts, and a `coach_ability` for every call its executor ran. Android
sends both ([ANDROID_OBSERVABILITY.md](../../ANDROID_OBSERVABILITY.md)), a `coach_ability` for each read it opens a
turn with included. The server sees no turn.

---

## §11 Requirements on the sync engine

A phone Coach requires a gym replica per [the engine](../engine.md) with:
- the account's full history: no boot window on `session` and `set`;
- a signal that the replica's first pull of history is complete;
- the active replica's id, given to a commit, and the `activeReplicaChanged` event that announces
  every change of it (engine §7.12);
- a device row `runningTurn` in `device/gym`;
- `proposal` and `workoutProposal` records mintable by a replica, with `changes` computed by the shared diff rule and
  re-checked by the server on admission;
- `thread` and `message` as full records with the fields and merge rule of §9.1, `localOnly`
  pictures held in `picture:<id>` device rows. Gym's registry declares `thread`, `message`,
  `runningTurn` and `picture:<id>` (engine A.2, §2.4); a proposal's `threadId` is a plain string only
  the server writes: it names one of the server Coach's conversations, which are gone, on a proposal minted before
  they were;
- the derived reads of INV-5 computed on the replica.

---

## Appendix A: Constants

| Name | Value |
|---|---|
| `MAX_MODEL_CALLS` | 8 |
| `MAX_ABILITY_CALLS` | 12 |
| `MAX_ADDS` | 6 |
| `MAX_QUESTION_BYTES` | 8,000 |
| `MAX_ANSWER_BYTES` | 128 KiB |
| `MAX_RECEIPT_BYTES` | 16 KiB |
| `MAX_CALLS_BYTES` | 32 KiB |
| `MAX_PICTURES_PER_MESSAGE` | 1 |
| `CONTEXT_TURNS` | 24 |
| `CONTEXT_BYTES` | 24,000 |
| `CONTEXT_PICTURES` | 2 |
| `CONTEXT_READ_BYTES`, on Android | 64 KiB |
| `PICTURE_BYTES` | 5 MiB |
| `PICTURE_EDGE` | 4096 px |
| `MODEL_PICTURE_EDGE` | 1568 px |
| `MODEL_PICTURE_BYTES` | 1 MiB |
| `TOOL_RESULT_BYTES` | 16 KiB |
| `AI_INSTALLATION_ISSUES_PER_DAY` | 10 |
| `AI_INSTALLATION_GENERATIONS_PER_HOUR` | 30 |

## Appendix B: Open decisions

- **B-1 Agent rules for the log.** Appendix C marks these abilities `withheld` until canon sets
  them. Coach never logs, fixes or deletes a set, finishes or discards a workout, or writes a
  bodyweight ([brand foundations](../../design/brand-foundations.md), Gym). It keeps the lifter's notes whole: it saves
  one, changes what one says when that is no longer so, and deletes one the lifter asks it to or agrees to (owner,
  2026-12-29); each lands at once, with no Undo window. MCP runs `start_session`, `log_set`, `log_sets`, `finish_session`,
  `discard_session` and `import_session`. Proposals exist for routines and for the open workout,
  whose review the Gym file's Coach boards draw (08.56P, 08.57); `proposes` elsewhere needs a review
  drawn in canon.
- **B-2 The model per seat.** Decided: gym's profile names each seat's model, effort and output cap
  ([gym Coach on the AI service](../gym-coach-on-ai-service.md) §3, R-10).
- **B-5 Evaluation.** Signed-out conversations exist only on phones. Decide whether a lifter can
  send a conversation to Windmill for review.

## Appendix C: The catalog

`save_note`, `edit_note` and `delete_note` are `bound` here, and the iPhone offers them signed out: its Notes opens
signed out (ledger 7g), so its Coach keeps notes there too. `CatalogGen` names them (`opensSignedOut`) and writes their
seats `any` into the iPhone's catalogue, and fails where the catalog has no such ability or already gives it `any`.
Android and the web follow with their Notes; the rows then read `any`, and the names leave `CatalogGen`.

| Ability | Class | Agent | Seats | UI |
|---|---|---|---|---|
| `list_routines` | read | runs | any | Routines |
| `list_exercises` | read | runs | any | movement picker |
| `list_sessions` | read | runs | any | Log, history filters |
| `get_session` | read | runs | any | workout detail |
| `get_sessions` | read | runs | any | none |
| `last_time` | read | runs | any | logger prefill |
| `get_last_times` | read | runs | any | logger prefill |
| `get_stats` | read | runs | any | Progress |
| `get_record` | read | runs | any | movement record |
| `list_notes` | read | runs | any | Notes |
| `list_bodyweight` | read | runs | any | Bodyweight |
| `get_preferences` | read | runs | any | Settings |
| `create_routine` | add | runs | any | routine editor |
| `create_exercise` | add | runs | any | movement editor |
| `save_note` | add | runs | bound | Notes, new note |
| `edit_note` | change | runs | bound | Notes, editor |
| `share_session` | add | runs | bound | Share |
| `share_log` | add | runs | bound | Share log |
| `propose_routine_change` | change | proposes | any | routine editor |
| `propose_routine_removal` | remove | proposes | any | routine delete |
| `propose_workout_change` | change | proposes | any | This workout, Edit sets |
| `revoke_share` | remove | runs | bound | Share |
| `delete_note` | remove | runs | bound | Notes, delete |
| `start_session` | add | withheld (B-1) | any | Start workout |
| `log_set` | add | withheld (B-1) | any | logger |
| `log_sets` | add | withheld (B-1) | any | backfill |
| `import_session` | add | withheld (B-1) | any | backfill |
| `log_bodyweight` | add | withheld (B-1) | any | Bodyweight |
| `finish_session` | change | withheld (B-1) | any | Finish |
| `fix_set` | change | withheld (B-1) | any | set editor |
| `correct_session` | change | withheld (B-1) | any | workout correction |
| `update_exercise` | change | withheld (B-1) | any | movement editor |
| `reorder_notes` | change | withheld (B-1) | any | Notes |
| `set_preferences` | change | withheld (B-1) | any | Settings |
| `delete_set` | remove | withheld (B-1) | any | set delete |
| `discard_session` | remove | withheld (B-1) | any | Discard |
| `delete_bodyweight` | remove | withheld (B-1) | any | Bodyweight |
