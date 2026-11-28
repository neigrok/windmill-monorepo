#pragma once

#include "platform/domain/Ids.h"
#include "platform/domain/Owed.h"
#include "platform/subscriptions/EntitlementCopy.h"

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace wm::subscriptions {

// The statement of a period a grant was brought to: the epoch of the ledger the page was read under and the entry's seq.
// A statement in another epoch always counts as after: across a restored ledger no order holds (subscriptions.md §6.3).
struct PeriodStatement {
  std::string epoch;
  Seq seq = 0;

  bool after(const PeriodStatement& held) const { return epoch != held.epoch || seq > held.seq; }
  bool operator==(const PeriodStatement&) const = default;
};

// What an attempt brought the AI service to for a grant: the grant funded and in force, closed, nothing to close (a
// close of a reference that funded nothing there), or a `conflict`, which leaves the paid period unfunded there.
enum class Settled { funded, closed, unchanged, conflict };

std::string_view settledName(Settled settled);
std::optional<Settled> settledFrom(std::string_view name);

// What the AI service was last brought to for a grant, when, and the refund instant it was told of: none, told in force.
struct Settlement {
  Settled answer = Settled::funded;
  std::int64_t atMs = 0;
  std::optional<std::int64_t> refundedAtMs;

  bool operator==(const Settlement&) const = default;
};

struct Restatement;

// The grant one paid production period owes the AI service (ai-service.md I-7, R-16), one row of period_grants. Its
// reference is the period's id, and its account and stretch are written once. `refundedAtMs` is what the newest statement
// of the period it was brought to wants of it: none, in force; set, closed at the earlier of its end and that instant.
// `owed` is a delivery to the service still due, and `settled` what the service was last brought to.
struct PeriodGrant {
  // A paid production period recorded, or its refund reversed, under an account, where no grant of it is recorded:
  // wanted in force, owed from `nowMs`.
  PeriodGrant(const FeedEntry& entry, PeriodStatement statement, std::int64_t nowMs);
  PeriodGrant(std::string periodId, UserId account, std::int64_t startMs, std::int64_t endMs,
              std::optional<std::int64_t> refundedAtMs, PeriodStatement statement, std::optional<Owed> owed,
              std::optional<Settlement> settled);

  // Whether `entry` records a grant where its period has none: a production period recorded, or its refund reversed,
  // under an account, with a price above zero in any currency and no refund. A free trial is priced at nothing.
  static bool recordedBy(const FeedEntry& entry);

  // The close the grant wants: none while it is wanted in force.
  std::optional<std::int64_t> closeAt() const;

  // What a statement of the period makes of the grant. One no later than the grant's changes nothing. A recording under
  // another account than the grant's is a conflict and changes nothing. A refund closes it at the refund's instant and a
  // reversal reopens it; a recording never reopens or reshapes it. A grant that comes to want something else is owed from
  // `nowMs`, unless it wants again what the service was last brought to.
  Restatement restatedBy(const FeedEntry& entry, PeriodStatement next, std::int64_t nowMs) const;

  // The grant once the service was brought to `answer`, owing nothing.
  PeriodGrant settledAs(Settled answer, std::int64_t nowMs) const;

  // The grant once an attempt at `nowMs` brought the service to nothing: still owed, or owed from then where it was not.
  PeriodGrant afterAttempt(std::int64_t nowMs, const OwedPace& pace) const;

  bool reportDue(std::int64_t nowMs, const OwedPace& pace) const { return owed && owed->reportDue(nowMs, pace); }

  std::string periodId;
  UserId account;
  std::int64_t startMs = 0;
  std::int64_t endMs = 0;
  std::optional<std::int64_t> refundedAtMs;
  PeriodStatement statement;
  std::optional<Owed> owed;
  std::optional<Settlement> settled;

  bool operator==(const PeriodGrant&) const = default;
};

// What a statement made of a recorded grant: `restated` when it wants something else of the service, `unchanged` when it
// wants what it did, `conflict` for a recording under another account. `grant` is what to write; none leaves the row.
struct Restatement {
  enum class Verdict { restated, unchanged, conflict };

  Verdict verdict = Verdict::unchanged;
  std::optional<PeriodGrant> grant;
};

// period_grants (db/schema.sql): written in the page that reads each statement, and read and settled by the sweep, each
// of its calls in a short transaction of its own.
struct PeriodGrants {
  virtual ~PeriodGrants() = default;

  // The period's grant in the page's transaction, held until the page commits: its account's users row is taken first,
  // as an erasure takes it, so the two never deadlock.
  virtual std::optional<PeriodGrant> find(PageTxn& page, const std::string& periodId) = 0;
  // A grant recorded or restated, in the page's transaction.
  virtual void write(PageTxn& page, const PeriodGrant& grant) = 0;

  // At most `limit` grants owed and due at `nowMs`, the earliest period first, and of two that start together the one
  // the feed stated first, as the backend's ledger funds them.
  virtual std::vector<PeriodGrant> due(std::int64_t nowMs, int limit) = 0;
  // At most `limit` grants owing nothing, whose period still runs at `nowMs` and which the service was last brought to
  // `funded` or `closed` at or before `settledByMs`, the earliest period first.
  virtual std::vector<PeriodGrant> settledBefore(std::int64_t settledByMs, std::int64_t nowMs, int limit) = 0;
  // The grant as an attempt left it, owed or settled, written where its row still holds the statement the attempt
  // delivered. False where a page restated it meanwhile, whose row then stands as the page left it.
  virtual bool attempted(const PeriodGrant& grant) = 0;
};

}
