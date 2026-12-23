# Gym history and log shares

The history is what a shared log shows. A device reads the same from its own copy of the log, and asks the server only for a log another person shared. It never derives lifetime progress from a history page.

It reads completed workouts. Query parameters are `from` (inclusive epoch milliseconds), `until` (exclusive epoch milliseconds), `exercise` (stable movement ID), `routine` (stable routine ID), `before` and `beforeId` (descending keyset cursor), and `limit` (1–200, default 50). Any other parameter is a 400. Ranges apply to session starts. A movement match includes the whole workout, not just that movement's sets. Routine names are frozen workout names; routine identity survives later deletion. Historical sessions whose routine had already been deleted before identity preservation have no routine filter identity.

The response contains:

- `sessions`: `{id, startedAt, finishedAt, routineId?, routineName, setCount, workingSetCount, reps, tonnageKg, exerciseNames, movements, sets}`. `movements` contains `{exerciseId,sets,reps,tonnageKg}` totals counting every set. A set is `{id, exerciseId, exercise, setNumber, weightKg, reps, completedAt}`. The safe history projection omits set notes, private Notes, Coach, planned targets and owner identity.
- `summary`: `{sessions, sets, reps, tonnageKg}` for the complete filtered scope, before pagination. Sets, reps and external volume count every set; volume clamps negative load to zero and multiplies a dumbbell load by the dumbbells the movement holds ([load count](gym/domain/README.md)). `setCount` counts all sets in that workout.
- `months`: `[{month:"2024-01", sessions}]`, month index in `timeZone` (IANA name, default UTC), newest first, for the complete filtered scope.
- `exercises` and `routines`: `[{id, name, sessions}]` for the same complete filtered scope; count means workouts containing that identity, not sets. Exercise facets also carry `equipment` when known; snapshots freeze it with the safe facts. Readers suppress estimates for bodyweight equipment or unknown equipment, without inferring equipment from a name.
- `next`: `{before, beforeId}` when another page exists, otherwise `null`.

`POST /gym/v1/log-shares` accepts `{id, mode:"snapshot"|"live", scope:"all"|"range", from?, until?}`. The client-minted `id` makes a retry a replay. All scope requires omitted range values. Range scope requires both boundaries with `from < until`. The response is `{id, token, url, mode, scope, from?, until?, createdAt, expiresAt}`. Lifetime is thirty days; `url` opens `#/gym/shared-log/{token}`. Changing the request under the same ID is a 409. Revoked IDs cannot create a replacement link.

`GET /gym/v1/log-shares` returns `{shares:[...]}` with active links only, and takes `limit` and `offset`. `DELETE /gym/v1/log-shares/{id}` is idempotent and returns 204. All three routes require the owner session.

`GET /gym/v1/shared-logs/{token}` is unauthenticated and accepts the history query. It returns the same safe history page plus `share:{mode,scope,from?,until?,createdAt,expiresAt}`. Recipient filters only narrow the authorized scope. Snapshot links freeze safe workout facts and names at creation; live links read the current completed workouts. Corrections and deletions affect live links; snapshots stay frozen. Unknown, revoked and expired tokens return the same 404. Reads by a link are served one at a time; one that waits too long, or whose answer has no room, is a 503 `busy`, to be sent again. No public request settles or modifies a workout. Private Notes, Coach conversations, set notes, planned targets and owner identity are absent from both persistence snapshots and public responses.

A preview is the device's own reading of its log with the proposed scope, and creates no link. One workout is shared by `POST /gym/v1/sessions/{id}/share` and opened by `GET /gym/v1/shared/{token}`.

The read accepts `projection=progress` to add `progress:{asOf,sessions}`. The series covers the complete filtered authorized scope, independently of pagination; snapshot progress derives only from frozen facts. Without that parameter the progress field is omitted.

A completed workout is corrected through sync by gym's `gym.correctSession` command, whose arguments `gym/sync/gym.registry.json` declares and whose rules [the corpus README](gym/sync/corpus/README.md) states (engine.md A.2). Its `routineName` is a historical display override: session reads return it as optional `session.routineName`, and history rows resolve it. It does not modify the living routine or any part of the frozen `session.plan` snapshot. Readers use `session.routineName ?? session.plan?.routine`.

Progress movements also carry optional `mostReps`, a performed fact for the zero-load set with the most reps (equal reps choose the smallest set ID). Signed heaviest and qualified estimates keep their existing meanings.
