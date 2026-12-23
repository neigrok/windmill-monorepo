#include "platform/roadmap_service/RoadmapCalls.h"

#include "platform/adapters/json/JsonText.h"

#include <algorithm>
#include <stdexcept>

namespace wm::roadmap_service {

std::string_view kindName(CallKind kind) {
  switch (kind) {
    case CallKind::putAccount: return "put-account";
    case CallKind::eraseAccount: return "erase-account";
    case CallKind::revokeCredential: return "revoke-credential";
    case CallKind::plantSignupFork: return "plant-signup-fork";
    case CallKind::releaseFence: return "release-fence";
  }
  return "";
}

std::optional<CallKind> kindFrom(std::string_view name) {
  if (name == "put-account") return CallKind::putAccount;
  if (name == "erase-account") return CallKind::eraseAccount;
  if (name == "revoke-credential") return CallKind::revokeCredential;
  if (name == "plant-signup-fork") return CallKind::plantSignupFork;
  if (name == "release-fence") return CallKind::releaseFence;
  return std::nullopt;
}

std::vector<CallKind> kindsOf(Lane lane) {
  switch (lane) {
    case Lane::prompt: return {CallKind::putAccount, CallKind::revokeCredential, CallKind::releaseFence};
    case Lane::plants: return {CallKind::plantSignupFork};
    case Lane::erasures: return {CallKind::eraseAccount};
  }
  return {};
}

std::string DoorAnswer::word() const {
  if (status) return std::to_string(*status);
  return fault;
}

std::string DoorAnswer::code() const {
  const std::optional<Json::Value> failure = parseWhole(body);
  if (!failure || !failure->isObject() || !(*failure)["code"].isString()) return "";

  const std::string code = (*failure)["code"].asString();
  const bool word = !code.empty() && code.size() <= 32 &&
                    std::all_of(code.begin(), code.end(), [](char c) { return (c >= 'a' && c <= 'z') || c == '-'; });
  if (!word) return "";
  return code;
}

std::string OwedRoadmapCall::plantTarget(const UserId& account, const std::string& source) {
  return plantTargetPrefix(account) + source;
}

std::string OwedRoadmapCall::plantTargetPrefix(const UserId& account) {
  return account.str() + "/";
}

std::string OwedRoadmapCall::fenceBody(FenceOrder order) {
  Json::Value body(Json::objectValue);
  body["order"] = Json::Int64{order.value};
  return dump(body);
}

FenceOrder OwedRoadmapCall::fenceOrder() const {
  const std::optional<Json::Value> read = parseWhole(body);
  if (kind != CallKind::releaseFence || !read || !read->isObject() || !(*read)["order"].isInt64())
    throw std::logic_error("an owed call that is no fence's release carries no fence order");
  return FenceOrder{(*read)["order"].asInt64()};
}

std::int64_t OwedRoadmapCall::deadlineMs() const {
  switch (kind) {
    case CallKind::eraseAccount: return 30'000;
    case CallKind::plantSignupFork: return kPlantDeadlineMs;
    case CallKind::putAccount:
    case CallKind::revokeCredential:
    case CallKind::releaseFence: return 2'000;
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
  if (status == 503) return Verdict::transient;

  switch (kind) {
    case CallKind::putAccount:
      if (status == 204 || status == 410) return Verdict::done;
      if (status == 400) return Verdict::stopped;
      return Verdict::fault;
    case CallKind::eraseAccount:
    case CallKind::releaseFence:
      if (status == 204) return Verdict::done;
      if (status == 400) return Verdict::stopped;
      return Verdict::fault;
    case CallKind::revokeCredential:
      if (status == 204) return Verdict::done;
      return Verdict::fault;
    case CallKind::plantSignupFork:
      if (status == 200 || status == 400 || status == 404 || status == 409) return Verdict::done;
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
