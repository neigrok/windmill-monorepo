#pragma once

#include <algorithm>
#include <cstdint>
#include <optional>

namespace wm {

// How long a delivery the backend owes another service waits before it is attempted again, and how often it is reported
// while it stays owed.
struct OwedPace {
  std::int64_t firstWaitMs = 60'000;          // the wait doubles from one minute after each attempt the service did not take
  std::int64_t longestWaitMs = 3'600'000;     // and never passes an hour
  std::int64_t firstReportAfterMs = 300'000;  // reported once it has been owed five minutes, so a restart raises nothing
  std::int64_t reportEveryMs = 3'600'000;     // then once an hour per delivery owed
};

// A delivery the backend owes another service until the service takes it, as the unbind an erasure owes the subscription
// service or the grant a paid period owes the AI service: since when it is owed, how many attempts the service did not
// take, when the next is due (none: at once), and when it was last reported.
struct Owed {
  std::int64_t sinceMs = 0;
  int attempts = 0;
  std::optional<std::int64_t> nextAttemptMs;
  std::optional<std::int64_t> reportedAtMs;

  bool dueAt(std::int64_t nowMs) const { return !nextAttemptMs || *nextAttemptMs <= nowMs; }

  // Whether an attempt at `nowMs` that the service did not take is reported: the first once it has been owed past the
  // first window, then one an hour.
  bool reportDue(std::int64_t nowMs, const OwedPace& pace) const {
    if (nowMs - sinceMs < pace.firstReportAfterMs) return false;
    return !reportedAtMs || nowMs - *reportedAtMs >= pace.reportEveryMs;
  }

  // What it is once that attempt left it owed: one attempt more, the next after a doubled wait, reported now if due.
  Owed afterAttempt(std::int64_t nowMs, const OwedPace& pace) const {
    std::int64_t wait = pace.firstWaitMs;
    for (int doubled = 0; doubled < attempts && wait < pace.longestWaitMs; ++doubled) wait *= 2;
    return Owed{sinceMs, attempts + 1, nowMs + std::min(wait, pace.longestWaitMs),
                reportDue(nowMs, pace) ? std::optional{nowMs} : reportedAtMs};
  }

  bool operator==(const Owed&) const = default;
};

}
