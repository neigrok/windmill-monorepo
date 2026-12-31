import json
import pathlib
import re
import sys

ROOT = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else pathlib.Path(__file__).resolve().parent

DAY = 86_400_000
RENEWAL_SLACK = {"production": DAY, "sandbox": 0}
ENVIRONMENTS = ("production", "sandbox")
STATES = {"active", "grace", "on_hold", "paused", "expired", "revoked"}
ENDED = {"expired", "revoked"}
NO_NEXT_CHARGE = {"grace", "on_hold", "paused", "expired", "revoked"}
STORES = {"app_store", "play_store", "paddle"}
END_REASONS = {"cancelled", "billing", "price_change_declined", "product_unavailable", "replaced", "refunded",
               "chargeback", "sharing_removed", "unknown"}
OFFER_KINDS = {None, "free_trial", "introductory", "promotional", "offer_code", "win_back"}
PERIOD_EVENTS = {"period_recorded", "period_refunded", "period_refund_reversed"}
LIFECYCLE_EVENTS = {"started", "renewed", "renewal_turned_off", "renewal_turned_on", "payment_failed",
                    "payment_recovered", "pause_scheduled", "paused", "resumed", "plan_change_scheduled",
                    "plan_changed", "period_extended", "expired", "revoked", "revocation_reversed", "updated",
                    "bound", "unbound"}
# Each door's refusals, by status: the codes a reader must handle. Every 503 means the same to a reader, try again later;
# its code tells an operator why.
UNAVAILABLE = {"unavailable", "store_unavailable", "store_api_unavailable"}
REFUSALS = {
    "app-store-claim.json": {400: {"invalid_transaction"}, 409: {"bound_to_another_account"},
                             503: {"subscriptions_unavailable"}},
    "internal-app-store-claim.json": {400: {"invalid_transaction"}, 409: {"bound_to_another_account", "account_erased"},
                                      503: UNAVAILABLE},
    "internal-play-store-claim.json": {400: {"invalid_transaction"},
                                       409: {"purchase_pending", "bound_to_another_account", "account_erased"},
                                       503: UNAVAILABLE},
    "internal-subscription-refresh.json": {404: {"unknown_subscription"}, 503: UNAVAILABLE},
    "internal-account-erasure.json": {400: {"invalid_account_id"}, 503: {"unavailable"}},
}
MANAGE_URL = {"app_store": "https://apps.apple.com/account/subscriptions"}
OFFER = {"aiAllowance": {"amount": "7.00", "currency": "USD"}}

SUBSCRIPTION_FIELDS = ["subscriptionId", "store", "state", "startedAt", "currentPeriod", "accessUntil", "autoRenew",
                       "nextChargeAt", "nextCharge", "nextProductId", "cancelRequestedAt", "paymentFailedAt",
                       "graceEndsAt", "pauseScheduledFor", "pausedAt", "resumesAt", "offerKind", "offerEndsAt",
                       "endedAt", "endReason"]
ENTITLEMENT_FIELDS = ["plan", "accessUntil", "governing", "others"]
ENTITLEMENT_RESPONSE_FIELDS = ["accountId", "production", "sandbox"]
SUBSCRIPTION_RESPONSE_FIELDS = ["windmillOne", "environment", "allowlisted", "plan", "accessUntil", "governing", "others",
                                "manage", "purchasable", "offer"]
PAGE_FIELDS = ["epoch", "entries", "latestSeq"]
ENTRY_FIELDS = ["seq", "type", "occurredAt", "recordedAt", "subscriptionId", "accountId", "store", "environment",
                "offerKind", "period", "entitlement"]
PERIOD_FIELDS = ["id", "start", "end", "price", "offerKind", "refundedAt"]
ACCOUNT_FIELDS = ["entitlement", "subscriptions"]
BOUND_FIELDS = SUBSCRIPTION_FIELDS + ["environment", "boundAt", "boundBy", "periods", "events"]
ACCOUNT_EVENT_FIELDS = ["seq", "type", "occurredAt", "recordedAt", "accountId", "period"]

