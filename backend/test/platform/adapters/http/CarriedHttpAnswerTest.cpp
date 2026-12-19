#include "platform/adapters/http/CarriedHttpAnswer.h"
#include "platform/adapters/http/JsonReply.h"
#include "platform/adapters/http/WriteRoutes.h"
#include "platform/application/WorkerPool.h"
#include "test/DrogonLoopback.h"
#include "test/testing.h"

#include <drogon/drogon.h>
#include <trantor/utils/Logger.h>

#include <cstdio>
#include <functional>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>
#include <thread>
#include <typeinfo>
#include <vector>

using namespace wm;

namespace {
// What the requests carried while it lives came to: their answers, the routes and errors the framework's handler
// mirrored as main.cpp's does, and the lines logged, each as its level and message.
struct Carried {
  std::mutex mutex;
  std::vector<std::string> answers;
  std::vector<std::string> mirrored;
  std::string logged;
  drogon::ExceptionHandler previous = drogon::app().getExceptionHandler();

  Carried() {
    installPrivacySafeExceptionHandler(
        drogon::app(),
        [this](const std::exception& error, const drogon::HttpRequestPtr& request) {
          std::lock_guard lock{mutex};
          mirrored.push_back(matchedRoute(request) + ": " + error.what());
        },
        true);
    trantor::Logger::setOutputFunction(
        [this](const char* message, std::uint64_t length) {
          std::lock_guard lock{mutex};
          logged.append(message, length);
        },
        [] {});
  }

  ~Carried() {
    trantor::Logger::setOutputFunction(
        [](const char* message, std::uint64_t length) { fwrite(message, 1, length, stdout); }, [] { fflush(stdout); });
    drogon::app().setExceptionHandler(std::move(previous));
  }

  WriteHttpCallback callback() {
    return [this](const drogon::HttpResponsePtr& response) {
      std::lock_guard lock{mutex};
      answers.push_back(std::to_string(response->getStatusCode()) + " " + std::string(response->getBody()));
    };
  }

  std::vector<std::string> lines() {
    std::lock_guard lock{mutex};
    std::vector<std::string> lines;
    std::size_t from = 0;
    for (std::size_t end = logged.find('\n'); end != std::string::npos; from = end + 1, end = logged.find('\n', from)) {
      const std::string line = logged.substr(from, logged.rfind(" - ", end) - from);
      for (const char* level : {"WARN ", "ERROR "}) {
        const std::size_t at = line.find(std::string(" ") + level);
        if (at == std::string::npos) continue;
        const std::size_t message = line.find_first_not_of(' ', at + 1 + std::string(level).size());
        lines.push_back(std::string(level) + line.substr(message));
      }
    }
    return lines;
  }
};

drogon::HttpRequestPtr carriedRequest() {
  return wm::test::DrogonLoopback::received("POST", "/v1/carried", {"Host: localhost"});
}

std::string answered(int status, const char* field, const char* value) {
  Json::Value body(Json::objectValue);
  body[field] = value;
  const drogon::HttpResponsePtr response = jsonResponse(body, static_cast<drogon::HttpStatusCode>(status));
  return std::to_string(status) + " " + std::string(response->getBody());
}
}

// Work answers once, on whichever thread it ends: a second answer is dropped, and a throw after the answer is one line
// that names the exception's type, never its message.
TEST(carried_answer_answers_once_whatever_the_work_does_after_its_answer) {
  Carried carried;

  CarriedHttpAnswer::carry(carriedRequest(), carried.callback(), [](const std::shared_ptr<CarriedHttpAnswer>& answer) {
    std::thread(answer->continuation([answer] {
      Json::Value first(Json::objectValue);
      first["status"] = "sent";
      answer->give(jsonResponse(first));

      Json::Value second(Json::objectValue);
      second["status"] = "again";
      answer->give(jsonResponse(second));

      throw std::runtime_error("private detail");
    })).join();
  });

  CHECK_EQ(carried.answers, (std::vector<std::string>{answered(200, "status", "sent")}));
  CHECK(carried.mirrored.empty());
  const std::string thrownAfter = "ERROR a request's work threw after the request was answered; type=";
  CHECK_EQ(carried.lines(), (std::vector<std::string>{thrownAfter + typeid(std::runtime_error).name()}));
  CHECK_EQ(carried.logged.find("private detail"), std::string::npos);
}

