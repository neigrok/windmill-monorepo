#pragma once

#include "platform/ports/Clock.h"
#include "platform/subscriptions/EntitlementCopy.h"
#include "platform/subscriptions/PeriodGrants.h"

#include <functional>

namespace wm::subscriptions {

// The grant each paid production period owes the AI service (ai-service.md I-7), recorded from the feed in the page that
// reads its statements (subscriptions.md §6.1): a period cannot pass the cursor unrecorded, and the page waits on nothing
// the service does (INV-15). Each statement of a recorded period restates its grant in turn, so a page, or a rebuild's
// one page holding the whole ledger, leaves it at the period's last. `owed` runs once a page that left a grant owed
// commits: it asks the sweep for a pass.
//
// One `subscription.grant.owe` line per statement it records, under a request of its own: `ok` for a grant recorded or
// one that now wants something else, `unchanged` for one that wants what it did, `no_account` for a period of an account
// the backend no longer holds, which records nothing, and `conflict` for a recording under another account than its
// grant's, which records nothing and files a warning. A failure completes the line `failed` and fails the page, which
// reports it under `subscription.follow` as it rolls back.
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