UUID = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$")
# ISO 4217 minor units where they are not two; an amount carries exactly its currency's.
MINOR_UNITS = {**dict.fromkeys(["BIF", "CLP", "DJF", "GNF", "ISK", "JPY", "KMF", "KRW", "PYG", "RWF", "UGX", "UYI",
                                "VND", "VUV", "XAF", "XOF", "XPF"], 0),
               **dict.fromkeys(["BHD", "IQD", "JOD", "KWD", "LYD", "OMR", "TND"], 3),
               **dict.fromkeys(["CLF", "UYW"], 4)}
JWS = re.compile(r"^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$")

FILES = ["entitlement.json", "subscription.json", "feed.json", "app-store-claim.json", "internal-app-store-claim.json",
         "internal-play-store-claim.json", "internal-subscription-refresh.json", "internal-account-erasure.json",
         "account.json"]
loaded = {name: json.loads((ROOT / name).read_text()) for name in FILES}
passed, failed = [], []


def check(holds, claim):
    (passed if holds else failed).append(claim)


def named(file):
    return {example["name"]: example for example in loaded[file]["examples"]}


def amount_pattern(currency):
    minor_units = MINOR_UNITS.get(currency, 2)
    return r"^\d+$" if minor_units == 0 else rf"^\d+\.\d{{{minor_units}}}$"


def check_money(money, where):
    check(set(money) == {"amount", "currency"} and re.match(r"^[A-Z]{3}$", money["currency"])
          and re.match(amount_pattern(money["currency"]), money["amount"]),
          f"{where}: a decimal string amount in its ISO 4217 currency's minor units")


def access_until(subscription, environment):
    if subscription["state"] == "grace":
        return subscription["graceEndsAt"]
    if subscription["state"] == "active":
        end = subscription["currentPeriod"]["end"]
        return end + (RENEWAL_SLACK[environment] if subscription["autoRenew"] else 0)
    return None


def check_subscription(s, environment, where):
    check(list(s) == SUBSCRIPTION_FIELDS, f"{where}: the §5.2 field list, in order ({list(s)})")
    check(s["state"] in STATES and s["store"] in STORES, f"{where}: state and store are §3 values")
    check(set(s["currentPeriod"]) == {"start", "end"} and s["currentPeriod"]["start"] < s["currentPeriod"]["end"],
          f"{where}: currentPeriod is {{start, end}} with start before end")
    check(s["startedAt"] <= s["currentPeriod"]["start"], f"{where}: startedAt is not after the period in force")
    check(s["accessUntil"] == access_until(s, environment), f"{where}: accessUntil is INV-2 in {environment}")
    if not s["autoRenew"] or s["state"] in NO_NEXT_CHARGE:
        check(s["nextChargeAt"] is None and s["nextCharge"] is None, f"{where}: no next charge (§3.1)")
    else:
        check(s["nextChargeAt"] == s["currentPeriod"]["end"], f"{where}: the next charge falls at the period's end")
        check_money(s["nextCharge"], f"{where}.nextCharge")
    check((s["endedAt"] is not None) == (s["state"] in ENDED), f"{where}: endedAt set exactly when it ended")
    check((s["endReason"] is not None) == (s["state"] in ENDED), f"{where}: endReason set exactly when it ended")
    check(s["endReason"] is None or s["endReason"] in END_REASONS, f"{where}: endReason is a §3.1 value")
    check(s["offerKind"] in OFFER_KINDS, f"{where}: offerKind is a §3.1 value")
    if s["cancelRequestedAt"] is not None:
        check(not s["autoRenew"], f"{where}: a cancellation turns renewal off")
    if s["state"] in {"grace", "on_hold"}:
        check(s["paymentFailedAt"] is not None, f"{where}: payment trouble says when the charge failed")
    if s["state"] == "grace":
        check(s["graceEndsAt"] is not None and s["graceEndsAt"] - s["paymentFailedAt"] == 16 * DAY,
              f"{where}: grace lasts 16 days (R-7)")


