#pragma once

#include "platform/domain/Ids.h"

#include <cstdint>
#include <string>

namespace wm {

// What the grants door answered (ai-service.md §6.5): one of its four words, its 400, or none; `answer` a bounded word.
struct GrantAnswer {
  enum class Outcome { ok, replay, conflict, notFound, refused, unanswered };

  Outcome outcome = Outcome::unanswered;
  std::string answer;
};

// The AI service's grants door under the funding secret, a reference being a paid period's id; it never throws.
struct AiGrantDoor {
  virtual ~AiGrantDoor() = default;
  virtual GrantAnswer fund(const std::string& reference, const UserId& account, std::int64_t startMs,
                           std::int64_t endMs) = 0;
  virtual GrantAnswer close(const std::string& reference, std::int64_t closedAtMs) = 0;
  virtual GrantAnswer reopen(const std::string& reference) = 0;
  // Ends the call in flight at once and answers every later one, each `unanswered` as `stopping`.
  virtual void stop() = 0;
};

}
