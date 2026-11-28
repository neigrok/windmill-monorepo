#pragma once

#include "platform/domain/Ids.h"
#include "platform/domain/Owed.h"

#include <cstdint>
#include <string>
#include <vector>

namespace wm::subscriptions {

// What the service's erasure door answered (subscriptions.md §5.2, §6.4). It is settled only by a 204, which the door
// answers whether it unbound anything or had erased the account already; any other answer, a 404 from a request that
// missed the door included, leaves it owed. `answer` is a bounded word (`204`, `404`, `timeout`, `unreachable`, `503`,
// …), never a body.
struct UnbindAnswer {
  bool settled = false;
  std::string answer;
};

// The subscription service's erasure door, DELETE /internal/v1/accounts/{accountId}: the account recorded as erased and
// everything it holds unbound. It never throws: an answer that is no answer stays owed.
struct AccountUnbinder {
  virtual ~AccountUnbinder() = default;
  virtual UnbindAnswer unbind(const UserId& account) = 0;
};

// One unbind an erasure owes the service (§6.4), keyed by the erased account, owed until the service takes it.
struct OwedUnbind {
  UserId account;
  Owed owed;
};

// The unbinds the backend owes the service (§6.4): each recorded in the transaction that deleted its account's users row,
// whatever deleted it, and kept until the service took it.
struct OwedUnbinds {
  virtual ~OwedUnbinds() = default;
  // At most `limit` unbinds due at `nowMs`, the longest owed first.
  virtual std::vector<OwedUnbind> due(std::int64_t nowMs, int limit) = 0;
  // Still owed, as an attempt left it.
  virtual void keep(const OwedUnbind& owed) = 0;
  // The service took it, and the backend keeps nothing of the account.
  virtual void settle(const UserId& account) = 0;
};

}
