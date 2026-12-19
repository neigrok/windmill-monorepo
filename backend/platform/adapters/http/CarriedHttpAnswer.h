#pragma once

#include "platform/adapters/http/WriteRoutes.h"

#include <drogon/drogon.h>

#include <exception>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <utility>

namespace wm {

// The cause a request's 500 names when its work ended without an answer.
struct UnansweredRequest : std::runtime_error {
  UnansweredRequest() : std::runtime_error("the request's work ended without an answer") {}
};

// One answer to a request whose work leaves its IO thread: the work's, or the framework's 500 if it throws or has none.
class CarriedHttpAnswer : public std::enable_shared_from_this<CarriedHttpAnswer> {
public:
  // Runs `work` here with the request's answer, from now on its only answer: no throw reaches the framework.
  template <typename Work>
  static void carry(drogon::HttpRequestPtr request, WriteHttpCallback callback, Work work) {
    const std::shared_ptr<CarriedHttpAnswer> answer(new CarriedHttpAnswer(std::move(request), std::move(callback)));
    answer->continuation(std::move(work))(answer);
  }

  // Unanswered, it answers UnansweredRequest through the framework's handler; once the framework stopped, it only logs.
  ~CarriedHttpAnswer();

  // Answers with `response`, unless the request was answered already.
  void give(const drogon::HttpResponsePtr& response);

  // `work`, run on whichever thread calls it as the request's own work, its exception answered through `fail`.
  template <typename Work>
  auto continuation(Work work) {
    return [answer = shared_from_this(), work = std::move(work)](const auto&... arguments) mutable {
      try {
        observeHttpWork(answer->request_, [&] { work(arguments...); });
      } catch (const std::exception& error) {
        answer->fail(error);
      } catch (...) {
        answer->fail(std::runtime_error("an exception not derived from std::exception"));
      }
    };
  }

private:
  CarriedHttpAnswer(drogon::HttpRequestPtr request, WriteHttpCallback callback);

  // Answers `error` through the framework's exception handler, or logs its type when the request was answered already.
  void fail(const std::exception& error);

  drogon::HttpRequestPtr request_;
  std::mutex mutex_;
  WriteHttpCallback callback_;
};

}
