#include "platform/product_services/CallAttempts.h"

#include <trantor/utils/Logger.h>

#include <chrono>
#include <cstdio>
#include <exception>

namespace wm::product_services {

namespace {
// `outcome` of one attempt at `call`, in the access log's key=value form: never an id, a name or the secret.
std::string attemptLine(const OwedCall& call, const DoorAnswer& answer, const std::string& code, const char* outcome,
                        double tookMs) {
  char took[32];
  std::snprintf(took, sizeof took, "%.1f", tookMs);
  const std::string codeField = code.empty() ? "" : " code=" + code;
  return productServiceName(call.service) + " call=" + std::string(kindName(call.kind)) + " answer=" + answer.word() +
         codeField + " outcome=" + outcome + " attempt=" + std::to_string(call.attempts + 1) + " " + took + "ms";
}
}

CallAttempts::CallAttempts(OwedCalls& calls, ServiceDoors& doors, ServiceAcknowledgements& acknowledgements,
                           Clock& clock)
    : calls_(calls), doors_(doors), acknowledgements_(acknowledgements), clock_(clock) {}

std::optional<DoorAnswer> CallAttempts::attempt(const OwedCall& due) {
  const std::optional<OwedCall> claimed = calls_.update(due.claimed(static_cast<std::int64_t>(clock_.nowMs())));
  if (!claimed) return std::nullopt;

  return made(*claimed);
}

std::optional<DoorAnswer> CallAttempts::attemptUnclaimedPlant(const UserId& account, const std::string& source) {
  const std::optional<OwedCall> claimed =
      calls_.claimUnclaimedPlant(account, source, static_cast<std::int64_t>(clock_.nowMs()));
  if (!claimed) return std::nullopt;

  return made(*claimed);
}

DoorAnswer CallAttempts::made(const OwedCall& claimed) {
  const auto began = std::chrono::steady_clock::now();
  const auto tookMs = [&] {
    return std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - began).count();
  };

  const DoorAnswer answer = doors_.call(claimed);
  const std::string code = answer.code();
  const std::int64_t answeredAt = static_cast<std::int64_t>(clock_.nowMs());

  try {
    switch (claimed.verdictOn(answer)) {
      case Verdict::done: {
        const char* outcome = finished(claimed);
        const std::string line = attemptLine(claimed, answer, code, outcome, tookMs());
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
        LOG_WARN << attemptLine(claimed, answer, code, kept ? "owed" : "owed-moved", tookMs());
        return answer;
      }
      case Verdict::fault: {
        const bool kept = calls_.update(claimed.retried(answer, answeredAt)).has_value();
        LOG_ERROR << attemptLine(claimed, answer, code, kept ? "owed" : "owed-moved", tookMs());
        return answer;
      }
      case Verdict::stopped: {
        const bool parked = calls_.update(claimed.stopped(answer)).has_value();
        LOG_ERROR << attemptLine(claimed, answer, code, parked ? "stopped" : "stopped-moved", tookMs());
        return answer;
      }
    }
    return answer;
  } catch (const std::exception&) {
    LOG_ERROR << attemptLine(claimed, answer, code, "failed", tookMs());
    throw;
  }
}

const char* CallAttempts::finished(const OwedCall& call) {
  switch (call.kind) {
    case CallKind::eraseAccount:
    case CallKind::revokeCredential: return finishedEnding(call);
    case CallKind::putAccount:
    case CallKind::plantSignupFork:
    case CallKind::releaseFence:
    case CallKind::putEchoes: return calls_.remove(call) ? "done" : "done-moved";
  }
  return "done-moved";
}

const char* CallAttempts::finishedEnding(const OwedCall& call) {
  switch (calls_.acknowledge(call)) {
    case Acknowledgement::moved: return "done-moved";
    case Acknowledgement::awaited: return "acknowledged";
    case Acknowledgement::last: break;
  }

  // The call stands claimed until the platform's own rows are gone, so a stop between the two leaves it due again.
  if (call.kind == CallKind::eraseAccount) acknowledgements_.accountErased(UserId{call.target}, clock_.nowMs());
  if (call.kind == CallKind::revokeCredential) acknowledgements_.credentialRevoked(call.target);
  return calls_.removeEnding(call) ? "done" : "done-moved";
}

}