// A throw before the answer is the framework's 500, reported: on the thread that carries the request, where it never
// reaches the framework itself, on the thread its continuation runs on, and for a throw not of a std::exception.
TEST(carried_answer_a_throw_before_the_answer_is_the_framework_s_500) {
  Carried carried;

  CarriedHttpAnswer::carry(carriedRequest(), carried.callback(), [](const std::shared_ptr<CarriedHttpAnswer>&) {
    throw std::runtime_error("the carrying thread threw");
  });

  CarriedHttpAnswer::carry(carriedRequest(), carried.callback(), [](const std::shared_ptr<CarriedHttpAnswer>& answer) {
    std::thread(answer->continuation([] { throw std::runtime_error("the continuation threw"); })).join();
  });

  CarriedHttpAnswer::carry(carriedRequest(), carried.callback(), [](const std::shared_ptr<CarriedHttpAnswer>&) {
    throw 7;
  });

  const std::string internalError = answered(500, "error", "internal error");
  CHECK_EQ(carried.answers, (std::vector<std::string>{internalError, internalError, internalError}));
  CHECK_EQ(carried.mirrored, (std::vector<std::string>{"unmatched: the carrying thread threw",
                                                       "unmatched: the continuation threw",
                                                       "unmatched: an exception not derived from std::exception"}));

  const std::string unexpected = "ERROR unexpected request exception; route=unmatched type=";
  CHECK_EQ(carried.lines(), (std::vector<std::string>{unexpected + typeid(std::runtime_error).name(),
                                                      unexpected + typeid(std::runtime_error).name(),
                                                      unexpected + typeid(std::runtime_error).name()}));
}

// Work that ends without an answer is the framework's 500, its cause named: a job that throws before it calls its
// continuation, and work that returns on the carrying thread without one.
TEST(carried_answer_work_that_ends_without_an_answer_is_the_framework_s_500) {
  Carried carried;
  WorkerPool workers{"carried-answer-test", 1, 1};

  CarriedHttpAnswer::carry(carriedRequest(), carried.callback(), [&](const std::shared_ptr<CarriedHttpAnswer>& answer) {
    workers.post([continuation = answer->continuation([answer] { answer->give(jsonResponse(Json::objectValue)); })] {
      throw std::runtime_error("the job threw before its continuation");
    });
  });
  workers.stopAndJoin();

  CarriedHttpAnswer::carry(carriedRequest(), carried.callback(), [](const std::shared_ptr<CarriedHttpAnswer>&) {});

  const std::string internalError = answered(500, "error", "internal error");
  const std::string unanswered = "unmatched: the request's work ended without an answer";
  CHECK_EQ(carried.answers, (std::vector<std::string>{internalError, internalError}));
  CHECK_EQ(carried.mirrored, (std::vector<std::string>{unanswered, unanswered}));

  const std::string unexpected = "ERROR unexpected request exception; route=unmatched type=";
  CHECK_EQ(carried.lines(), (std::vector<std::string>{unexpected + typeid(UnansweredRequest).name(),
                                                      unexpected + typeid(UnansweredRequest).name()}));
}

// Last, for it stops the framework and quit frees its router: on routed requests, a guard dropped after the stop warns
// and the handler run after it, as by a guard past its check just before quit, answers 500; both name the kept route.
TEST(carried_answer_around_the_stop_reads_the_route_the_request_kept_never_the_freed_router) {
  Carried carried;
  std::function<void()> held;

  CarriedHttpAnswer::carry(wm::test::DrogonLoopback::routed("POST", {"Host: localhost"}), carried.callback(),
                           [&](const std::shared_ptr<CarriedHttpAnswer>& answer) {
                             held = answer->continuation([answer] { answer->give(jsonResponse(Json::objectValue)); });
                           });
  const drogon::HttpRequestPtr late = wm::test::DrogonLoopback::routed("POST", {"Host: localhost"});
  wm::test::DrogonLoopback::stopExisting();

  held = nullptr;
  drogon::app().getExceptionHandler()(UnansweredRequest(), late, carried.callback());

  CHECK(!drogon::app().isRunning());
  CHECK_EQ(carried.answers, (std::vector<std::string>{answered(500, "error", "internal error")}));
  CHECK_EQ(carried.mirrored,
           (std::vector<std::string>{"/loopback/routed: the request's work ended without an answer"}));

  const std::string unanswered = "WARN a request's work ended without an answer after the server stopped, so the "
                                 "request goes unanswered; route=/loopback/routed";
  const std::string unexpected = "ERROR unexpected request exception; route=/loopback/routed type=";
  CHECK_EQ(carried.lines(), (std::vector<std::string>{unanswered, unexpected + typeid(UnansweredRequest).name()}));
}
