#include "platform/roadmap_service/RoadmapDoorsClient.h"

#include "platform/adapters/json/JsonText.h"
#include "platform/domain/Origin.h"
#include "platform/domain/sync/Jcs.h"

#include <curl/curl.h>
#include <json/json.h>
#include <trantor/utils/Logger.h>

#include <algorithm>
#include <cctype>
#include <chrono>
#include <cstdio>
#include <memory>
#include <stdexcept>
#include <string_view>

namespace wm::roadmap_service {

namespace {

// No answer a door gives holds more than a short object; a body past this is no answer of theirs.
constexpr std::size_t kAnswerBytes = 64 * 1024;

// curl's verdict on an exchange that ended short, as a bounded word. A body broken off is `cut`; a refused connection
// and an unknown name are alike.
std::string faultWord(CURLcode result) {
  switch (result) {
    case CURLE_OPERATION_TIMEDOUT: return "timeout";
    case CURLE_COULDNT_RESOLVE_HOST:
    case CURLE_COULDNT_CONNECT: return "unreachable";
    case CURLE_PARTIAL_FILE: return "cut";
    case CURLE_ABORTED_BY_CALLBACK: return "stopping";
    case CURLE_WRITE_ERROR: return "too-large";
    default: return "network";
  }
}

// `id` as one path segment, every byte but the unreserved ones percent-encoded, `/` as `%2F`.
std::string segment(const std::string& id) {
  std::string encoded;
  for (const unsigned char c : id) {
    if (std::isalnum(c) || c == '-' || c == '.' || c == '_' || c == '~') {
      encoded += static_cast<char>(c);
      continue;
    }
    constexpr char kHex[] = "0123456789ABCDEF";
    encoded += '%';
    encoded += kHex[c >> 4];
    encoded += kHex[c & 0x0f];
  }
  return encoded;
}

}

std::optional<RoadmapServiceAddress> RoadmapServiceAddress::from(const char* url, const char* secret) {
  const bool hasUrl = url && *url;
  const bool hasSecret = secret && *secret;
  if (!hasUrl && !hasSecret) return std::nullopt;
  if (!hasSecret) throw std::invalid_argument("ROADMAP_INTERNAL_SECRET is required with ROADMAP_INTERNAL_URL");
  if (!hasUrl) throw std::invalid_argument("ROADMAP_INTERNAL_URL is required with ROADMAP_INTERNAL_SECRET");

  const std::optional<std::string> origin = serviceOrigin(url);
  if (!origin) throw std::invalid_argument("ROADMAP_INTERNAL_URL must be an http or https origin, such as http://roadmap:8098");

  const std::string_view key(secret);
  if (std::any_of(key.begin(), key.end(), [](unsigned char c) { return c <= ' ' || c == 0x7f; }))
    throw std::invalid_argument("ROADMAP_INTERNAL_SECRET must hold no whitespace or control characters");
  return RoadmapServiceAddress{*origin, std::string(key)};
}

RoadmapDoorsClient::RoadmapDoorsClient(const RoadmapServiceAddress& address)
    : url_(normalizedOrigin(address.url)), secret_(address.secret) {}

DoorAnswer RoadmapDoorsClient::call(const OwedRoadmapCall& owed) {
  switch (owed.kind) {
    case CallKind::putAccount:
      return send("PUT", "/internal/accounts/" + segment(owed.target), owed.body, owed.deadlineMs());
    case CallKind::eraseAccount:
      return send("DELETE", "/internal/accounts/" + segment(owed.target), "", owed.deadlineMs());
    case CallKind::revokeCredential:
      return send("POST", "/internal/credentials/" + segment(owed.target) + "/revoke", "", owed.deadlineMs());
    case CallKind::plantSignupFork:
      return send("POST", "/internal/signup-forks", owed.body, owed.deadlineMs());
    case CallKind::releaseFence:
      return send("DELETE", "/internal/accounts/" + segment(owed.target) + "/fence", owed.body, owed.deadlineMs());
  }
  return DoorAnswer::unanswered("network");
}

DoorAnswer RoadmapDoorsClient::describe(const std::string& source) {
  Json::Value asked(Json::objectValue);
  asked["source"] = source;

  return send("POST", "/internal/signup-forks/describe", dump(asked), kDescribeDeadlineMs);
}

bool RoadmapDoorsClient::anyData(const UserId& account) {
  const DoorAnswer footprint =
      send("GET", "/internal/accounts/" + segment(account.str()) + "/footprint", "", kFootprintDeadlineMs);
  return holdsIn(footprint, "footprint");
}

LockedFootprint RoadmapDoorsClient::fenceUnlessHolding(const UserId& account, FenceOrder order) {
  const auto began = std::chrono::steady_clock::now();
  const DoorAnswer fence = send("POST", "/internal/accounts/" + segment(account.str()) + "/fence",
                                OwedRoadmapCall::fenceBody(order), kFenceDeadlineMs);
  char took[32];
  std::snprintf(took, sizeof took, "%.1f",
                std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - began).count());
  const std::string line =
      "roadmap call=fence-account order=" + std::to_string(order.value) + " answer=" + fence.word() + " outcome=";

