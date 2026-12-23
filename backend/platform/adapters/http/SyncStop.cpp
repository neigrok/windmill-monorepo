#include "platform/adapters/http/SyncStop.h"

#include "platform/adapters/http/JsonReply.h"
#include "platform/adapters/http/SyncApi.h"

#include <algorithm>
#include <cctype>
#include <stdexcept>
#include <string_view>
#include <utility>

namespace wm {

namespace {
// Drogon routes a path in any case, so the stop reads it lowercased, as the router does.
std::string lowered(std::string_view value) {
  std::string out(value);
  std::transform(out.begin(), out.end(), out.begin(), [](unsigned char c) { return std::tolower(c); });
  return out;
}

// Whether `path` is `door` or lies under it: `/v1/gym` and `/v1/gym/sessions`, never `/v1/gymnastics`.
bool isUnder(const std::string& path, std::string_view door) {
  return path.starts_with(door) && (path.size() == door.size() || path[door.size()] == '/');
}
}

std::shared_ptr<const SyncStop> SyncStop::from(const char* setting, const std::vector<ProductService>& called,
                                               std::string mcpPath, std::string epoch, Clock& clock) {
  const std::string value = setting ? setting : "";
  if (value.empty()) return nullptr;
  if (value != "1")
    throw std::invalid_argument("WINDMILL_SYNC_STOPPED must be 1, which stops the sync engine, or be unset, which runs it");

  std::string missing;
  for (const ProductService service : {ProductService::gym, ProductService::journal}) {
    if (std::find(called.begin(), called.end(), service) != called.end()) continue;
    missing += (missing.empty() ? "" : ", ") + productServiceSetting(service, "INTERNAL_URL") + ", " +
               productServiceSetting(service, "INTERNAL_SECRET");
  }
  if (!missing.empty())
    throw std::invalid_argument("WINDMILL_SYNC_STOPPED=1 requires " + missing +
                                ": a service without them is never told of an account erased while the engine is stopped");

  return std::shared_ptr<const SyncStop>(new SyncStop(std::move(mcpPath), std::move(epoch), clock));
}

SyncStop::SyncStop(std::string mcpPath, std::string epoch, Clock& clock)
    : mcpPath_(lowered(mcpPath)), epoch_(std::move(epoch)), clock_(clock) {}

drogon::HttpResponsePtr SyncStop::refusal(const drogon::HttpRequestPtr& request) const {
  if (request->method() == drogon::Options) return nullptr;
  const std::string path = lowered(request->path());

  drogon::HttpResponsePtr refused;
  if (isUnder(path, "/v1/sync")) {
    sync::SyncReply reply = sync::SyncReply::unavailable(sync::SyncReply::envelope(clock_.nowMs(), epoch_));
    reply.body["retryAfterMs"] = Json::UInt(kRetryAfterSeconds * 1000);
    refused = sync::responseOf(reply);
  }
  if (isUnder(path, "/v1/gym") || isUnder(path, "/v1/journal") || isUnder(path, "/v1/admin/journal") || path == mcpPath_)
    refused = error(drogon::k503ServiceUnavailable, "Windmill is being updated. Try again in a few minutes.",
                    "unavailable");
  if (!refused) return nullptr;

  refused->addHeader("Retry-After", std::to_string(kRetryAfterSeconds));
  return refused;
}

}