def check_entitlement(e, environment, where):
    check(list(e) == ENTITLEMENT_FIELDS, f"{where}: an Entitlement is {{plan, accessUntil, governing, others}}")
    governing = e["governing"]
    if governing is None:
        check(e["plan"] is None and e["accessUntil"] is None and e["others"] == [],
              f"{where}: no subscription, no access")
        return
    check_subscription(governing, environment, f"{where}.governing")
    for i, other in enumerate(e["others"]):
        check_subscription(other, environment, f"{where}.others[{i}]")
        check(other["state"] not in ENDED, f"{where}.others[{i}]: not expired or revoked")
        if other["accessUntil"] is not None:
            check(governing["accessUntil"] is not None and (governing["accessUntil"] > other["accessUntil"] or (
                governing["accessUntil"] == other["accessUntil"]
                and governing["subscriptionId"] < other["subscriptionId"])),
                f"{where}: governing grants access longest, ties to the smaller id (§5.2)")
        if governing["accessUntil"] is None:
            told = lambda s: max(at for at in (s["startedAt"], s["paymentFailedAt"], s["pausedAt"], s["endedAt"])
                                 if at is not None)
            check(told(governing) > told(other) or (
                told(governing) == told(other) and governing["subscriptionId"] < other["subscriptionId"]),
                f"{where}: with no access, governing last started, failed a payment, paused or ended, ties to the "
                f"smaller id (§5.2)")
    ids = [other["subscriptionId"] for other in e["others"]]
    check(ids == sorted(ids) and governing["subscriptionId"] not in ids,
          f"{where}: others ordered by subscriptionId, governing not among them")
    check(e["accessUntil"] == governing["accessUntil"], f"{where}: accessUntil is the governing subscription's")
    check(e["plan"] == ("windmill_one" if e["accessUntil"] is not None else None),
          f"{where}: plan is windmill_one exactly while accessUntil is set")


def check_entitlement_response(e, where):
    check(list(e) == ENTITLEMENT_RESPONSE_FIELDS, f"{where}: EntitlementResponse is {{accountId, production, sandbox}}")
    for environment in ENVIRONMENTS:
        check_entitlement(e[environment], environment, f"{where}.{environment}")


def check_subscription_response(r, where):
    check(list(r) == SUBSCRIPTION_RESPONSE_FIELDS, f"{where}: SubscriptionResponse fields, in order")
    check(isinstance(r["windmillOne"], bool), f"{where}: windmillOne is a boolean")
    check(r["environment"] in ENVIRONMENTS, f"{where}: environment names the Entitlement shown")
    check(r["allowlisted"] is True, f"{where}: allowlisted is always true, kept for builds that still read it (§5.3)")
    check_entitlement({field: r[field] for field in ENTITLEMENT_FIELDS}, r["environment"], where)
    governing = r["governing"]
    check(r["manage"] == (None if governing is None else {"store": governing["store"],
                                                          "url": MANAGE_URL[governing["store"]]}),
          f"{where}: manage is the governing subscription's store")
    holds_live = (governing is not None and governing["state"] not in ENDED) or bool(r["others"])
    if r["windmillOne"] or holds_live:
        check(r["purchasable"] == [], f"{where}: nothing to buy with Windmill One or a live subscription (INV-12)")
    check(set(r["purchasable"]) <= STORES, f"{where}: purchasable names stores")
    check(r["offer"] == (OFFER if r["purchasable"] else None),
          f"{where}: offer is One's AI allowance exactly when there is something to buy (§5.3)")
    if r["environment"] == "sandbox":
        check(r["accessUntil"] is not None and r["windmillOne"],
              f"{where}: a sandbox Entitlement is shown only to an account it grants (§5.3)")


# entitlement.json
entitlements = named("entitlement.json")
for name, example in entitlements.items():
    check_entitlement_response(example["body"], f"entitlement/{name}")
check(entitlements["sandbox_active"]["body"]["production"]["governing"] is None
      and entitlements["sandbox_active"]["body"]["sandbox"]["accessUntil"] is not None,
      "entitlement/sandbox_active: sandbox access lives in the sandbox Entitlement alone (§5.2)")
