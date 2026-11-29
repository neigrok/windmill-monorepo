#include "platform/application/ServerEventResender.h"

#include "platform/application/WorkerPool.h"
#include "platform/application/WriteObservation.h"

#include <trantor/utils/Logger.h>

#include <algorithm>
#include <array>
#include <cstdint>
#include <exception>
#include <string>
#include <utility>
#include <vector>

namespace wm {

namespace {
constexpr std::array<WriteMetadataField, 3> kResendMetadata{{
    {"sent", {}, 12, true},
    {"failed", {}, 12, true},
    {"rejected", {}, 12, true},
}};

std::chrono::seconds backoffDelay(int attempts, std::chrono::seconds base, std::chrono::seconds maxDelay) {
  const std::int64_t baseSecs = std::max<std::int64_t>(0, base.count());
  const std::int64_t capSecs = std::max(baseSecs, maxDelay.count());
  if (baseSecs == 0) return std::chrono::seconds(0);
  const int shift = std::clamp(attempts, 0, 10);
  const std::int64_t factor = std::int64_t{1} << shift;
  if (baseSecs > capSecs / factor) return std::chrono::seconds(capSecs);
  return std::chrono::seconds(baseSecs * factor);
}
}

ServerEventResender::ServerEventResender(ServerEventStore& store, EventForwarder& forwarder, FailureReporter& failures,
                                         ServerEventResendTiming timing, Now now)
    : store_(store), forwarder_(forwarder), failures_(failures), timing_(timing), now_(std::move(now)),
      sustainedFailures_(failures, "events.resend.failed", timing_.reportWindow, now_),
      rejectedFailures_(failures, "events.resend.rejected", timing_.rejectedReportWindow, now_) {}

void ServerEventResender::start() {
  LOG_INFO << "events: resending unforwarded server events every " << timing_.period.count()
           << "ms (min_age=" << timing_.minAge.count() << "s, batch=" << timing_.batchLimit << ")";
  thread_ = std::thread([this] { run(); });
}

void ServerEventResender::stop() {
  std::shared_ptr<WaitState> active;
  {
    std::lock_guard lock{mutex_};
    stopping_ = true;
    active = inFlight_;
  }
  if (active) {
    {
      std::lock_guard lock{active->mutex};
      active->cancelled = true;
    }
    active->done.notify_all();
  }
  wake_.notify_all();
  if (thread_.joinable()) thread_.join();
}

void ServerEventResender::run() {
  BlockingThread::Mark blocking;
  {
    std::unique_lock lock{mutex_};
    wake_.wait_for(lock, timing_.firstWait, [this] { return stopping_; });
  }
  while (true) {
    {
      std::lock_guard lock{mutex_};
      if (stopping_) return;
    }
    pass();
    std::unique_lock lock{mutex_};
    wake_.wait_for(lock, timing_.period, [this] { return stopping_; });
    if (stopping_) return;
  }
}

ServerEventResendReport ServerEventResender::pass() {
  WriteObservation observation{"events.resend", "platform", "background", freshWriteRequestId(), &failures_};
  WriteContext context{observation};
  ServerEventResendReport report;
  auto recordCounts = [&] {
    observation.metadata(kResendMetadata, {{"sent", std::to_string(report.sent)},
                                           {"failed", std::to_string(report.failed)},
                                           {"rejected", std::to_string(report.rejected)}});
  };
  bool cancelled = false;
  try {
    const std::vector<PendingServerEvent> pending = store_.unforwardedServerEvents(timing_.minAge, timing_.batchLimit);
    report.found = static_cast<int>(pending.size());
    if (pending.empty()) {
      observation.skip();
      return report;
    }
    int consecutiveFailures = 0;
    for (const PendingServerEvent& item : pending) {
      const std::optional<ForwardOutcome> outcome = deliverOne(item.event);
      if (!outcome) {
        cancelled = true;
        break;
      }
      if (*outcome == ForwardOutcome::Delivered) {
        store_.markForwarded(item.event.event.id);
        ++report.sent;
        consecutiveFailures = 0;
        continue;
      }
      if (*outcome == ForwardOutcome::Rejected) {
        store_.backoffForward(item.event.event.id,
                              backoffDelay(item.attempts, timing_.rejectedBackoffBase, timing_.rejectedBackoffMax));
        ++report.rejected;
        continue;
      }
      store_.backoffForward(item.event.event.id,
                            backoffDelay(item.attempts, timing_.transientBackoffBase, timing_.transientBackoffMax));
      ++report.failed;
      ++consecutiveFailures;
      if (timing_.maxConsecutiveFailures > 0 && consecutiveFailures >= timing_.maxConsecutiveFailures) break;
    }
    if (cancelled && report.sent == 0 && report.failed == 0 && report.rejected == 0) {
      observation.skip();
      return report;
    }
    recordCounts();
    if (report.sent > 0) observation.wrote();
    if (report.failed == 0) {
      firstFailedAt_.reset();
      lastFailedAt_.reset();
    }
    if (report.failed == 0 && report.rejected == 0) {
      observation.finish(cancelled ? "stopped" : "ok");
      return report;
    }
    const std::string outcomeName = report.sent > 0      ? "partial"
                                    : report.failed > 0  ? "unavailable"
                                                         : "rejected";
    observation.finish(outcomeName);
    if (report.failed > 0) watchForSustainedFailure(report.failed);
    if (report.rejected > 0) {
      WriteContext own{freshWriteRequestId()};
      rejectedFailures_.report("rejected=" + std::to_string(report.rejected));
    }
    return report;
  } catch (const std::exception& error) {
    if (report.sent > 0 || report.failed > 0 || report.rejected > 0) recordCounts();
    observation.fail(error);
  } catch (...) {
    if (report.sent > 0 || report.failed > 0 || report.rejected > 0) recordCounts();
    observation.failUnknown();
  }
  return report;
}

std::optional<ForwardOutcome> ServerEventResender::deliverOne(const ServerEvent& event) {
  auto state = std::make_shared<WaitState>();
  {
    std::lock_guard lock{mutex_};
    if (stopping_) return std::nullopt;
    inFlight_ = state;
  }
  struct ClearInFlight {
    ServerEventResender& owner;
    const std::shared_ptr<WaitState>& state;
    ~ClearInFlight() {
      std::lock_guard lock{owner.mutex_};
      if (owner.inFlight_ == state) owner.inFlight_.reset();
    }
  } clear{*this, state};

  {
    WriteContext own{freshWriteRequestId()};
    forwarder_.forwardWithCallback(event.sessionKey, event.user, {event.event}, [state](ForwardOutcome outcome) {
      {
        std::lock_guard lock{state->mutex};
        state->outcome = outcome;
      }
      state->done.notify_one();
    });
  }
  std::unique_lock lock{state->mutex};
  state->done.wait(lock, [&] { return state->outcome.has_value() || state->cancelled; });
  if (state->cancelled) return std::nullopt;
  return state->outcome;
}

void ServerEventResender::watchForSustainedFailure(int failed) {
  const auto at = now_();
  const auto streakResetGap =
      std::chrono::duration_cast<std::chrono::milliseconds>(timing_.transientBackoffMax) + timing_.period * 2;
  if (!firstFailedAt_ || (lastFailedAt_ && at - *lastFailedAt_ > streakResetGap)) firstFailedAt_ = at;
  lastFailedAt_ = at;
  if (at - *firstFailedAt_ < timing_.sustainedFailure) return;
  WriteContext own{freshWriteRequestId()};
  sustainedFailures_.report("failed=" + std::to_string(failed));
}

}
