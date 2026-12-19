#include "platform/adapters/http/CarriedHttpAnswer.h"

namespace wm {

CarriedHttpAnswer::CarriedHttpAnswer(drogon::HttpRequestPtr request, WriteHttpCallback callback)
    : request_(std::move(request)), callback_(std::move(callback)) {}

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
  if (!callback) return;

  drogon::app().getExceptionHandler()(error, request_, std::move(callback));
}

}