check(len(entitlements["charged_twice"]["body"]["production"]["others"]) == 1,
      "entitlement/charged_twice: the second subscription is in others")

# subscription.json
responses = named("subscription.json")
for name, example in responses.items():
    check_subscription_response(example["body"], f"subscription/{name}")
# Each example as Entitlements::hasWindmillOne answers it at the instant it was read (§6.1), and what it may buy then
expected = {
    "active": (True, []), "cancelled_access_continues": (True, []), "grace": (True, []), "on_hold": (False, []),
    "expired_line_open": (False, ["app_store"]), "revoked_line_open": (False, ["app_store"]),
    "never_subscribed_line_open": (False, ["app_store"]), "never_subscribed_line_closed": (False, []),
    "owner_line_open": (True, []), "charged_twice": (True, []), "sandbox_active_production_expired": (True, [])}
check(sorted(responses) == sorted(expected), "subscription: every example this file expects, no other")
for name, (windmill_one, purchasable) in expected.items():
    if name in responses:
        body = responses[name]["body"]
        check(body["windmillOne"] == windmill_one and body["purchasable"] == purchasable,
              f"subscription/{name}: windmillOne {windmill_one}, purchasable {purchasable}")
check(responses["revoked_line_open"]["body"]["governing"]["state"] == "revoked", "subscription/revoked_line_open: revoked")
check(responses["charged_twice"]["body"]["others"] != [], "subscription/charged_twice: others is not empty")
check(responses["sandbox_active_production_expired"]["body"]["environment"] == "sandbox",
      "subscription/sandbox_active_production_expired: sandbox entitles any account and is shown (§6.2)")
check(responses["owner_line_open"]["body"]["plan"] is None and responses["owner_line_open"]["body"]["governing"] is None,
      "subscription/owner_line_open: an owner holds Windmill One with no plan, so nothing is offered on an open line")

# feed.json: each page alone
feed = named("feed.json")
chain_epoch = feed["from_zero"]["body"]["epoch"]
chained = []
for name, example in feed.items():
    page, request, where = example["body"], example["request"], f"feed/{name}"
    check(list(page) == PAGE_FIELDS, f"{where}: a page is {{epoch, entries, latestSeq}}")
    check(bool(UUID.match(page.get("epoch", ""))), f"{where}: epoch is a UUID")
    check(1 <= request["limit"] <= 500, f"{where}: limit is 1 to 500")
    seqs = [entry["seq"] for entry in page["entries"]]
    check(all(seq > request["after"] for seq in seqs), f"{where}: every seq is after the cursor")
    check(seqs == sorted(set(seqs)) and len(seqs) <= request["limit"], f"{where}: seq increases, within limit")
    check(all(seq <= page["latestSeq"] for seq in seqs), f"{where}: latestSeq is at least every seq")
    if page.get("epoch") == chain_epoch:
        chained.append(example)
    for entry in page["entries"]:
        at = f"{where}#{entry['seq']}"
        check(list(entry) == ENTRY_FIELDS, f"{at}: entry fields, in order")
        check(entry["type"] in PERIOD_EVENTS | LIFECYCLE_EVENTS, f"{at}: a §3.4 event")
        check((entry["entitlement"] is None) == (entry["accountId"] is None),
              f"{at}: an entitlement exactly when the event names an account")
        check((entry["period"] is not None) == (entry["type"] in PERIOD_EVENTS), f"{at}: a period exactly on period events")
        check(entry["recordedAt"] >= entry["occurredAt"], f"{at}: recorded no earlier than it occurred")
        check(entry["environment"] in ENVIRONMENTS and entry["store"] in STORES, f"{at}: store and environment")
        if entry["entitlement"]:
            check(entry["entitlement"]["accountId"] == entry["accountId"], f"{at}: the named account's entitlement")
            check_entitlement_response(entry["entitlement"], at)
            holding = [environment for environment in ENVIRONMENTS
                       for s in [entry["entitlement"][environment]["governing"]] + entry["entitlement"][environment]["others"]
                       if s and s["subscriptionId"] == entry["subscriptionId"]]
            check(holding in ([], [entry["environment"]]), f"{at}: the subscription sits in its own environment")
        if entry["period"]:
            p = entry["period"]
            check(list(p) == PERIOD_FIELDS and p["start"] < p["end"], f"{at}: period fields, start before end")
            check_money(p["price"], f"{at}.period.price")
            if entry["type"] == "period_refunded":
                check(p["refundedAt"] is not None and p["refundedAt"] >= p["start"], f"{at}: the refund time is set")
            if entry["type"] == "period_refund_reversed":
                check(p["refundedAt"] is None, f"{at}: a reversed refund clears the refund time (INV-7)")
    together = {}
    for entry in page["entries"]:
        together.setdefault((entry["recordedAt"], entry["accountId"]), set()).add(
            json.dumps(entry["entitlement"], sort_keys=True))
    for (recordedAt, _), carried in together.items():
        check(len(carried) == 1, f"{where}: entries recorded together at {recordedAt} carry one entitlement")

