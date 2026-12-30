# Operating the subscription service

The [architecture](ARCHITECTURE.md) describes the crates, storage model and sweep workers. The
[specification](../../docs/foundation/subscriptions.md) defines every invariant (`INV-1`…`INV-15`)
and wire contract. Host provisioning, image pins, Caddy routing and backups live in the
[deployment runbook](../../deploy/README.md#the-subscription-service).

All host commands below run from `~/windmill` on the VPS over SSH. Never paste emails, signed
payloads, store transaction IDs, original transaction IDs, purchase tokens, account tokens or bearer
secrets into tickets, chat or logs.

Without SSH, Actions → **Ops · subscriptions** runs on the host what this runbook needs there and
prints only allowlisted fields, counts and labels (the repository is public):

- `runbook-reads` runs the read-only steps of §1, §2, §3 and §6 step 1 as written below, for an
  account and a subscription nobody holds (`00000000-0000-4000-8000-000000000000`), so every answer
  is one this runbook names and nothing is written.
- `sandbox-subscriptions` shows what the ledger holds of each sandbox subscription, numbered in the
  order it started, and prints no id of any kind: its store, environment and state; how many periods
  it has; its current period and next renewal to the minute in UTC; whether it renews; its ledger
  entries counted by kind; whether the account holding it has a sandbox entitlement and until when
  it grants access; and whether that account has a production entitlement, yes or no. It reads the
  ledger in one statement, in a session whose every transaction is read-only
  (`default_transaction_read_only`, so the database refuses a write), and each account through §1's
  account read inside the host. An account the read does not answer prints `entitlement: unread` and
  fails the run.

  ```text
  1. app_store, sandbox, active
     periods: 2
     current period: 2026-12-10 10:27 UTC to 2027-01-09 10:27 UTC
     next renewal: none
     auto-renew: off
     ledger entries: bound 1, period_recorded 2, renewal_turned_off 1, renewed 1, started 1
     sandbox entitlement: yes, access until 2027-01-09 10:27 UTC
     production entitlement: yes
  2. app_store, sandbox, active
     periods: 1
     current period: 2026-12-20 10:27 UTC to 2027-01-19 10:27 UTC
     next renewal: 2027-01-19 10:27 UTC
     auto-renew: on
     ledger entries: period_recorded 1, started 1
     entitlement: none, no account holds the subscription
  ```
- each `drill-*` fires one alert of [§7](#7-alerts-reference--verification) on purpose and puts back
  what it moved before it ends. `drill-drift` waits for the hourly pass, so it runs for up to 90
  minutes.
- `door-close` and `door-open`, from `main` alone, close and open the App Store's door at Caddy. While
  `~/windmill/maintenance/app-store-door-closed` stands, Caddy answers `/v1/stores/app-store/*` with
  `503`, past the `403` for a client outside Apple's subnet, and reads the file on each request. Each
  task proves itself with a test notification in the chosen environment: `delivery_failed` with
  `unsuccessful_http_response_code` while closed, `delivered` while open. Apple keeps what the door
  refused in its notification history, which the hourly sweep reads.
- `door-drill` is m3-run-the-sweep's door check in one run. It reads the ledger's next sandbox
  renewal and refuses, changing nothing, unless the renewal is 15 to 90 minutes on and the door is
  open. Fifteen minutes before the renewal it closes the door and proves it closed. It waits for the
  first hourly pass after the renewal, until 70 minutes after it, and checks that the pass recorded
  the renewal from Apple's status: `sweep.due` `updated` 1, one period more, access moved to the next
  day; and that history kept what the door refused in the inbox. Then it opens the door and proves it
  open. The door opens however the run ends: through a trap on the host, through the job's last step
  (`if: always()`), and through a backstop on the host 85 minutes after the renewal for a runner that
  is gone. Each takes away door-drill's own closing alone, and the drill links its file in only where
  none stands, so a door closed by `door-close` or by hand stays closed. It prints counts, labels,
  verdicts and minute times, never an id, and its job ends within three hours. Start it by hand, 90
  to 15 minutes before the renewal: GitHub starts this repository's scheduled runs hours late, and
  the two set for 2026-12-21 never started before their renewal.
- `test-notification` is §5 step 4.

## Topology & access

- **Public port `8082`**: Caddy forwards `/v1/stores/*` here (`POST /v1/stores/app-store/notifications`
  is restricted at Caddy to Apple's `17.0.0.0/8`; `POST /v1/stores/play-store/notifications` is open to any
  address, since the service checks who brings a message).
- **Internal port `8083`**: bound to `subscriptions-internal:8083` on the `internal: true` Docker
  network `internal-doors`, shared with `server` and `roadmap` alone. Never publish `:8083` to the host or route it
  through Caddy. Every `/internal/v1/*` route requires `Authorization: Bearer $SUBSCRIPTIONS_INTERNAL_TOKEN`.
- **Database `windmill_subscriptions`**: owned by role `windmill_subscriptions`. `pg_hba.conf` rejects
  the backend's `windmill` role; connect as `windmill_subscriptions` with `SUBSCRIPTIONS_DB_PASSWORD`
  from `~/windmill/.env`.

Check service health and live logs:

```sh
docker compose ps subscriptions
docker compose exec -T subscriptions curl -fsS http://subscriptions-internal:8083/health
docker compose logs --tail 100 subscriptions
```

The same lines reach Sentry Logs. A line names the store's environment `store_environment`, never
`environment`, which Sentry reads as its deployment's: find sandbox's lines with
`store_environment:sandbox`, and the deployment's with `environment:production`.

---

## 1. Look up an account's subscription

Query `GET /internal/v1/accounts/{accountId}` through the running container's own environment so
`SUBSCRIPTIONS_INTERNAL_TOKEN` never appears in host shell history or `ps`:

```sh
ACCOUNT_ID="<canonical-lowercase-uuid>"
docker compose exec -T subscriptions sh -ec \
  'curl -fsS -H "Authorization: Bearer $SUBSCRIPTIONS_INTERNAL_TOKEN" \
    "http://subscriptions-internal:8083/internal/v1/accounts/$1"' _ "$ACCOUNT_ID"
```

To verify the backend's exact network path over `internal-doors`, run the same read from `server`:

```sh
docker compose exec -T server sh -ec \
  'curl -fsS -H "Authorization: Bearer $SUBSCRIPTIONS_INTERNAL_TOKEN" \
    "$SUBSCRIPTIONS_INTERNAL_URL/internal/v1/accounts/$1"' _ "$ACCOUNT_ID"
```

The response returns `{entitlement, subscriptions}`: the account's folded `production` and `sandbox`
entitlement blocks, plus each bound subscription with its `subscriptionId`, `environment`, `state`,
`boundAt`, `boundBy`, `periods` and `events`. A non-canonical UUID answers `400 {"code":"invalid_account_id"}`.
An account with no bound subscriptions answers empty entitlement blocks and `"subscriptions": []`.

Check what the backend's entitlement copy and feed cursor hold (read-only, no PII). psql substitutes
`:'acct'` only in what it reads from stdin, never in a `-c` string, so the account's query goes on stdin:

```sh
docker compose exec -T db psql -U windmill -d windmill -X -v ON_ERROR_STOP=1 \
  -c "SELECT epoch, seq FROM subscription_feed_cursor;"
printf '%s\n' "SELECT seq, production_access_until, sandbox_access_until FROM account_entitlements WHERE account_id = :'acct';" \
  | docker compose exec -T db psql -U windmill -d windmill -X -v ON_ERROR_STOP=1 -v acct="$ACCOUNT_ID"
```

The cursor's `epoch` stays empty and its `seq` 0 until the follower applies the ledger's first event.

Read-only diagnostics against `windmill_subscriptions` (aggregate counts and state only; never select
`signed_payload`, `store_subscription_id` or `store_transaction_id` into shared transcripts):

```sh
PGPASSWORD=$(sed -n 's/^SUBSCRIPTIONS_DB_PASSWORD=//p' .env) \
  docker compose exec -T -e PGPASSWORD db psql -U windmill_subscriptions -d windmill_subscriptions -X -v ON_ERROR_STOP=1 \
  -c "SELECT epoch, latest_seq FROM ledger;" \
  -c "SELECT store, environment, state, count(*) FROM subscriptions GROUP BY 1, 2, 3 ORDER BY 1, 2, 3;" \
  -c "SELECT count(*) AS unsettled, count(*) FILTER (WHERE attempts > 0) AS retrying, \
             CASE WHEN count(*) > 0 THEN greatest((now_millis() - min(received_at)) / 1000, 0) END AS oldest_age_s \
      FROM inbox WHERE settled_at IS NULL;" \
  -c "SELECT store, environment, synced_through FROM history_watermarks ORDER BY 1, 2;"
```

---

## 2. Refresh a subscription from the store

Force an immediate pull of the subscription's state from its store and apply it to the ledger using the
service's `subscriptionId` (UUID from `GET /internal/v1/accounts/{accountId}`):

```sh
SUBSCRIPTION_ID="<canonical-lowercase-uuid>"
docker compose exec -T subscriptions sh -ec \
  'curl -sS -w "\nHTTP %{http_code}\n" -X POST \
    -H "Authorization: Bearer $SUBSCRIPTIONS_INTERNAL_TOKEN" \
    "http://subscriptions-internal:8083/internal/v1/subscriptions/$1/refresh"' _ "$SUBSCRIPTION_ID"
```

Interpret the response:

| HTTP | Body | Meaning & next step |
|---|---|---|
| `200` | `{"seq": N}` | State pulled, verified, applied and `verified_at` stamped. `seq` is the subscription's newest event (unchanged if store state matched the ledger). Confirm `subscription_feed_cursor.seq >= N` in the backend DB within ~5 s. |
| `400` | `{"code":"invalid_subscription_id"}` | `SUBSCRIPTION_ID` is not a canonical lowercase hyphenated UUID. |
| `404` | `{"code":"unknown_subscription"}` | No subscription with that UUID exists in `windmill_subscriptions`. |
| `503` | `{"code":"store_api_unavailable"}` | The settings of the subscription's store, `SUBSCRIPTIONS_APP_STORE_API_*` or `SUBSCRIPTIONS_PLAY_STORE_*`, are unset in `.env`. |
| `503` | `{"code":"store_unavailable"}` | The store's API failed, or what it answered could not be applied. Check the `store.refresh` log line's `code` (`api_unauthorized`, `api_rate_limited`, `api_unreachable`, `api_not_found`, etc., and for Google Play the same words after `play_`, as `play_api_forbidden`). |
| `503` | `{"code":"unavailable"}` | Ledger read or write failed. Check the `store.refresh` log line's `code` and `sqlstate`. |

---

## 3. Replay notification history

Use the built-in CLI subcommand inside the `subscriptions` container (which already holds
`SUBSCRIPTIONS_DATABASE_URL` and `SUBSCRIPTIONS_APP_STORE_API_*`). Every returned payload is
verified against Apple's pinned root, deduplicated in `inbox` by `notification_id` and applied
through the normal pipeline. Manual replays leave `history_watermarks` untouched so backfilling an
older window can never create a gap ahead of the hourly sweep.

Replay the last `N` hours (clamped to Apple's retention: 180 days in production, 30 days in sandbox):

```sh
docker compose exec -T subscriptions subscriptions replay-history production --since-hours 24
```

Replay an explicit epoch-millisecond window (use this to backfill after a restore or to split a
window that hit the 100-page cap):

```sh
docker compose exec -T subscriptions subscriptions replay-history production \
  --from-ms 1764000000000 --to-ms 1764086400000
```

Replace `production` with `sandbox` to replay sandbox notifications.

The command emits one structured `sweep.history` JSON line with `store`, `store_environment`, `pages`,
`fetched`, `applied`, `settled`, `duplicates`, `awaiting`, `refused`, `failed`, `truncated` and
`duration_ms` (never signed payloads or IDs), and exits `0` when all pages complete without failure or truncation. If
`truncated` is `true`, split the `[from-ms, to-ms]` range into smaller slices and re-run. Until the app's
first production release Apple answers `production` with 401 whatever the key: the line carries `code`
`api_unauthorized` at `INFO` while the ledger holds no production subscription, and the command exits `1`
with nothing replayed.

Verify `history_watermarks` and `inbox` afterwards:

```sh
PGPASSWORD=$(sed -n 's/^SUBSCRIPTIONS_DB_PASSWORD=//p' .env) \
  docker compose exec -T -e PGPASSWORD db psql -U windmill_subscriptions -d windmill_subscriptions -X -v ON_ERROR_STOP=1 \
  -c "SELECT store, environment, synced_through FROM history_watermarks ORDER BY 1, 2;" \
  -c "SELECT environment, outcome, count(*) FROM inbox GROUP BY 1, 2 ORDER BY 1, 2;"
```

---

## 4. Transfer a binding

**Never run raw `UPDATE subscriptions SET account_id = ...`.** Direct SQL skips `events`,
`entitlement_subscriptions`, `ledger.latest_seq`, period attribution (`left_with`) and `store_hints`,
leaving the backend's `account_entitlements` permanently out of sync and violating `INV-9` and
`INV-13`.

Use the atomic `transfer-binding` subcommand:

```sh
SUBSCRIPTION_ID="<subscription-uuid>"
TARGET_ACCOUNT_ID="<target-account-uuid>"
docker compose exec -T subscriptions subscriptions transfer-binding "$SUBSCRIPTION_ID" "$TARGET_ACCOUNT_ID"
```

What it does in one transaction:

1. Locks `target_account_id` shared and refuses if the account is in `erased_accounts` (`account_erased`).
2. Locks the subscription's lineage and verifies it exists (`unknown_subscription`). Returns exit `0`
   (`already_bound`) without writing if the subscription is already bound to `target_account_id`.
3. Updates `subscriptions` with `account_id = target_account_id`, `bound_at = now_millis()`,
   `bound_by = 'claim'`.
4. Preserves period attribution (`INV-13`, §6.3):
   - Moving from an existing account restates its earlier periods with `left_with = old_account` and
     emits `unbound` (under the old account) followed by `bound` (under the target account). Earlier
     periods are **not** re-emitted as `period_recorded` under the target account, so already-funded
     grants are not double-funded and any later refund closes the old account's grant. Future renewals
     belong to the target account.
   - Binding an unbound subscription emits `bound` followed by `period_recorded` for each period
     that still follows the binding (`left_with IS NULL AND NOT left_with_no_one`).
5. Drops any pending `store_hints` owed for the old account and enqueues `target_account_id` in
   `store_hints` so `StoreHintSweep` updates Apple's `appAccountToken` within a minute. A subscription from
   Google Play owes none: Google takes a hint only at the purchase and goes on naming the account it was bought
   under, which moves nothing back (§4 of the specification).
6. Appends the events under the `seqs` lock with updated entitlement snapshots for both accounts so
   the backend `FeedFollower` moves `account_entitlements` automatically.

The command logs one `operator.transfer_binding` JSON line (`outcome`, `had_previous_account`,
`events`, `newest_seq`, `duration_ms`) with zero IDs. Verify after running:

1. `GET /internal/v1/accounts/<old-account-uuid>` no longer lists the subscription.
2. `GET /internal/v1/accounts/<target-account-uuid>` lists the subscription with `"boundBy":"claim"`.
3. `SELECT seq FROM subscription_feed_cursor` in `windmill` is `>= newest_seq`.

---

## 5. Rotate the App Store In-App Purchase key

Zero-downtime rotation (old key remains valid until the new key is proven live):

1. **Mint a new key** in App Store Connect → Users and Access → Integrations → In-App Purchase.
   Download the `.p8` file once and record the new **Key ID** (the **Issuer ID** stays unchanged).
   Do **not** revoke the old key yet.
2. **Update GitHub configuration** (Settings → Secrets and variables → Actions):
   - Variable `SUBSCRIPTIONS_APP_STORE_API_KEY_ID` → new Key ID.
   - Secret `SUBSCRIPTIONS_APP_STORE_API_PRIVATE_KEY` → contents of the new `.p8` PEM (`deploy.yml`
     strips line breaks when rendering `~/windmill/.env`).
3. **Deploy** by dispatching **Deploy to VPS** from `main` (Compose detects the changed env and
   recreates `subscriptions` on its pinned image). Confirm `subscriptions` is `(healthy)` and logs
   `"app_store_api":true` on startup.
4. **Prove the new key** before revoking the old one:

   ```sh
   docker compose exec -T subscriptions subscriptions test-notification sandbox
   ```

   Confirm exit `0` and `{"operation":"store.test_notification","outcome":"delivered","send_attempt_result":"SUCCESS",...}`,
   plus a matching `store.notification` line (`outcome="settled"`, `code="test"`) in
   `docker compose logs --tail 20 subscriptions`. Once production notifications are configured in
   App Store Connect, verify `production` the same way.
5. **Revoke the old key** in App Store Connect and delete the downloaded `.p8` file from your local
   machine.

If step 4 fails with `api_unauthorized`, verify Key ID, Issuer ID and PEM match App Store Connect,
fix GitHub secrets/variables and re-deploy before revoking the old key. Production answers `api_unauthorized`
to every key until the app's first production release, so until then prove the key in `sandbox` only.

---

## 6. Restore `windmill_subscriptions` from backup

Replacing production ledger data requires the owner's approval. Pause deployments first.

1. **Verify the backup dump** on the VPS (`~/windmill`). A dump exists only if Actions →
   **Production backup** (`gym-backup.yml`) was run, since nothing backs the ledger up on a schedule:
   `ls backups/subscriptions-*.dump`. The host has no `pg_restore`, so the `db` container reads the dump:

   ```sh
   RESTORE_DUMP="$PWD/backups/subscriptions-<stamp>.dump"
   sha256sum -c "${RESTORE_DUMP}.sha256"
   docker compose exec -T db pg_restore --list < "$RESTORE_DUMP" | head -n 20
   ```

   Confirm the header names `windmill_subscriptions`.

2. **Stop the service, restore, replace `ledger.epoch`, and restart**:

   Replacing `ledger.epoch` is **mandatory** (spec §5.2, §6.1 `INV-11`): it signals the backend's
   `FeedFollower` that the ledger was restored so it rebuilds `account_entitlements` from `seq = 0`
   in one transaction instead of staying stranded past `latest_seq` or missing rewritten events.

   ```sh
   set -eu
   RESTORE_DUMP="$PWD/backups/subscriptions-<stamp>.dump"
   export PGPASSWORD=$(sed -n 's/^SUBSCRIPTIONS_DB_PASSWORD=//p' .env)
   docker compose stop subscriptions
   docker compose exec -T db dropdb -U windmill windmill_subscriptions
   docker compose run --rm -T subscriptions-db
   docker compose exec -T -e PGPASSWORD db pg_restore -U windmill_subscriptions -d windmill_subscriptions \
     --single-transaction --exit-on-error --no-owner --no-acl < "$RESTORE_DUMP"
   NEW_EPOCH=$(docker compose exec -T -e PGPASSWORD db psql -U windmill_subscriptions -d windmill_subscriptions \
     -XAtq -v ON_ERROR_STOP=1 -c 'update ledger set epoch = gen_random_uuid() returning epoch')
   echo "restored epoch: $NEW_EPOCH"
   docker compose start subscriptions
   docker compose exec -T subscriptions curl -fsS http://subscriptions-internal:8083/health
   ```

3. **Verify the backend follower rebuilt `account_entitlements`**:
   - `docker compose logs --tail 30 subscriptions` shows `"message":"ledger open"` with `"epoch":"$NEW_EPOCH"`.
   - `docker compose logs --tail 50 server` shows an ERROR line `accounts.ledger` with outcome `rebuilt` and its
     `cause`, which is a Sentry Issue too.
   - Confirm the backend cursor moved onto the new epoch:

     ```sh
     docker compose exec -T db psql -U windmill -d windmill -X -v ON_ERROR_STOP=1 \
       -c "SELECT epoch, seq FROM subscription_feed_cursor;"
     ```

4. **Recover notifications missed after the backup timestamp**:

   Compute the backup timestamp in epoch milliseconds (`BACKUP_MS`) minus a 5-minute overlap, and
   replay Apple's notification history up to now:

   ```sh
   NOW_MS=$(($(date +%s) * 1000))
   docker compose exec -T subscriptions subscriptions replay-history production \
     --from-ms "$BACKUP_MS" --to-ms "$NOW_MS"
   ```

   Repeat for `sandbox` if sandbox testers were active. Confirm `inbox` settles cleanly (section 3).

---

## 7. Alerts reference & verification

All subscription service alerts route to the shared Sentry project (`SENTRY_DSN`,
`SENTRY_ENVIRONMENT=production`), and each of the six signals below has its Sentry alert rule
([Where an alert lands](#where-an-alert-lands)). No alert or log line carries signed payloads,
transaction IDs, account hints, emails or IPs.

| # | Alert | Source & Sentry signal | Exact operation / slug & code | Trigger threshold & throttle | Safe verification |
|---|---|---|---|---|---|
| 1 | **Door failures** | `subscriptions` · Sentry **Issue** (`level:error`) | `operation:store.notification`, `operation:store.claim`, or `operation:store.refresh` (tagged `code`, optional `sqlstate`, fingerprinted `[operation, code]`). Also `account.unbind`, `feed.read`, `account.read`, `ledger.open`, `store.hint`, `store.acknowledgement`, `store.open`. A failure of `store.hint`, `store.acknowledgement`, `sweep.due`, `sweep.drift` or `sweep.history` in one store environment's work is also tagged `store_environment` and fingerprinted `[operation, code, store_environment]`, so production's and sandbox's are separate Issues. | Immediate on ledger error, unsupported/unverifiable notification, `latest_unconfirmed`, or abandoned delivery; pull failures (`api_*`, `play_api_*`) throttled once per 10 min per Issue. `store.acknowledgement` `play_acknowledgement_overdue` leaves two days to act before Google gives the money back ([§8](#8-open-google-play)). | Local/CI: `cargo test --test alerts door_failures_fire_sentry_errors` (with `SUBSCRIPTIONS_TEST_DATABASE_URL`). Production: Ops · subscriptions → `drill-inbox` writes a sandbox inbox row whose payload is not signed (`drill-<stamp>-unverifiable`); the next 1-minute pass settles it unverifiable and reports a `sweep.inbox` Error, and the drill deletes the row. Do **not** break the production database to test. |
| 2 | **Refused delivery rate** | `subscriptions` · Sentry **Warning** (`level:warning`) | `operation:store.notification`, `code:refused_rate` (extras: `refusals`, `window_s`). Individual pre-signature refusals stay log-only (`INFO`) so one stray probe never pages. | `>= 20` refused deliveries within a rolling **5-minute** (`300 s`) window; throttled once per **10 minutes**. Accompanied by `WARN` log `store.notification refused rate`. | Local/CI: `cargo test --test alerts refused_delivery_burst_fires_warning_while_single_refusal_does_not`. Production: Ops · subscriptions → `drill-refused-rate` sends 20 malformed requests to `http://127.0.0.1:8082/v1/stores/app-store/notifications` **from inside the `subscriptions` container** (bypasses Caddy's `17.0.0.0/8` check; stores nothing in the inbox) and checks the `refused_rate` line. |
| 3 | **Inbox backlog** | `subscriptions` · Sentry **Warning** (`level:warning`) | `operation:sweep.inbox`, `code:backlog` (extras: `unsettled`, `oldest_age_s`). | Checked at the end of each 1-minute `InboxSweep` pass: `unsettled >= 100` rows **or** oldest unsettled (non-failed) row age `>= 15 minutes` (`900 s`); throttled once per **10 minutes**. Accompanied by `WARN` log `sweep.inbox backlog`. | Local/CI: `cargo test --test alerts inbox_backlog_fires_warning_for_stale_and_deep_queues`. Production: `drill-inbox` also writes `drill-<stamp>-backlog`, kept 16 minutes ago and waiting an hour, so the next pass reports the backlog without applying it; the drill deletes both its rows and shows none left. Write no other rows into the production `inbox` by hand. |
| 4 | **Missed sweep** | `subscriptions` · Sentry **Cron Monitor** | Monitor slug: **`subscriptions-hourly-sweep`**. Schedule: `Interval(60 minutes)`, `checkin_margin: 10 minutes`, `max_runtime: 30 minutes`. Emits `InProgress` → `Ok` (or `Error` on failure/truncation/panic). A production 401 met before Apple served any page of the pass, while the ledger holds no production subscription, is taken for Apple's answer before the app's first release: logged at `INFO` with `code` `api_unauthorized`, not reported, and the pass checks in `Ok`. **Active only while `SUBSCRIPTIONS_APP_STORE_API_*` or `SUBSCRIPTIONS_PLAY_STORE_*` is set.** | Sentry Cron Monitor alerts on missed check-in (> 70 min since last), `Error` check-in, or runtime > 30 min. | Local/CI: `cargo test --test alerts hourly_sweep_emits_cron_monitor_ok_and_error_check_ins`. Production: `subscriptions-hourly-sweep` shows green hourly `Ok` check-ins in Sentry Crons. Ops · subscriptions → `drill-sweep-monitor` sends one `error` check-in with the service's own DSN, as a failed pass does; the monitor turns failed, and the next pass's `Ok` check-in clears it. A missed check-in takes the sweep silent for 70 minutes and is not drilled. |
| 5 | **Follower lag** | `server` (backend) · Sentry **Issue** | **`operation:accounts.ledger`, `outcome:stalled`**, from the ERROR line of the same fields, whose `fault` is the cause. Related Issues of the accounts service: `accounts.ledger` `rebuilt` (after a restore), `unknown word` and `conflict` (a period recorded again under another account), `accounts.owed subscriptions unbind` (`owed` > 5 min), `accounts.owed ai grant` (`owed` > 5 min / `conflict`). | Fires when `LedgerFollower` makes no progress for **60 s** (`STALLED_AFTER`) while the ledger has newer events or cannot be read; throttled once per **5 minutes**. | The accounts service's wire tests (`windmill_one_test.py`). Production: `subscription_feed_cursor.seq` stands at `windmill_subscriptions`'s `ledger.latest_seq` within 5 s. Ops · subscriptions → `drill-follower-stall` pauses `subscriptions` (its door and sweeps wait too) until `server` logs the stall, at most 3 minutes, then unpauses it and shows the follower reading again. |
| 6 | **Drift** | `subscriptions` · Sentry **Warning** (`level:warning`) | `operation:sweep.drift`, `code:drift`, `store_environment` of the drifted subscription (fingerprinted `[operation, code, store_environment]`). Accompanied by `WARN` log `sweep.drift` (`outcome="drift"`, `store`, `store_environment`, `events`). | Any non-terminal subscription whose `verified_at` is absent or `> 7 days` old and whose hourly status pull records `>= 1` event (indicating a missed notification); throttled once per **10 minutes**. Pass still finishes cron monitor `Ok` if no technical errors occurred. | Local/CI: `cargo test --test alerts drift_detection_fires_sentry_warning`. Production: Ops · subscriptions → `drill-drift` takes the newest active sandbox subscription that renews and whose period ends more than three hours on. Five minutes before the hourly pass is due (an hour after the newest `sweep.history` line), it moves `next_charge_at` one minute on and clears `verified_at`. The pass's pull records one `updated` entry, reports the Warning and puts the charge back; the drill puts `verified_at` back, and the charge too if no pass came within 10 minutes of its time, retrying for five minutes should the ledger refuse. It prints field names, counts and verdicts only, never an id, and may run for up to 90 minutes. The pull also moves `observed_at` and `cancellation_observed_at` to Apple's newer statement, as every pull does. |

### Where an alert lands

Every alert above lands in the Sentry project `backend` and nowhere else: the analytics service's
Telegram sender carries business alerts only. Each alert has a Sentry alert rule of its own, scoped
to the `production` environment. A rule runs on every event of an Issue it matches and tells at most
once an hour for each Issue, by email to the Issue's owners or, when it has none, to every member:

| Rule | Matches | Sends |
|---|---|---|
| Windmill One · door failures | level `error` or `fatal`, `operation` one of `store.notification`, `store.claim`, `store.refresh`, `store.hint`, `account.unbind`, `feed.read`, `account.read`, `ledger.open`, `sweep.inbox`, `sweep.due`, `sweep.drift`, `sweep.history` | email, owners else all members |
| Windmill One · refused rate | level `warning`, `operation:store.notification`, `code:refused_rate` | email, owners else all members |
| Windmill One · inbox backlog | level `warning`, `operation:sweep.inbox`, `code:backlog` | email, owners else all members |
| Windmill One · missed sweep | the Issues of the cron monitor `subscriptions-hourly-sweep` (a missed, failed or timed-out check-in), level `error` or `fatal` | email, owners else all members |
| Windmill One · follower lag | `operation` one of `accounts.ledger`, `accounts.owed subscriptions unbind`, `accounts.owed ai grant` | email, owners else all members |
| Windmill One · drift | level `warning`, `operation:sweep.drift`, `code:drift`, either `store_environment` | email, owners else all members |

Sentry's default rule, *Send a notification for high priority issues*, also emails the project's
recently active members when an Issue is new or escalates at high priority, so an Error of alert 1, 4
or 5 can arrive twice. The stall's Issue is titled `accounts.ledger stalled`.

## 8. Open Google Play

Google Play's half is built and shut: without its four settings its notification door is a 404, its claims answer
`503`, and nothing asks Google anything. These steps open it. They need the developer account's owner in the Play
Console and an editor of a Google Cloud project; no key and no name of an account goes into the repository, whose
workflow logs are public too.

**In Google Cloud**, in one project:

1. Enable the *Google Play Android Developer API* and the *Cloud Pub/Sub API*.
2. Make two service accounts, without any role in the project. The **reader** calls the Developer API: make it one
   JSON key. The **messenger** is who Pub/Sub signs in as: it gets no key. Give Pub/Sub's own service agent
   (`service-<project number>@gcp-sa-pubsub.iam.gserviceaccount.com`) the role *Service Account Token Creator* on
   the messenger.
3. Make a topic, and give `google-play-developer-notifications@system.gserviceaccount.com` the role *Pub/Sub
   Publisher* on it.
4. Make a **push** subscription to the topic:
   - endpoint `https://<DOMAIN_API>/v1/stores/play-store/notifications`;
   - authentication on, as the messenger, with the same address as its audience;
   - payload unwrapping **off**: the service reads the message in its wrapper;
   - **expiration *never***. As it is made, a subscription without a delivery for 31 days is deleted, and with few
     buyers a month without a message is likely;
   - message retention 7 days, retry after exponential backoff from 10 to 600 seconds, no dead-letter topic.

**In the Play Console:**

5. Users and permissions → Invite new users: the reader's address, with *View financial data, orders, and
   cancellation survey responses* and *Manage orders and subscriptions* for the app. The second is what an
   acknowledgement needs. Google may take a day to let a new user in; until then the service answers nothing but
   `play_api_unauthorized` or `play_api_forbidden`.
6. The subscription `works.windmill.app.one.monthly` with one base plan: monthly, auto-renewing, no prepaid one, with a
   grace period and an account hold.

**In the repository**, Settings → Secrets and variables → Actions, all four as secrets:

7. `SUBSCRIPTIONS_PLAY_STORE_SERVICE_ACCOUNT_KEY`, the reader's JSON key file as it is;
   `SUBSCRIPTIONS_PLAY_STORE_PUSH_AUDIENCE`, the audience of step 4;
   `SUBSCRIPTIONS_PLAY_STORE_PUSH_SERVICE_ACCOUNT`, the messenger's address;
   `SUBSCRIPTIONS_PLAY_STORE_PUSH_SUBSCRIPTION`, the push subscription's full name,
   `projects/<project>/subscriptions/<name>`. Deploy, and confirm `"play_store":true` in the `starting` line. A
   value that is missing is named beside it in a warning, and a key file the service cannot read in the error
   `store.open`; Google Play's door then stays shut, and the App Store's half goes on.

**Then prove the way before anything is sold:**

8. Play Console → Monetize with Play → Monetization setup → Real-time developer notifications: enable them, choose
   *Subscriptions and voided purchases only*, enter the topic's full name, and leave the topic for license testers
   unset, since the service listens to one. Save, then **Send test notification**. The service writes one line,
   `store.notification` with `"store":"play_store"`, `"outcome":"settled"`, `"code":"play_test"`, and changes nothing.
   No line at all: the topic, its publisher or the endpoint is wrong. `refused` names what did not match:
   `play_audience`, `play_service_account`, `play_subscription` or `play_package`.
9. Add `store.open` and `store.acknowledgement` to the Sentry rule *Windmill One · door failures*
   ([§7](#where-an-alert-lands)).

Selling stays shut after all this: `SUBSCRIPTIONS_PURCHASABLE_STORES` opens it, on its own.

### Google Play fails

| `code` | What it means and what to do |
|---|---|
| `play_settings_refused` | The start could not read the key file, so Google Play's door is shut. Set the secret anew with the whole file and deploy, within three days: until then no purchase is acknowledged. Google brings its messages again for seven |
| `play_api_unauthorized` | Google does not take the key: it was deleted, or its account was. Make a new one, as below |
| `play_api_forbidden` | The developer account does not let the reader in, or took one of its two rights away. Step 5 |
| `play_api_rate_limited`, `play_api_server_error`, `play_api_unreachable` | Google's own trouble. Every message waits and is tried again each minute |
| `play_acknowledgement_overdue` | A purchase has waited a day for the word that keeps its money. The line's `code` says why Google did not take it; a `refused` one is tried again each hour. The money goes back three days after the purchase, and the plan ends |
| `play_unknown_state`, `play_unknown_product`, `play_unknown_value`, `play_incomplete` | Google says something this build does not read. The message waits a day; a release that reads it within that day loses nothing, and later the hourly pass finds the plan |

While Google lets the service in no more, nobody loses a plan at once: access stands until the end of what was paid for,
and 24 hours more where the plan renews.

**A new key**: make a second key for the reader, set the secret, deploy, and refresh a Google Play subscription
([§2](#2-refresh-a-subscription-from-the-store)); then delete the old key in Google Cloud.

### Before the app moves to another developer account

Plans, tokens and orders move with the app, and the service goes on calling Google by the package's name. What does not
move is who may ask: the old account's invitation is worth nothing for the app once it has moved.

1. **Before the transfer**, invite the reader into the *new* developer account with both rights of step 5.
2. After it, invite it for the app itself if the console asks for that, look at the topic under Monetization setup in the
   new account, and send a test notification.
3. Refresh one Google Play subscription ([§2](#2-refresh-a-subscription-from-the-store)): `200` says the readings go on.

Without step 1 every reading answers `play_api_forbidden`. Someone whose plan renews in that time loses access a day
after the renewal, though they paid, and has it back with the first reading that succeeds: `sweep.due` makes one
within the hour.

---

## Run it on this machine

The commands here run from `services/subscriptions/`, against a PostgreSQL on this machine. The service migrates its ledger
as it starts, so it needs a role and an empty database:

```sh
createuser -h /tmp windmill_subscriptions
createdb -h /tmp -O windmill_subscriptions windmill_subscriptions
```

`SUBSCRIPTIONS_APP_STORE_TEST_ROOT` makes the notification door trust the test chain beside Apple's root, so it believes what
`app_store_test_signer` signs. The service refuses that variable unless `SENTRY_ENVIRONMENT` is `local`, `development`,
`test` or `ci`.

```sh
TOKEN=$(openssl rand -hex 32)
SUBSCRIPTIONS_PUBLIC_ADDRESS=127.0.0.1:8082 SUBSCRIPTIONS_INTERNAL_ADDRESS=127.0.0.1:8083 \
  SUBSCRIPTIONS_DATABASE_URL="postgresql:///windmill_subscriptions?host=/tmp&user=windmill_subscriptions" \
  SUBSCRIPTIONS_APP_STORE_TEST_ROOT=tests/fixtures/app_store/test-chain/root.cer \
  SUBSCRIPTIONS_INTERNAL_TOKEN="$TOKEN" SENTRY_ENVIRONMENT=local cargo run --bin subscriptions
```

In a second terminal, with the same `TOKEN`, sign one of the example notifications and post it as Apple does:

```sh
SIGNED=$(cargo run -q -p app_store_test_signer < tests/fixtures/app_store/test-payloads/started.json)
curl -s -w '%{http_code}\n' localhost:8082/v1/stores/app-store/notifications \
  -H 'content-type: application/json' -d "{\"signedPayload\":\"$SIGNED\"}"              # 200
psql -h /tmp -U windmill_subscriptions windmill_subscriptions \
  -c 'select environment, outcome from inbox' -c 'select seq, type from events order by seq'
```

The inbox holds the notification `applied`, and the events are `started`, `bound` and `period_recorded`. The feed serves them
to the bearer on the internal port, and the public port has no such door:

```sh
curl -s "localhost:8083/internal/v1/feed?after=0&limit=500" -H "authorization: Bearer $TOKEN"
curl -s -o /dev/null -w '%{http_code}\n' "localhost:8082/internal/v1/feed?after=0&limit=500"   # 404
```

The same `SIGNED` posted again answers `200` and adds nothing. A service started without the test root answers it
`400 {"error":"refused"}` and keeps nothing ([ARCHITECTURE.md](ARCHITECTURE.md#the-app-store-notification-door)).

### A claim and a refresh

Both take the subscription's state from Apple's server API, so they need an In-App Purchase key and an Apple to call; without
the key they answer `503 {"code":"store_api_unavailable"}`. Here a folder plays Apple: it holds the status Apple would
answer, signed under the test chain. Sign the status first, so the notification posted after it is the newer statement. In a
third terminal:

```sh
APPLE=$(mktemp -d) && mkdir -p "$APPLE/inApps/v1/subscriptions"
jq 'del(.statusResponse.data[0].lastTransactions[0][].appAccountToken?)' \
  tests/fixtures/app_store/test-payloads/subscription-status.json \
  | cargo run -q -p app_store_test_signer > "$APPLE/inApps/v1/subscriptions/2000000000000001"
python3 -m http.server 8084 --bind 127.0.0.1 --directory "$APPLE"
```

Drop the database and create it again, and start the service as above with these beside the other variables. That Apple
checks no token, so any P-256 key does:

```sh
SUBSCRIPTIONS_APP_STORE_API_ISSUER_ID=local SUBSCRIPTIONS_APP_STORE_API_KEY_ID=local \
  SUBSCRIPTIONS_APP_STORE_API_PRIVATE_KEY="$(openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256)" \
  SUBSCRIPTIONS_APP_STORE_API_TEST_URL=http://127.0.0.1:8084
```

Post the purchase without the account it names, then claim it for one:

```sh
SIGNED=$(jq 'del(.notification.data[].appAccountToken?)' tests/fixtures/app_store/test-payloads/started.json \
  | cargo run -q -p app_store_test_signer)
curl -s localhost:8082/v1/stores/app-store/notifications -H 'content-type: application/json' \
  -d "{\"signedPayload\":\"$SIGNED\"}"
TRANSACTION=$(jq 'del(.transaction.appAccountToken)' tests/fixtures/app_store/test-payloads/purchase-transaction.json \
  | cargo run -q -p app_store_test_signer)
ACCOUNT=$(uuidgen | tr A-Z a-z)
curl -s localhost:8083/internal/v1/app-store/claims -H "authorization: Bearer $TOKEN" \
  -H 'content-type: application/json' -d "{\"accountId\":\"$ACCOUNT\",\"signedTransaction\":\"$TRANSACTION\"}"
```

It answers `{"seq":4,"entitlement":…}`: the feed holds `started` and `period_recorded` under no account, then `bound` and
`period_recorded` under `ACCOUNT`. The same claim again answers the same `seq`; another account's answers
`409 {"code":"bound_to_another_account"}`. The account is also owed to Apple in `store_hints`, and stays owed here: this
Apple answers its `PUT` with `501`, and each try logs `store.hint` `write_failed`. A refresh pulls the status again,
`SUBSCRIPTION_ID` being the feed's `subscriptionId`:

```sh
curl -s -X POST "localhost:8083/internal/v1/subscriptions/$SUBSCRIPTION_ID/refresh" -H "authorization: Bearer $TOKEN"
```

Each writes one line, `store.claim` or `store.refresh` ([ARCHITECTURE.md](ARCHITECTURE.md#the-claim-and-refresh-doors)).

### A claim through the accounts service

A phone claims at the accounts service, which forwards the transaction for the account signed in and answers from its own
copy of the ledger ([subscriptions.md](../../docs/foundation/subscriptions.md) §5.3). With this service running as above and
the purchase posted but not claimed, start [the accounts service](../accounts/RUNBOOK.md#run-it-on-this-machine) with these
beside its other variables. The AI service need not run, since a sandbox purchase funds nothing there:

```sh
SUBSCRIPTIONS_INTERNAL_URL=http://127.0.0.1:8083 SUBSCRIPTIONS_INTERNAL_TOKEN="$TOKEN" \
  AI_INTERNAL_URL=http://127.0.0.1:8085 AI_FUNDING_SECRET="$(openssl rand -hex 32)"
```

Sign in there as that runbook does, and claim the same `TRANSACTION`:

```sh
curl -s localhost:8088/v1/subscription/app-store/claims -H "authorization: Bearer $SESSION" \
  -H 'content-type: application/json' -d "{\"signedTransaction\":\"$TRANSACTION\"}"
curl -s localhost:8088/v1/subscription -H "authorization: Bearer $SESSION"
```

Both answer `200` with `windmillOne` true, in `sandbox`; the claim answers `202` where the copy did not reach it within 5 s.

### An erasure

The accounts service tells this one of each account it erases ([subscriptions.md](../../docs/foundation/subscriptions.md)
§6.4). The door answers `204` the first time and every time after:

```sh
curl -s -o /dev/null -w '%{http_code}\n' -X DELETE "localhost:8083/internal/v1/accounts/$ACCOUNT" \
  -H "authorization: Bearer $TOKEN"                                                                   # 204
psql -h /tmp -U windmill_subscriptions windmill_subscriptions \
  -c 'select account_id is null as unbound from subscriptions' -c 'select left_with_no_one from periods'
```

The feed ends with `unbound` under the account, and the periods it paid for stay with no one. Each call writes one
`account.unbind` line. While this service is down the accounts service keeps the word in its table
`owed_subscription_unbinds` and tries again.
