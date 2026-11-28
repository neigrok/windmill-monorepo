#include "platform/subscriptions/GrantRecorder.h"

#include "platform/application/WriteObservation.h"

#include <exception>
#include <utility>

namespace wm::subscriptions {

namespace {
constexpr const char* kOperation = "subscription.grant.owe";
}

GrantRecorder::GrantRecorder(PeriodGrants& grants, Clock& clock, std::function<void()> owed)
    : grants_(grants), clock_(clock), owed_(std::move(owed)) {}

void GrantRecorder::consume(PageTxn& page, const FeedEntry& entry) {
  // A sandbox period funds no grant (§6.2), and an event the contract does not name is skipped after the copy.
  if (!entry.knownType || !entry.period || entry.environment != "production") return;
  const std::string requestId = freshWriteRequestId();
  WriteObservation observation{kOperation, "platform", "background", requestId};
  WriteContext context{observation};
  try {
    const PeriodStatement statement{page.target().epoch, entry.seq};
    const std::int64_t now = static_cast<std::int64_t>(clock_.nowMs());
    const std::optional<PeriodGrant> recorded = grants_.find(page, entry.period->id);
    if (!recorded && !PeriodGrant::recordedBy(entry)) return observation.skip();
    if (!recorded && !page.accountStands(*entry.accountId)) return observation.finish("no_account");
    const Restatement restated = recorded ? recorded->restatedBy(entry, statement, now)
                                          : Restatement{Restatement::Verdict::restated, PeriodGrant{entry, statement, now}};
    if (restated.verdict == Restatement::Verdict::conflict) {
      observation.finish("conflict");
      reportWriteWarning(kOperation, "platform", "background", "conflict", requestId, {{"event", entry.type}});
      return;
    }
    if (restated.grant) {
      grants_.write(page, *restated.grant);
      observation.wrote();
    }
    if (restated.verdict == Restatement::Verdict::unchanged) return observation.finish("unchanged");
    if (restated.grant->owed && owed_) page.afterCommit(owed_);
    observation.finish("ok");
  } catch (...) {
    observation.finish("failed");
    throw;
  }
}

}