# feed.json: the pages of one epoch read as one ledger
for before, after in zip(chained, chained[1:]):
    last = before["body"]["entries"][-1]["seq"] if before["body"]["entries"] else before["request"]["after"]
    check(after["request"]["after"] == last, f"feed/{after['name']} continues where {before['name']} ends")
entries = [entry for example in chained for entry in example["body"]["entries"]]
seqs = [entry["seq"] for entry in entries]
check(seqs[0] == 1 and all(example["body"]["latestSeq"] == seqs[-1] for example in chained),
      "feed: the chained pages hold the whole ledger")
check(any(b - a > 1 for a, b in zip(seqs, seqs[1:])), "feed: seq skips a number (INV-8)")
check(any(a["body"]["entries"] and b["body"]["entries"]
          and a["body"]["entries"][-1]["recordedAt"] == b["body"]["entries"][0]["recordedAt"]
          for a, b in zip(chained, chained[1:])), "feed: a page ends inside one transaction's entries (§5.2)")
restored = feed["ledger_restored"]
check(restored["body"]["epoch"] != chain_epoch and restored["body"]["latestSeq"] < restored["request"]["after"],
      "feed/ledger_restored: a new epoch, latestSeq below the cursor (§6.1)")
types = [entry["type"] for entry in entries]
for event in ["started", "bound", "period_recorded", "renewed", "payment_failed", "updated", "payment_recovered",
              "period_refunded", "period_refund_reversed", "renewal_turned_off", "expired", "revoked", "unbound"]:
    check(event in types, f"feed: carries {event}")
check(any(entry["environment"] == "sandbox" for entry in entries), "feed: carries sandbox entries")
check(any(entry["type"] == "period_refunded"
          and not any(other["type"] == "revoked" and other["recordedAt"] == entry["recordedAt"] for other in entries)
          for entry in entries), "feed: a refund of an earlier period revokes nothing (§3.5)")
trouble = types[types.index("payment_failed"):]
check("updated" in trouble and "payment_recovered" in trouble[trouble.index("updated"):],
      "feed: payment_failed, then updated, then payment_recovered (INV-14)")
recorded = {}
for entry in entries:
    if entry["type"] == "period_recorded":
        recorded.setdefault(entry["period"]["id"], []).append(entry)
check(any(len(es) > 1 and es[0]["accountId"] is None and es[1]["accountId"] is not None for es in recorded.values()),
      "feed: a period recorded unbound is recorded again under the account that claims it (INV-13)")
for periodId, es in recorded.items():
    accounts = [entry["accountId"] for entry in es]
    check(len(accounts) == len(set(accounts)), f"feed: period {periodId} recorded once per account (INV-13)")
lineage = {}
for entry in entries:
    periods = lineage.setdefault(entry["subscriptionId"], [])
    if entry["type"] == "period_recorded" and entry["period"]["id"] not in [p["id"] for p in periods]:
        periods.append(entry["period"])
for subscriptionId, periods in lineage.items():
    for a, b in zip(periods, periods[1:]):
        check(a["end"] <= b["start"], f"feed: the periods of {subscriptionId} never overlap (D-4)")
