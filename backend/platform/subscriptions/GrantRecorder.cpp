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
  if (!entry.statesAProductionPeriod()) return;
  const char* stage = "read";
  try {
    const PeriodStatement statement{page.target().epoch, entry.seq};
    const std::int64_t now = static_cast<std::int64_t>(clock_.nowMs());
    const std::optional<PeriodGrant> recorded = grants_.find(page, entry.period->id);
    if (!recorded && !PeriodGrant::recordedBy(entry)) return;
    std::string outcome = "no_account";
    bool owes = false;
    if (recorded || page.accountStands(*entry.accountId)) {
      const Restatement restated = recorded ? recorded->restatedBy(entry, statement, now)
                                            : Restatement{Restatement::Verdict::restated, PeriodGrant{entry, statement, now}};
      outcome = restated.verdict == Restatement::Verdict::conflict  ? "conflict"
                : restated.verdict == Restatement::Verdict::restated ? "ok"
                                                                     : "unchanged";
      if (restated.grant) {
        stage = "write";
        grants_.write(page, *restated.grant);
        owes = restated.verdict == Restatement::Verdict::restated && restated.grant->owed;
      }
    }
    page.afterCommit([this, outcome, owes, event = entry.type] {
      try {
        WriteObservation observation{kOperation, "platform", "background", freshWriteRequestId()};
        if (outcome == "conflict")
          reportWriteWarning(kOperation, "platform", "background", "conflict", observation.requestId(), {{"event", event}});
        observation.finish(outcome);
        if (owes && owed_) owed_();
      } catch (...) {
      }
    });
  } catch (...) {
    WriteObservation observation{kOperation, "platform", "background", freshWriteRequestId()};
    observation.code(stage);
    observation.finish("failed");
    throw;
  }
}

}
