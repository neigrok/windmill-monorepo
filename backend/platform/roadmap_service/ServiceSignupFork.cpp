#include "platform/roadmap_service/ServiceSignupFork.h"

#include "platform/adapters/json/JsonText.h"

#include <trantor/utils/Logger.h>

#include <chrono>
#include <cstdio>
#include <exception>

namespace wm::roadmap_service {

namespace {
// One description's line, in the sweep's key=value form: never the source, the words or the secret.
std::string describeLine(const DoorAnswer& answer, const char* outcome, std::chrono::steady_clock::time_point began) {
  char took[32];
  std::snprintf(took, sizeof took, "%.1f",
                std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - began).count());
  return "roadmap call=describe-signup-fork answer=" + answer.word() + " outcome=" + outcome + " " + took + "ms";
}
}

ServiceSignupFork::ServiceSignupFork(OwedRoadmapCalls& calls, RoadmapCallSweep& sweep, RoadmapDoors& doors)
    : calls_(calls), sweep_(sweep), doors_(doors) {}

std::optional<ForkDescription> ServiceSignupFork::describe(const std::string& source) {
  const auto began = std::chrono::steady_clock::now();
  const DoorAnswer answer = doors_.describe(source);

  if (answer.status == 404 || answer.status == 400) {
    LOG_INFO << describeLine(answer, "none", began);
    return std::nullopt;
  }

  if (!answer.status || answer.status == 503) {
    LOG_WARN << describeLine(answer, "none", began);
    return std::nullopt;
  }

  if (answer.status != 200) {
    LOG_ERROR << describeLine(answer, "none", began);
    return std::nullopt;
  }

  const std::optional<Json::Value> words = parseWhole(answer.body);
  if (!words || !words->isObject() || !(*words)["title"].isString() || !(*words)["meta"].isString()) {
    LOG_ERROR << describeLine(answer, "unreadable", began);
    return std::nullopt;
  }

  LOG_INFO << describeLine(answer, "described", began);
  return ForkDescription{(*words)["title"].asString(), (*words)["meta"].asString()};
}

std::optional<std::string> ServiceSignupFork::plant(const std::string& source, const UserId& user) {
  std::optional<DoorAnswer> answer;
  try {
    const std::optional<OwedRoadmapCall> owed = calls_.unclaimedPlant(user, source);
    if (!owed) return std::nullopt;
    answer = sweep_.attempt(*owed);
  } catch (const std::exception&) {
    LOG_ERROR << "roadmap service: a sign-in left its plant to the sweep, the store having failed under it";
    return std::nullopt;
  }

  if (!answer || answer->status != 200) return std::nullopt;

  const std::optional<Json::Value> receipt = parseWhole(answer->body);
  if (!receipt || !receipt->isObject() || !(*receipt)["tree"].isString()) {
    LOG_ERROR << "roadmap service: the plant door answered 200 with no tree, so the sign-in names no copy";
    return std::nullopt;
  }

  return (*receipt)["tree"].asString();
}

}
