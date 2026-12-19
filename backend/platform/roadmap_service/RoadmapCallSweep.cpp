#include "platform/roadmap_service/RoadmapCallSweep.h"

#include <trantor/utils/Logger.h>

#include <chrono>
#include <cstdio>
#include <exception>
#include <optional>
#include <string>

namespace wm::roadmap_service {

namespace {
// `outcome` of one attempt at a `kind` call, in the access log's key=value form: never an id, a name or the secret.
std::string attemptLine(CallKind kind, const std::string& answer, const char* outcome, int attempt, double tookMs) {
  char took[32];
  std::snprintf(took, sizeof took, "%.1f", tookMs);
  return "roadmap call=" + std::string(kindName(kind)) + " answer=" + answer + " outcome=" + outcome +
         " attempt=" + std::to_string(attempt) + " " + took + "ms";
}
}

RoadmapCallSweep::RoadmapCallSweep(OwedRoadmapCalls& calls, RoadmapDoors& doors,
                                   RoadmapAcknowledgements& acknowledgements, Clock& clock)
    : calls_(calls), doors_(doors), acknowledgements_(acknowledgements), clock_(clock) {}

void RoadmapCallSweep::start() {
  LOG_INFO << "roadmap service: each call owed to it is made until its answer ends it, every " << kPeriodSeconds
           << " s, plants and erasures each on a lane of their own";
  prompt_.start(kPeriodSeconds, kPeriodSeconds, [this] { pass(Lane::prompt); });
  plants_.start(kPeriodSeconds, kPeriodSeconds, [this] { pass(Lane::plants); });
  erasures_.start(kPeriodSeconds, kPeriodSeconds, [this] { pass(Lane::erasures); });
}

void RoadmapCallSweep::stop() {
  stopping_ = true;
  prompt_.stop();
  plants_.stop();
  erasures_.stop();
}

void RoadmapCallSweep::pass(Lane lane) {
  const std::int64_t now = static_cast<std::int64_t>(clock_.nowMs());

  if (lane == Lane::prompt)
    for (const std::string& kind : calls_.otherKindsDue(now))
      if (reportedKinds_.insert(kind).second)
        LOG_WARN << "roadmap service: owed calls of kind " << kind << ", which this backend does not call, are left "
                 << "for the backend that owes them";

  for (const OwedRoadmapCall& due : calls_.due(lane, now, kPerPass)) {
    if (stopping_) return;
    try {
      attempt(due);
    } catch (const std::exception&) {
      return;
    }
  }
}

std::optional<DoorAnswer> RoadmapCallSweep::attempt(const OwedRoadmapCall& due) {
  const auto began = std::chrono::steady_clock::now();
  const auto tookMs = [&] {
    return std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - began).count();
  };

  std::optional<DoorAnswer> answered;
  try {
    const std::optional<OwedRoadmapCall> claimed = calls_.update(due.claimed(static_cast<std::int64_t>(clock_.nowMs())));
    if (!claimed) return std::nullopt;

    answered = doors_.call(*claimed);
    const DoorAnswer& answer = *answered;
    const int attempt = claimed->attempts + 1;
    const std::int64_t answeredAt = static_cast<std::int64_t>(clock_.nowMs());

    switch (claimed->verdictOn(answer)) {
      case Verdict::done: {
        followUp(*claimed);
        const bool finished = calls_.remove(*claimed);
        LOG_INFO << attemptLine(claimed->kind, answer.word(), finished ? "done" : "done-moved", attempt, tookMs());
        return answered;
      }
      case Verdict::transient: {
        const bool kept = calls_.update(claimed->retried(answer, answeredAt)).has_value();
        LOG_WARN << attemptLine(claimed->kind, answer.word(), kept ? "owed" : "owed-moved", attempt, tookMs());
        return answered;
      }
      case Verdict::fault: {
        const bool kept = calls_.update(claimed->retried(answer, answeredAt)).has_value();
        LOG_ERROR << attemptLine(claimed->kind, answer.word(), kept ? "owed" : "owed-moved", attempt, tookMs());
        return answered;
      }
      case Verdict::stopped: {
        const bool parked = calls_.update(claimed->stopped(answer)).has_value();
        LOG_ERROR << attemptLine(claimed->kind, answer.word(), parked ? "stopped" : "stopped-moved", attempt, tookMs());
        return answered;
      }
    }
    return answered;
  } catch (const std::exception&) {
    LOG_ERROR << attemptLine(due.kind, answered ? answered->word() : "-", "failed", due.attempts + 1, tookMs());
    throw;
  }
}

void RoadmapCallSweep::followUp(const OwedRoadmapCall& call) {
  switch (call.kind) {
    case CallKind::putAccount:
      return;
    case CallKind::eraseAccount:
      acknowledgements_.accountErased(UserId{call.target}, clock_.nowMs());
      return;
    case CallKind::revokeCredential:
      acknowledgements_.credentialRevoked(call.target);
      return;
    case CallKind::plantSignupFork:
      return;
  }
}

}