  if (fence.status == 409 && fence.code() == "fence-superseded") {
    LOG_WARN << line << "superseded " << took << "ms";
    return LockedFootprint::superseded;
  }

  try {
    const bool holds = holdsIn(fence, "fence");
    LOG_INFO << line << (holds ? "holds" : "fenced") << " " << took << "ms";
    return holds ? LockedFootprint::holds : LockedFootprint::empty;
  } catch (const FootprintUnanswered&) {
    LOG_WARN << line << "unanswered " << took << "ms";
    throw;
  } catch (const std::runtime_error&) {
    LOG_ERROR << line << "failed " << took << "ms";
    throw;
  }
}

bool RoadmapDoorsClient::holdsIn(const DoorAnswer& answer, const std::string& door) {
  if (!answer.status)
    throw FootprintUnanswered("the roadmap service did not answer the " + door + ": " + answer.fault);
  if (answer.status == 503)
    throw FootprintUnanswered("the roadmap service is busy or stopping and did not answer the " + door);
  if (answer.status != 200)
    throw std::runtime_error("the roadmap service's " + door + " door answered " + answer.word() + ", not 200");

  Json::Value read;
  try {
    read = sync::parseJson(answer.body);
  } catch (const sync::JsonError&) {
    throw std::runtime_error("the roadmap service's " + door + " door answered 200 with no JSON object");
  }
  if (!read.isObject() || !read["holds"].isBool())
    throw std::runtime_error("the roadmap service's " + door + " door answered 200 with no boolean holds");
  return read["holds"].asBool();
}

DoorAnswer RoadmapDoorsClient::send(const char* method, const std::string& path, const std::string& body,
                                    long deadlineMs) const {
  if (stopping_) return DoorAnswer::unanswered("stopping");
  const auto handle = std::unique_ptr<CURL, decltype(&curl_easy_cleanup)>(curl_easy_init(), curl_easy_cleanup);
  if (!handle) return DoorAnswer::unanswered("network");
  const std::string url = url_ + path;

  curl_slist* lines = nullptr;
  lines = curl_slist_append(lines, ("Authorization: Bearer " + secret_).c_str());
  if (!body.empty()) lines = curl_slist_append(lines, "Content-Type: application/json");
  lines = curl_slist_append(lines, "Expect:");
  const auto headers = std::unique_ptr<curl_slist, decltype(&curl_slist_free_all)>(lines, curl_slist_free_all);

  std::string answer;
  curl_easy_setopt(handle.get(), CURLOPT_URL, url.c_str());
  curl_easy_setopt(handle.get(), CURLOPT_CUSTOMREQUEST, method);
  curl_easy_setopt(handle.get(), CURLOPT_HTTPHEADER, headers.get());
  if (!body.empty()) {
    curl_easy_setopt(handle.get(), CURLOPT_POSTFIELDS, body.data());
    curl_easy_setopt(handle.get(), CURLOPT_POSTFIELDSIZE_LARGE, static_cast<curl_off_t>(body.size()));
  }
  curl_easy_setopt(handle.get(), CURLOPT_CONNECTTIMEOUT_MS, std::min(kConnectMs, deadlineMs));
  curl_easy_setopt(handle.get(), CURLOPT_TIMEOUT_MS, deadlineMs);
  curl_easy_setopt(handle.get(), CURLOPT_NOSIGNAL, 1L);
  curl_easy_setopt(handle.get(), CURLOPT_NOPROGRESS, 0L);
  curl_easy_setopt(handle.get(), CURLOPT_XFERINFODATA, const_cast<std::atomic<bool>*>(&stopping_));
  curl_easy_setopt(handle.get(), CURLOPT_XFERINFOFUNCTION,
                   +[](void* stopping, curl_off_t, curl_off_t, curl_off_t, curl_off_t) -> int {
                     return static_cast<std::atomic<bool>*>(stopping)->load() ? 1 : 0;
                   });
  curl_easy_setopt(handle.get(), CURLOPT_WRITEDATA, &answer);
  curl_easy_setopt(handle.get(), CURLOPT_WRITEFUNCTION,
                   +[](char* data, std::size_t size, std::size_t count, void* into) -> std::size_t {
                     auto& kept = *static_cast<std::string*>(into);
                     const std::string_view bytes(data, size * count);
                     if (kept.size() + bytes.size() > kAnswerBytes) return 0;
                     kept.append(bytes);
                     return bytes.size();
                   });

  const CURLcode result = curl_easy_perform(handle.get());
  if (result != CURLE_OK) return DoorAnswer::unanswered(faultWord(result));

  long status = 0;
  curl_easy_getinfo(handle.get(), CURLINFO_RESPONSE_CODE, &status);
  return DoorAnswer::answered(static_cast<int>(status), answer);
}

}