# A transaction that changes autoRenew, as its entitlement shows the subscription, records renewal_turned_off or
# renewal_turned_on whatever else it records, a revocation included (§3.4)
renewing = {}
transactions = {}
for entry in entries:
    transactions.setdefault((entry["recordedAt"], entry["subscriptionId"]), []).append(entry)
for (recordedAt, subscriptionId), told in transactions.items():
    after = told[-1]["entitlement"]
    shown = [s for environment in ENVIRONMENTS if after
             for s in [after[environment]["governing"]] + after[environment]["others"]
             if s and s["subscriptionId"] == subscriptionId]
    if not shown:
        continue
    before, now = renewing.get(subscriptionId), shown[0]["autoRenew"]
    if before is not None and before != now:
        word = "renewal_turned_on" if now else "renewal_turned_off"
        check(word in [entry["type"] for entry in told],
              f"feed#{told[0]['seq']}: a transaction that turns renewal {'on' if now else 'off'} records {word} (§3.4)")
    renewing[subscriptionId] = now
for i, entry in enumerate(entries):
    if entry["type"] == "renewed":
        new = next(e for e in entries[i:] if e["type"] == "period_recorded")
        last = [e["period"] for e in entries[:i] if e["type"] == "period_recorded"
                and e["subscriptionId"] == entry["subscriptionId"]][-1]
        check(new["period"]["start"] == last["end"], f"feed#{entry['seq']}: a renewal starts where the last period ends (D-4)")
for name, seq in [("active", 3), ("revoked", 16), ("sandbox_active", 13), ("grace", 19), ("on_hold", 20),
                  ("cancelled_access_continues", 25), ("expired", 26), ("never_subscribed", 27)]:
    check(entitlements[name]["body"] == next(e["entitlement"] for e in entries if e["seq"] == seq),
          f"entitlement/{name}: the entitlement the feed carries at seq {seq} (README)")

# account.json: each read is the ledger's account as the feed tells it
accounts = named("account.json")
check(sorted(accounts) == ["claimed_then_refunded", "expired", "holds_nothing", "sandbox"],
      "account: every example the README promises, no other")
recorded_at_seq = {entry["seq"]: entry for entry in entries}
for name, example in accounts.items():
    read, accountId, where = example["body"], example["request"]["accountId"], f"account/{name}"
    check(list(read) == ACCOUNT_FIELDS, f"{where}: an account read is {{entitlement, subscriptions}}")
    check_entitlement_response(read["entitlement"], f"{where}.entitlement")
    check(read["entitlement"]["accountId"] == accountId, f"{where}: the entitlement of the account the request names")
    ids = [s["subscriptionId"] for s in read["subscriptions"]]
    check(ids == sorted(set(ids)), f"{where}: subscriptions ordered by subscriptionId")
    told_under_it = []
    for s in read["subscriptions"]:
        at, status = f"{where}/{s['subscriptionId']}", {field: s[field] for field in SUBSCRIPTION_FIELDS}
        check(list(s) == BOUND_FIELDS, f"{at}: the entitlement's fields of it, then environment, boundAt, boundBy, "
                                       f"periods and events, in order")
        check(s["environment"] in ENVIRONMENTS and s["boundBy"] in ("purchase", "claim"),
              f"{at}: an environment, bound by purchase or claim (D-7)")
        check_subscription(status, s["environment"], at)
        block = read["entitlement"][s["environment"]]
        check(status in [block["governing"]] + block["others"] or status["state"] in ENDED,
              f"{at}: the entitlement shows it as listed, unless it ended and does not govern (§5.2)")
        seqs = [event["seq"] for event in s["events"]]
        check(seqs and seqs == [entry["seq"] for entry in entries
                                if entry["subscriptionId"] == s["subscriptionId"] and entry["seq"] <= seqs[-1]],
              f"{at}: every event of it up to its newest, in seq order")
        for event in s["events"]:
            entry = recorded_at_seq.get(event["seq"])
            check(list(event) == ACCOUNT_EVENT_FIELDS and entry is not None
                  and entry["subscriptionId"] == s["subscriptionId"]
                  and event == {field: entry[field] for field in ACCOUNT_EVENT_FIELDS},
                  f"{at}#{event['seq']}: the event the feed carries at its seq")
        newest = {event["period"]["id"]: event["period"] for event in s["events"] if event["period"]}
        check(s["periods"] == sorted(newest.values(), key=lambda p: p["start"]),
              f"{at}: each period as its newest event states it, by start")
        check(any(event["type"] == "bound" and event["accountId"] == accountId and event["occurredAt"] == s["boundAt"]
                  for event in s["events"]), f"{at}: bound to the account at boundAt (§3.4)")
        told_under_it += [event for event in s["events"] if event["accountId"] == accountId]
    for environment in ENVIRONMENTS:
        block = read["entitlement"][environment]
        check(all(shown["subscriptionId"] in ids for shown in [block["governing"]] + block["others"] if shown),
              f"{where}.{environment}: the entitlement folds over the subscriptions listed")
    newest_seq = max((event["seq"] for event in told_under_it), default=None)
    carried = [entry["entitlement"] for entry in entries if entry["accountId"] == accountId]
    check(read["entitlement"] == (recorded_at_seq[newest_seq]["entitlement"] if newest_seq else carried[-1]),
          f"{where}: the entitlement the feed carries after the account's newest event")

