#include "platform/adapters/http/CarriedHttpAnswer.h"

#include <trantor/utils/Logger.h>

#include <typeinfo>

namespace wm {

CarriedHttpAnswer::CarriedHttpAnswer(drogon::HttpRequestPtr request, WriteHttpCallback callback)
    : request_(std::move(request)), callback_(std::move(callback)) {}

CarriedHttpAnswer::~CarriedHttpAnswer() {
  if (!callback_) return;

  // Once quit is called no answer reaches the client, so the loss is logged; either side reads only the kept route.
  if (!drogon::app().isRunning()) {
    LOG_WARN << "a request's work ended without an answer after the server stopped, so the request goes unanswered; "
                "route=" << matchedRoute(request_);
    return;
  }

  drogon::app().getExceptionHandler()(UnansweredRequest(), request_, std::move(callback_));
}

void CarriedHttpAnswer::give(const drogon::HttpResponsePtr& response) {
  WriteHttpCallback callback;
  {
    std::lock_guard lock{mutex_};
    callback = std::exchange(callback_, {});
  }
  if (!callback) return;

  callback(response);
}

void CarriedHttpAnswer::fail(const std::exception& error) {
  WriteHttpCallback callback;
  {
    std::lock_guard lock{mutex_};
    callback = std::exchange(callback_, {});
  }
  if (!callback) {
    LOG_ERROR << "a request's work threw after the request was answered; type=" << typeid(error).name();
    return;
  }

  drogon::app().getExceptionHandler()(error, request_, std::move(callback));
}

}
