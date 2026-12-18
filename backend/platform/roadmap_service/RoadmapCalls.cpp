#include "platform/roadmap_service/RoadmapCalls.h"

#include <algorithm>

namespace wm::roadmap_service {

std::string_view kindName(CallKind kind) {
  switch (kind) {
    case CallKind::putAccount: return "put-account";
    case CallKind::eraseAccount: return "erase-account";
    case CallKind::revokeCredential: return "revoke-credential";
  }
  return "";
}

std::optional<CallKind> kindFrom(std::string_view name) {
  if (name == "put-account") return CallKind::putAccount;
  if (name == "erase-account") return CallKind::eraseAccount;
  if (name == "revoke-credential") return CallKind::revokeCredential;
  return std::nullopt;
}

std::vector<CallKind> kindsOf(Lane lane) {
  switch (lane) {
    case Lane::prompt: return {CallKind::putAccount, CallKind::revokeCredential};
    case Lane::erasures: return {CallKind::eraseAccount};
  }
  return {};
}

std::string DoorAnswer::word() const {
  if (status) return std::to_string(*status);
  return fault;
}

std::int64_t OwedRoadmapCall::deadlineMs() const {
  switch (kind) {
    case CallKind::eraseAccount: return 30'000;
    case CallKind::putAccount:
    case CallKind::revokeCredential: return 2'000;
  }
  return 2'000;
}

OwedRoadmapCall OwedRoadmapCall::claimed(std::int64_t nowMs) const {
  OwedRoadmapCall claim = *this;
  claim.nextAtMs = nowMs + deadlineMs() + kLeaseSlackMs;
  return claim;
}

Verdict OwedRoadmapCall::verdictOn(const DoorAnswer& answer) const {
  if (!answer.status) return Verdict::transient;

  const int status = *answer.status;
  if (status == 204) return Verdict::done;
  if (status == 503) return Verdict::transient;

  switch (kind) {
    case CallKind::putAccount:
      if (status == 410) return Verdict::done;
      if (status == 400) return Verdict::stopped;
      return Verdict::fault;
    case CallKind::eraseAccount:
      if (status == 400) return Verdict::stopped;
      return Verdict::fault;
    case CallKind::revokeCredential:
      return Verdict::fault;
  }
  return Verdict::fault;
}

OwedRoadmapCall OwedRoadmapCall::retried(const DoorAnswer& answer, std::int64_t nowMs) const {
  std::int64_t wait = kFirstWaitMs;
  for (int doubled = 0; doubled < attempts && wait < kLongestWaitMs; ++doubled) wait *= 2;

  OwedRoadmapCall owed = *this;
  owed.attempts = attempts + 1;
  owed.nextAtMs = nowMs + std::min(wait, kLongestWaitMs);
  owed.lastOutcome = answer.word();
  return owed;
}

OwedRoadmapCall OwedRoadmapCall::stopped(const DoorAnswer& answer) const {
  OwedRoadmapCall parked = *this;
  parked.attempts = attempts + 1;
  parked.nextAtMs = std::nullopt;
  parked.lastOutcome = answer.word();
  return parked;
}

}