# the claim, refresh and erasure doors: each refusal is {code}, a code of its status, and every code has its example
for file, refusals in REFUSALS.items():
    refused = [example for example in loaded[file]["examples"] if example["status"] >= 400]
    for example in refused:
        codes = refusals.get(example["status"], set())
        check(list(example["body"]) == ["code"] and example["body"]["code"] in codes,
              f"{file.removesuffix('.json')}/{example['name']}: a {example['status']} code ({example['body']})")
    check(sorted((example["status"], example["body"]["code"]) for example in refused)
          == sorted((status, code) for status, codes in refusals.items() for code in codes),
          f"{file.removesuffix('.json')}: one example of every refusal")

public_claim, internal_claim = loaded["app-store-claim.json"], loaded["internal-app-store-claim.json"]
check(list(public_claim["request"]) == ["signedTransaction"], "app-store-claim: AppStoreClaimRequest is {signedTransaction}")
check([(x["name"], x["status"]) for x in public_claim["examples"] if x["status"] < 400]
      == [("bound_to_caller", 200), ("already_bound_to_caller", 200), ("recorded_copy_behind", 202)],
      "app-store-claim: bound, bound already, and recorded with the copy behind (202)")
for example in public_claim["examples"]:
    if example["status"] < 400:
        check_subscription_response(example["body"], f"app-store-claim/{example['name']}")
check(list(internal_claim["request"]) == ["accountId", "signedTransaction"],
      "internal-app-store-claim: the request is {accountId, signedTransaction}")
check([x["status"] for x in internal_claim["examples"]].count(200) == 2,
      "internal-app-store-claim: bound, and bound already")
for example in internal_claim["examples"]:
    where = f"internal-app-store-claim/{example['name']}"
    if example["status"] != 200:
        continue
    answer = example["body"]
    check(list(answer) == ["seq", "entitlement"], f"{where}: 200 is {{seq, entitlement}}")
    check_entitlement_response(answer["entitlement"], where)
    check(answer["entitlement"]["accountId"] == internal_claim["request"]["accountId"], f"{where}: the caller's entitlement")
    claimed = next((e for e in entries if e["seq"] == answer["seq"]), None)
    check(claimed is not None and claimed["entitlement"] == answer["entitlement"]
          and not any(e["seq"] > claimed["seq"] and e["recordedAt"] == claimed["recordedAt"] for e in entries),
          f"{where}: seq is the claim's last event, whose entitlement it answers (§5.2)")
play_claim = loaded["internal-play-store-claim.json"]
check(list(play_claim["request"]) == ["accountId", "purchaseToken"],
      "internal-play-store-claim: the request is {accountId, purchaseToken}")
check([x["name"] for x in play_claim["examples"] if x["status"] == 200] == ["bound_to_caller", "already_bound_to_caller"],
      "internal-play-store-claim: bound, and bound already")
