#pragma once

#include "platform/ai_service/AiGrants.h"
#include "platform/domain/Ids.h"
#include "platform/domain/Owed.h"
#include "platform/subscriptions/EntitlementCopy.h"

#include <cstdint>
#include <functional>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace wm::subscriptions {

// The statement of a period a grant was brought to; one in another epoch always counts as after (subscriptions.md §6.3).
struct PeriodStatement {
  std::string epoch;
  Seq seq = 0;

  bool after(const PeriodStatement& held) const { return epoch != held.epoch || seq > held.seq; }
  bool operator==(const PeriodStatement&) const = default;
};

// What the AI service holds under a grant's reference by its door's last answer: in force, closed, nothing, or refused.
enum class Settled { funded, closed, unchanged, conflict };

std::string_view settledName(Settled settled);
std::optional<Settled> settledFrom(std::string_view name);

// What is known of the AI service for a grant: its last answer, when it came, and the close it was told of.
struct Known {
  Settled answer = Settled::funded;
  std::int64_t atMs = 0;
  std::optional<std::int64_t> closedAtMs;

  bool operator==(const Known&) const = default;
};

// A call of the grants door: Fund, Reopen where a Fund answers that the service funded the grant before, or Close.
enum class GrantStep { fund, reopen, close };

std::string_view stepName(GrantStep step);

struct Restatement;

// The grant one paid production period owes the AI service (ai-service.md I-7, R-16): one row of period_grants.
struct PeriodGrant {
  // A paid production period recorded, or its refund reversed, under an account, where no grant of it is recorded.
  PeriodGrant(const FeedEntry& entry, PeriodStatement statement, std::int64_t nowMs);
  PeriodGrant(std::string periodId, std::optional<UserId> account, std::int64_t startMs, std::int64_t endMs,
              Seq recordedSeq, std::optional<std::int64_t> refundedAtMs, std::optional<std::int64_t> erasedAtMs,
              PeriodStatement statement, std::optional<Owed> owed, std::optional<Known> known);

  // Whether `entry` records a grant where its period has none: a paid period recorded or reversed under an account.
  static bool recordedBy(const FeedEntry& entry);

  // The close the grant wants, the earliest of its end, its refund and its account's erasure; none while it is in force.
  std::optional<std::int64_t> closeAt() const;

  // Whether what is known of the service is what the grant wants; a conflict counts, being asked again only slowly.
  bool holdsWhatItWants() const;

  // An erased account's grant the service no longer holds open: the backend keeps nothing of it.
  bool forgotten() const { return !account && holdsWhatItWants(); }

  // Whether the service's answer is a Close it took, after which the account's other grants of running periods it
  // answered `funded` or `conflict` are owed again at once: it may now fund one from an earlier start, or fund one at all.
  bool owesTheAccountsGrantsAgain() const;

  // What a statement of the period makes of the grant; a grant that comes to want else is owed unless the service holds it.
  Restatement restatedBy(const FeedEntry& entry, PeriodStatement next, std::int64_t nowMs) const;

  // The order a pass delivers in: every close before any fund, then by period start and the statement that recorded it.
  static bool deliveredBefore(const PeriodGrant& first, const PeriodGrant& second);

  // The grant claimed for an attempt: nothing is known of the service until it answers, and it is owed meanwhile.
  PeriodGrant claimed(std::int64_t nowMs) const;

  GrantStep firstStep() const { return closeAt() ? GrantStep::close : GrantStep::fund; }
  static std::optional<GrantStep> stepAfter(GrantStep step, GrantAnswer::Outcome outcome);

  // What the service holds once it answered `outcome` to `step` of this grant; none where the answer says nothing of it.
  std::optional<Known> knownAfter(GrantStep step, GrantAnswer::Outcome outcome, std::int64_t nowMs) const;

  // The grant once an attempt left `known`: owing nothing where it is what it wants, else due, counting a silent attempt.
  PeriodGrant brought(std::optional<Known> known, std::int64_t nowMs, const OwedPace& pace) const;

  bool reportDue(std::int64_t nowMs, const OwedPace& pace) const { return owed && owed->reportDue(nowMs, pace); }

  std::string periodId;
  std::optional<UserId> account;  // none once its account was erased
  std::int64_t startMs = 0;
  std::int64_t endMs = 0;
  Seq recordedSeq = 0;
  std::optional<std::int64_t> refundedAtMs;
  std::optional<std::int64_t> erasedAtMs;
  PeriodStatement statement;
  std::optional<Owed> owed;
  std::optional<Known> known;

  bool operator==(const PeriodGrant&) const = default;
};

// What a statement made of a recorded grant; `grant` is what to write, none leaving the row as it is.
struct Restatement {
  enum class Verdict { restated, unchanged, conflict };

  Verdict verdict = Verdict::unchanged;
  std::optional<PeriodGrant> grant;
};

// period_grants (db/schema.sql): written in the page that reads each statement, and by the sweep in short transactions.
struct PeriodGrants {
  enum class Rewrite { written, held, gone };

  virtual ~PeriodGrants() = default;

  // The period's grant in the page's transaction, held until it commits, its account's users row taken first.
  virtual std::optional<PeriodGrant> find(PageTxn& page, const std::string& periodId) = 0;
  // A grant recorded or restated, in the page's transaction.
  virtual void write(PageTxn& page, const PeriodGrant& grant) = 0;

  // At most `limit` grants owed and due at `nowMs`, in the order a pass delivers them.
  virtual std::vector<PeriodGrant> due(std::int64_t nowMs, int limit) = 0;
  // At most `limit` grants of a running period settled by `settledByMs`: owing nothing, whatever the service answered.
  virtual std::vector<PeriodGrant> settledBefore(std::int64_t settledByMs, std::int64_t nowMs, int limit) = 0;
  // The grant changed and written in one short transaction, held past a brief wait for a page; forgotten() removes it.
  virtual Rewrite rewrite(const std::string& periodId, const std::function<PeriodGrant(const PeriodGrant&)>& change,
                          std::int64_t nowMs) = 0;
  // How many grants have been owed since `sinceMs` or before.
  virtual int owedSince(std::int64_t sinceMs) = 0;
};

}
