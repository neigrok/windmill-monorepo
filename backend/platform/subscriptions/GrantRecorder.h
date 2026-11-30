#pragma once

#include "platform/ports/Clock.h"
#include "platform/subscriptions/EntitlementCopy.h"
#include "platform/subscriptions/PeriodGrants.h"

#include <functional>

namespace wm::subscriptions {

// Records each paid production period's grant in the page that states it (ai-service.md I-7); `owed` runs once it commits.
class GrantRecorder final : public FeedEntryConsumer {
public:
  GrantRecorder(PeriodGrants& grants, Clock& clock, std::function<void()> owed);

  void consume(PageTxn& page, const FeedEntry& entry) override;

private:
  PeriodGrants& grants_;
  Clock& clock_;
  const std::function<void()> owed_;
};

}
