#include "platform/roadmap_service/ServiceSignupFork.h"

#include "platform/adapters/json/JsonText.h"

#include <trantor/utils/Logger.h>

#include <atomic>
#include <chrono>
#include <cstdio>
#include <exception>
#include <memory>
#include <typeinfo>
#include <utility>

namespace wm::roadmap_service {

namespace {
// The sign-in's answer, handed on once by whichever ends first: its plant, its deadline or a pool that took no more.
class SignInAnswer {
public:
  explicit SignInAnswer(SignupFork::Planted planted) : planted_(std::move(planted)) {}

  // False, with nothing handed on, where the answer was given already.
  bool give(const std::optional<std::string>& copy) {
    if (given_.exchange(true)) return false;

    const SignupFork::Planted planted = std::exchange(planted_, {});
    planted(copy);
    return true;
  }

  bool given() const { return given_; }

private:
  std::atomic<bool> given_{false};
  SignupFork::Planted planted_;
};

// One description's line, in the sweep's key=value form: never the source, the words or the secret.
std::string describeLine(const DoorAnswer& answer, const char* outcome, std::chrono::steady_clock::time_point began) {
  char took[32];
  std::snprintf(took, sizeof took, "%.1f",
                std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - began).count());
  return "roadmap call=describe-signup-fork answer=" + answer.word() + " outcome=" + outcome + " " + took + "ms";
}
}

ServiceSignupFork::ServiceSignupFork(RoadmapCallAttempts& attempts, RoadmapDoors& doors, WorkerPool& descriptionWorkers,
                                     WorkerPool& plantWorkers, trantor::EventLoop& deadlines,
                                     std::chrono::milliseconds plantDeadline)
    : attempts_(attempts), doors_(doors), descriptionWorkers_(descriptionWorkers), plantWorkers_(plantWorkers),
      deadlines_(deadlines), plantDeadline_(plantDeadline) {}

void ServiceSignupFork::describe(const std::string& source, Described described) {
  const auto answer = std::make_shared<Described>(std::move(described));

  const WorkerPool::Offered offered = descriptionWorkers_.offer([this, source, answer] {
    if (descriptionWorkers_.stopping()) {
      LOG_WARN << "roadmap service: a fork link mails plain, the description workers stopping";
      (*answer)(std::nullopt);
      return;
    }
    (*answer)(description(source));
  });
  switch (offered) {
    case WorkerPool::Offered::queued:
      return;
    case WorkerPool::Offered::full:
    case WorkerPool::Offered::stopping:
      LOG_WARN << "roadmap service: a fork link mails plain at once, the description workers "
               << std::string(offeredName(offered));
      (*answer)(std::nullopt);
      return;
  }
}

void ServiceSignupFork::plant(const std::string& source, const UserId& user, Planted planted) {
  const auto answer = std::make_shared<SignInAnswer>(std::move(planted));

  const WorkerPool::Offered offered = plantWorkers_.offer([this, source, user, answer] {
    if (plantWorkers_.stopping()) {
      LOG_WARN << "roadmap service: a sign-in answers plain and leaves its plant owed, the plant workers stopping";
      answer->give(std::nullopt);
      return;
    }
    if (answer->given()) {
      LOG_WARN << "roadmap service: a sign-in's plant reached a worker after its sign-in was answered, so it is left "
                  "owed to the sweep";
      return;
    }
    answer->give(made(source, user));
  });
  switch (offered) {
    case WorkerPool::Offered::queued:
      break;
    case WorkerPool::Offered::full:
    case WorkerPool::Offered::stopping:
      LOG_WARN << "roadmap service: a sign-in answers plain and leaves its plant owed to the sweep, the plant workers "
               << std::string(offeredName(offered));
      answer->give(std::nullopt);
      return;
  }

  deadlines_.runAfter(std::chrono::duration<double>(plantDeadline_).count(), [answer, deadline = plantDeadline_] {
    if (answer->give(std::nullopt))
      LOG_WARN << "roadmap service: a sign-in answers plain at its plant's " << deadline.count()
               << " ms deadline, the plant left to end on its worker or owed to the sweep";
  });
}

std::optional<ForkDescription> ServiceSignupFork::description(const std::string& source) {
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

std::optional<std::string> ServiceSignupFork::made(const std::string& source, const UserId& user) {
  std::optional<DoorAnswer> answer;
  try {
    answer = attempts_.attemptUnclaimedPlant(user, source);
  } catch (const std::exception& error) {
    LOG_ERROR << "roadmap service: a sign-in left its plant to the sweep, the store having failed under it; type="
              << typeid(error).name();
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