for example in play_claim["examples"]:
    if example["status"] != 200:
        continue
    where, answer = f"internal-play-store-claim/{example['name']}", example["body"]
    check(list(answer) == ["seq", "entitlement"], f"{where}: 200 is {{seq, entitlement}}")
    check_entitlement_response(answer["entitlement"], where)
    check(answer["entitlement"]["accountId"] == play_claim["request"]["accountId"]
          and answer["entitlement"]["production"]["governing"]["store"] == "play_store",
          f"{where}: the caller's entitlement, by the plan claimed")
refresh = loaded["internal-subscription-refresh.json"]
check(list(refresh["request"]) == ["subscriptionId"], "internal-subscription-refresh: the path names {subscriptionId}")
for example in refresh["examples"]:
    if example["status"] != 200:
        continue
    newest = max((e["seq"] for e in entries if e["subscriptionId"] == refresh["request"]["subscriptionId"]), default=None)
    check(list(example["body"]) == ["seq"] and example["body"]["seq"] == newest,
          f"internal-subscription-refresh/{example['name']}: 200 is {{seq}}, the subscription's newest event (§5.2)")
erasure = loaded["internal-account-erasure.json"]
check(list(erasure["request"]) == ["accountId"], "internal-account-erasure: the path names {accountId}")
check([(x["status"], x["body"]) for x in erasure["examples"] if x["status"] < 400] == [(204, None), (204, None)],
      "internal-account-erasure: erased, and erased already, answer the same 204 with no body (§6.4)")
unbound = [entry for entry in entries if entry["type"] == "unbound" and entry["accountId"] == erasure["request"]["accountId"]]
check(len(unbound) == 1 and unbound[0]["seq"] == max(entry["seq"] for entry in entries)
      and unbound[0]["entitlement"] == {"accountId": erasure["request"]["accountId"], **{
          environment: {"plan": None, "accessUntil": None, "governing": None, "others": []} for environment in ENVIRONMENTS}},
      "internal-account-erasure: the feed's last entry unbinds the erased account, whose entitlement holds nothing")
check(named("app-store-claim.json")["bound_to_caller"]["body"]["governing"]
      == named("internal-app-store-claim.json")["bound_to_caller"]["body"]["entitlement"]["production"]["governing"],
      "app-store-claim/bound_to_caller answers the copy the internal answer leads to (§5.3)")
recorded = named("app-store-claim.json")["recorded_copy_behind"]["body"]
check(recorded["purchasable"] == [] and recorded["offer"] is None,
      "app-store-claim/recorded_copy_behind offers nothing beside the recorded claim (INV-12)")
check({**recorded, "purchasable": None, "offer": None}
      == {**named("subscription.json")["never_subscribed_line_open"]["body"], "purchasable": None, "offer": None},
      "app-store-claim/recorded_copy_behind shows the copy as it stood before the claim, which held nothing (§5.3)")


# Privacy: ids are UUIDs; no email, signed payload or store transaction id; instants are epoch milliseconds
def walk(value, where):
    if isinstance(value, dict):
        for key, inner in value.items():
            if (key.lower().endswith("id") or key == "epoch") and isinstance(inner, str):
                check(bool(UUID.match(inner)), f"{where}.{key}: a UUID ({inner})")
            walk(inner, f"{where}.{key}")
    elif isinstance(value, list):
        for i, inner in enumerate(value):
            walk(inner, f"{where}[{i}]")
    elif isinstance(value, str):
        check("@" not in value, f"{where}: no email")
        check(not JWS.match(value), f"{where}: no signed payload")
        check(not re.match(r"^\d{12,}$", value), f"{where}: no numeric store id")
    elif isinstance(value, int) and not isinstance(value, bool) and value > 10**12:
        check(value < 10**13, f"{where}: epoch milliseconds")


for name in FILES:
    walk(loaded[name], name)

print(f"{len(passed)} checks passed, {len(failed)} failed")
for claim in failed:
    print("FAIL", claim)
sys.exit(1 if failed else 0)
