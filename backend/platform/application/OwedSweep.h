#pragma once

#include "platform/application/WriteObservation.h"
#include "platform/domain/Owed.h"
#include "platform/ports/Clock.h"

#include <cstdint>
#include <exception>
#include <map>
#include <string>

namespace wm {

// A sweep of what the backend owes another service, brought to it until it takes it (domain/Owed.h): ten seconds after
// start and then every minute, each pass attempting at most kPerPass deliveries. Each attempt is one line of the
// sweep's operation, door `background`, under a request of its own. An attempt the service did not take ends its line
// `owed` beside a warning the sweep words, and reports its Issue once the delivery has been owed past the first report
// window, then as its pace says, hourly by default. One whose store threw fails its line, coded with the stage it
// threw in where the sweep names one, and ends the pass. A sweep supplies what is due, how one is delivered and the
// words of its lines.
template <typename Delivery>
class OwedSweep {
public:
  static constexpr int kPerPass = 20;

protected:
  // One attempt at a delivery: its line, and the stage a throw codes it with (none, no code).
  struct Attempt {
    WriteObservation line;
    const char* stage = nullptr;
  };

  OwedSweep(const char* operation, Clock& clock, OwedPace pace) : operation_(operation), pace_(pace), clock_(clock) {}
  ~OwedSweep() = default;

  // `delivery` attempted under a line of its own; false where the attempt ends the pass.
  bool attempt(const Delivery& delivery) {
    Attempt attempt{{operation_, "platform", "background", freshWriteRequestId()}};
    WriteContext context{attempt.line};
    try {
      return deliver(delivery, attempt);
    } catch (const std::exception& error) {
      if (attempt.stage) attempt.line.code(attempt.stage);
      attempt.line.fail(error);
    } catch (...) {
      if (attempt.stage) attempt.line.code(attempt.stage);
      attempt.line.failUnknown();
    }
    return false;
  }

  // The service asked for `delivery`, what it answered written and the attempt's line ended; false where the pass ends.
  virtual bool deliver(const Delivery& delivery, Attempt& attempt) = 0;

  // An attempt the service did not take, its answer coded on the line and warned of: the line ends `owed`, and the
  // Issue tagged `tags` is reported where `before`, the delivery as owed when the attempt began, is due one at `nowMs`
  // under `pace`, the one its next attempt was reckoned by.
  void stillOwed(Attempt& attempt, const Owed& before, std::int64_t nowMs, const OwedPace& pace,
                 const std::map<std::string, std::string>& tags) const {
    attempt.line.finish("owed");
    if (before.reportDue(nowMs, pace))
      reportWriteFailure(operation_, "platform", "background", "owed", attempt.line.requestId(), tags);
  }

  std::int64_t nowMs() const { return static_cast<std::int64_t>(clock_.nowMs()); }

  static constexpr double kFirstTickSeconds = 10;
  static constexpr double kPeriodSeconds = 60;

  const char* const operation_;
  const OwedPace pace_;

private:
  Clock& clock_;
};

}
