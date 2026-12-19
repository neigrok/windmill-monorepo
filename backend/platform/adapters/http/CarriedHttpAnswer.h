#pragma once

#include "platform/adapters/http/WriteRoutes.h"

#include <drogon/drogon.h>

#include <exception>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <utility>

namespace wm {

// A request's one answer once its work leaves the IO thread: the work's own, or the framework's 500 for a throw.
class CarriedHttpAnswer : public std::enable_shared_from_this<CarriedHttpAnswer> {
public:
  CarriedHttpAnswer(drogon::HttpRequestPtr request, WriteHttpCallback callback);

  // Answers with `response`, unless the request was answered already.
  void give(const drogon::HttpResponsePtr& response);
  // Answers `error` through the framework's exception handler, unless the request was answered already.
  void fail(const std::exception& error);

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
  drogon::HttpRequestPtr request_;
  std::mutex mutex_;
  WriteHttpCallback callback_;
};

}
