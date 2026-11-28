#pragma once

#include "platform/domain/Ids.h"

#include <cstdint>
#include <string>

namespace wm {

// What the AI service's grants door answered (ai-service.md §5.5, §6.5). The door answers each operation with one of
// four words, `ok`, `replay`, `conflict` or `not_found`; `refused` is its 400, a request it could not take, and
// `unanswered` is every other end: no connection, no answer in time, its 401 or a 5xx, or a body it does not describe.
// `answer` is a bounded word for the log: the door's word, an HTTP status, or `timeout`, `unreachable`, `network`, `tls`
// or `malformed`, never a body.
struct GrantAnswer {
  enum class Outcome { ok, replay, conflict, notFound, refused, unanswered };

  Outcome outcome = Outcome::unanswered;
  std::string answer;
};

// The AI service's grants door under the funding secret: Fund one `one` grant over [startMs, endMs) for the account,
// Close it at the instant, Reopen it. `reference` is the grant's own, a paid period's id. It never throws: an end that is
// no answer is `unanswered`.
struct AiGrantDoor {
  virtual ~AiGrantDoor() = default;
  virtual GrantAnswer fund(const std::string& reference, const UserId& account, std::int64_t startMs,
                           std::int64_t endMs) = 0;
  virtual GrantAnswer close(const std::string& reference, std::int64_t closedAtMs) = 0;
  virtual GrantAnswer reopen(const std::string& reference) = 0;
};

}
