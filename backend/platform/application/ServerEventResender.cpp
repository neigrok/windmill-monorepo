#include "platform/application/ServerEventResender.h"

#include "platform/application/WorkerPool.h"
#include "platform/application/WriteObservation.h"

#include <trantor/utils/Logger.h>

#include <array>
#include <exception>
#include <string>
#include <utility>
#include <vector>

namespace wm {

namespace {
constexpr std::array<WriteMetadataField, 2> kResendMetadata{{
    {"sent", {}, 12, true},
    {"failed", {}, 12, true},
}};
}

ServerEventResender::ServerEventResender(ServerEventStore& store, EventForwarder& forwarder, FailureReporter& failures,
                                         ServerEventResendTiming timing, Now now)
    : store_(store), forwarder_(forwarder), failures_(failures), timing_(timing), now_(std::move(now)),
      sustainedFailures_(failures, "events.resend.failed", timing_.reportWindow, now_) {}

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
    observation.metadata(kResendMetadata,
                         {{"sent", std::to_string(report.sent)}, {"failed", std::to_string(report.failed)}});
  };
  bool cancelled = false;
  try {
    const std::vector<ServerEvent> pending = store_.unforwardedServerEvents(timing_.minAge, timing_.batchLimit);
    report.found = static_cast<int>(pending.size());
    if (pending.empty()) {
      firstFailedAt_.reset();
      observation.skip();
      return report;
    }
    int consecutiveFailures = 0;
    for (const ServerEvent& event : pending) {
      const std::optional<bool> delivered = deliverOne(event);
      if (!delivered) {
        cancelled = true;
        break;
      }
      if (*delivered) {
        store_.markForwarded(event.event.id);
        ++report.sent;
        consecutiveFailures = 0;
        continue;
      }
      ++report.failed;
      ++consecutiveFailures;
      if (timing_.maxConsecutiveFailures > 0 && consecutiveFailures >= timing_.maxConsecutiveFailures) break;
    }
    if (cancelled && report.sent == 0 && report.failed == 0) {
      observation.skip();
      return report;
    }
    recordCounts();
    if (report.sent > 0) observation.wrote();
    if (report.failed == 0) {
      firstFailedAt_.reset();
      observation.finish(cancelled ? "stopped" : "ok");
      return report;
    }
    observation.finish(report.sent > 0 ? "partial" : "unavailable");
    watchForSustainedFailure(report.failed);
    return report;
  } catch (const std::exception& error) {
    if (report.sent > 0 || report.failed > 0) recordCounts();
    observation.fail(error);
  } catch (...) {
    if (report.sent > 0 || report.failed > 0) recordCounts();
    observation.failUnknown();
  }
  return report;
}

std::optional<bool> ServerEventResender::deliverOne(const ServerEvent& event) {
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
    forwarder_.forwardWithCallback(event.sessionKey, event.user, {event.event}, [state](bool ok) {
      {
        std::lock_guard lock{state->mutex};
        state->delivered = ok;
      }
      state->done.notify_one();
    });
  }
  std::unique_lock lock{state->mutex};
  state->done.wait(lock, [&] { return state->delivered.has_value() || state->cancelled; });
  if (state->cancelled) return std::nullopt;
  return state->delivered;
}

void ServerEventResender::watchForSustainedFailure(int failed) {
  const auto at = now_();
  if (!firstFailedAt_) firstFailedAt_ = at;
  if (at - *firstFailedAt_ < timing_.sustainedFailure) return;
  WriteContext own{freshWriteRequestId()};
  sustainedFailures_.report("failed=" + std::to_string(failed));
}

}
