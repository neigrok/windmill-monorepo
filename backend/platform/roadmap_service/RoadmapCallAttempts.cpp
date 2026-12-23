#include "platform/roadmap_service/RoadmapCallAttempts.h"

#include <trantor/utils/Logger.h>

#include <chrono>
#include <cstdio>
#include <exception>

namespace wm::roadmap_service {

namespace {
// `outcome` of one attempt at a `kind` call, in the access log's key=value form: never an id, a name or the secret.
std::string attemptLine(CallKind kind, const DoorAnswer& answer, const std::string& code, const char* outcome,
                        int attempt, double tookMs) {
  char took[32];
  std::snprintf(took, sizeof took, "%.1f", tookMs);
  const std::string codeField = code.empty() ? "" : " code=" + code;
  return "roadmap call=" + std::string(kindName(kind)) + " answer=" + answer.word() + codeField + " outcome=" + outcome +
         " attempt=" + std::to_string(attempt) + " " + took + "ms";
}
}

RoadmapCallAttempts::RoadmapCallAttempts(OwedRoadmapCalls& calls, RoadmapDoors& doors,
                                         RoadmapAcknowledgements& acknowledgements, Clock& clock)
    : calls_(calls), doors_(doors), acknowledgements_(acknowledgements), clock_(clock) {}

std::optional<DoorAnswer> RoadmapCallAttempts::attempt(const OwedRoadmapCall& due) {
  const std::optional<OwedRoadmapCall> claimed = calls_.update(due.claimed(static_cast<std::int64_t>(clock_.nowMs())));
  if (!claimed) return std::nullopt;

  return made(*claimed);
}

std::optional<DoorAnswer> RoadmapCallAttempts::attemptUnclaimedPlant(const UserId& account, const std::string& source) {
  const std::optional<OwedRoadmapCall> claimed =
      calls_.claimUnclaimedPlant(account, source, static_cast<std::int64_t>(clock_.nowMs()));
  if (!claimed) return std::nullopt;

  return made(*claimed);
}

DoorAnswer RoadmapCallAttempts::made(const OwedRoadmapCall& claimed) {
  const auto began = std::chrono::steady_clock::now();
  const auto tookMs = [&] {
    return std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - began).count();
  };

  const DoorAnswer answer = doors_.call(claimed);
  const std::string code = answer.code();
  const int attempt = claimed.attempts + 1;
  const std::int64_t answeredAt = static_cast<std::int64_t>(clock_.nowMs());

  try {
    switch (claimed.verdictOn(answer)) {
      case Verdict::done: {
        followUp(claimed);
        const bool finished = calls_.remove(claimed);
        const std::string line =
            attemptLine(claimed.kind, answer, code, finished ? "done" : "done-moved", attempt, tookMs());
        // A plant that ends with no copy standing is a bug of ours, or a copy the person never gets.
        if (code == "fork-failed") {
          LOG_ERROR << line;
          return answer;
        }
        if (code == "source-moved" || code == "copy-gone") {
          LOG_WARN << line;
          return answer;
        }
        LOG_INFO << line;
        return answer;
      }
      case Verdict::transient: {
        const bool kept = calls_.update(claimed.retried(answer, answeredAt)).has_value();
        LOG_WARN << attemptLine(claimed.kind, answer, code, kept ? "owed" : "owed-moved", attempt, tookMs());
        return answer;
      }
      case Verdict::fault: {
        const bool kept = calls_.update(claimed.retried(answer, answeredAt)).has_value();
        LOG_ERROR << attemptLine(claimed.kind, answer, code, kept ? "owed" : "owed-moved", attempt, tookMs());
        return answer;
      }
      case Verdict::stopped: {
        const bool parked = calls_.update(claimed.stopped(answer)).has_value();
        LOG_ERROR << attemptLine(claimed.kind, answer, code, parked ? "stopped" : "stopped-moved", attempt, tookMs());
        return answer;
      }
    }
    return answer;
  } catch (const std::exception&) {
    LOG_ERROR << attemptLine(claimed.kind, answer, code, "failed", attempt, tookMs());
    throw;
  }
}

void RoadmapCallAttempts::followUp(const OwedRoadmapCall& call) {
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
    case CallKind::releaseFence:
      return;
  }
}

}
