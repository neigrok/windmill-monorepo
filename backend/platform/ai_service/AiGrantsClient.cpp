#include "platform/ai_service/AiGrantsClient.h"

#include "platform/adapters/json/JsonText.h"

#include <curl/curl.h>
#include <json/json.h>

#include <algorithm>
#include <cctype>
#include <map>
#include <memory>
#include <sstream>
#include <stdexcept>
#include <string_view>

namespace wm {

namespace {

// No answer the door gives holds more than a word; a body past this is not one of its answers.
constexpr std::size_t kAnswerBytes = 64 * 1024;

const std::map<std::string, GrantAnswer::Outcome> kDoorWords{{"ok", GrantAnswer::Outcome::ok},
                                                             {"replay", GrantAnswer::Outcome::replay},
                                                             {"conflict", GrantAnswer::Outcome::conflict},
                                                             {"not_found", GrantAnswer::Outcome::notFound}};

// curl's verdict on a transfer that ended short, as a bounded word; a refused connection and an unknown name are alike.
std::string transportWord(CURLcode result) {
  switch (result) {
    case CURLE_OPERATION_TIMEDOUT: return "timeout";
    case CURLE_COULDNT_RESOLVE_HOST:
    case CURLE_COULDNT_CONNECT: return "unreachable";
    case CURLE_SSL_CONNECT_ERROR:
    case CURLE_PEER_FAILED_VERIFICATION:
    case CURLE_SSL_CERTPROBLEM:
    case CURLE_SSL_CIPHER: return "tls";
    case CURLE_ABORTED_BY_CALLBACK: return "stopping";
    default: return "network";
  }
}

// The answer's whole body as one object with one key of each name; anything else reads as none.
std::optional<Json::Value> strictObject(const std::string& text) {
  Json::CharReaderBuilder builder;
  Json::CharReaderBuilder::strictMode(&builder.settings_);
  Json::Value value;
  std::string errors;
  std::istringstream in(text);
  if (!Json::parseFromStream(builder, in, &value, &errors) || !value.isObject()) return std::nullopt;
  return value;
}

// An http(s) origin, scheme://host[:port] with at most one closing slash, lowered in its scheme; none for anything else.
std::optional<std::string> originOf(std::string_view url) {
  if (std::any_of(url.begin(), url.end(), [](unsigned char c) { return c <= ' ' || c == 0x7f; })) return std::nullopt;
  const std::size_t marker = url.find("://");
  if (marker == std::string_view::npos) return std::nullopt;
  std::string scheme(url.substr(0, marker));
  std::transform(scheme.begin(), scheme.end(), scheme.begin(), [](unsigned char c) { return std::tolower(c); });
  if (scheme != "http" && scheme != "https") return std::nullopt;
  std::string_view authority = url.substr(marker + 3);
  if (!authority.empty() && authority.back() == '/') authority.remove_suffix(1);
  if (authority.empty() || authority.find_first_of("/?#@\\") != std::string_view::npos) return std::nullopt;
  std::string_view host = authority;
  std::string_view port;
  const std::size_t bracket = authority.rfind(']');
  const std::size_t colon = authority.rfind(':');
  if (colon != std::string_view::npos && (bracket == std::string_view::npos || colon > bracket)) {
    host = authority.substr(0, colon);
    port = authority.substr(colon + 1);
    if (port.empty() || port.size() > 5 || !std::all_of(port.begin(), port.end(), [](char c) { return c >= '0' && c <= '9'; }) ||
        std::stoi(std::string(port)) < 1 || std::stoi(std::string(port)) > 65535)
      return std::nullopt;
  }
  const bool bracketed = host.size() > 2 && host.front() == '[' && host.back() == ']';
  const bool named = !host.empty() && std::all_of(host.begin(), host.end(), [](unsigned char c) {
    return std::isalnum(c) || c == '.' || c == '-';
  });
  if (!bracketed && !named) return std::nullopt;
  return scheme + "://" + std::string(authority);
}

}

std::optional<AiGrantsAddress> AiGrantsAddress::from(const char* url, const char* secret) {
  const bool hasUrl = url && *url;
  const bool hasSecret = secret && *secret;
  if (!hasUrl && !hasSecret) return std::nullopt;
  if (!hasSecret) throw std::invalid_argument("AI_FUNDING_SECRET is required with AI_INTERNAL_URL");
  if (!hasUrl) throw std::invalid_argument("AI_INTERNAL_URL is required with AI_FUNDING_SECRET");
  const std::optional<std::string> origin = originOf(url);
  if (!origin) throw std::invalid_argument("AI_INTERNAL_URL must be an http or https origin");
  const std::string_view key(secret);
  if (std::any_of(key.begin(), key.end(), [](unsigned char c) { return c <= ' ' || c == 0x7f; }))
    throw std::invalid_argument("AI_FUNDING_SECRET must hold no whitespace or control characters");
  return AiGrantsAddress{*origin, std::string(key)};
}

AiGrantsClient::AiGrantsClient(const AiGrantsAddress& address) : url_(address.url), secret_(address.secret) {
  while (!url_.empty() && url_.back() == '/') url_.pop_back();
}

GrantAnswer AiGrantsClient::fund(const std::string& reference, const UserId& account, std::int64_t startMs,
                                 std::int64_t endMs) {
  Json::Value body(Json::objectValue);
  body["accountId"] = account.str();
  body["plan"] = "one";
  body["period"]["start"] = Json::Int64(startMs);
  body["period"]["end"] = Json::Int64(endMs);
  return send("PUT", reference, "", dump(body));
}

GrantAnswer AiGrantsClient::close(const std::string& reference, std::int64_t closedAtMs) {
  Json::Value body(Json::objectValue);
  body["closedAt"] = Json::Int64(closedAtMs);
  return send("POST", reference, "/close", dump(body));
}

GrantAnswer AiGrantsClient::reopen(const std::string& reference) { return send("POST", reference, "/reopen", ""); }

GrantAnswer AiGrantsClient::send(const char* method, const std::string& reference, const std::string& suffix,
                                 const std::string& body) const {
  if (!isUuid(reference)) return {GrantAnswer::Outcome::refused, "reference"};
  if (stopping_) return {GrantAnswer::Outcome::unanswered, "stopping"};
  const auto handle = std::unique_ptr<CURL, decltype(&curl_easy_cleanup)>(curl_easy_init(), curl_easy_cleanup);
  if (!handle) return {GrantAnswer::Outcome::unanswered, "network"};
  const std::string url = url_ + "/internal/v1/grants/" + reference + suffix;

  curl_slist* lines = nullptr;
  for (const std::string& line : {"Authorization: Bearer " + secret_, std::string("Content-Type: application/json"),
                                  std::string("Accept: application/json"), std::string("Expect:")})
    lines = curl_slist_append(lines, line.c_str());
  const auto headers = std::unique_ptr<curl_slist, decltype(&curl_slist_free_all)>(lines, curl_slist_free_all);
  std::string answer;
  curl_easy_setopt(handle.get(), CURLOPT_URL, url.c_str());
  curl_easy_setopt(handle.get(), CURLOPT_CUSTOMREQUEST, method);
  curl_easy_setopt(handle.get(), CURLOPT_HTTPHEADER, headers.get());
  curl_easy_setopt(handle.get(), CURLOPT_POSTFIELDS, body.data());
  curl_easy_setopt(handle.get(), CURLOPT_POSTFIELDSIZE_LARGE, static_cast<curl_off_t>(body.size()));
  curl_easy_setopt(handle.get(), CURLOPT_CONNECTTIMEOUT, kConnectSeconds);
  curl_easy_setopt(handle.get(), CURLOPT_TIMEOUT, kTimeoutSeconds);
  curl_easy_setopt(handle.get(), CURLOPT_NOSIGNAL, 1L);
  curl_easy_setopt(handle.get(), CURLOPT_NOPROGRESS, 0L);
  curl_easy_setopt(handle.get(), CURLOPT_XFERINFODATA, const_cast<std::atomic<bool>*>(&stopping_));
  curl_easy_setopt(handle.get(), CURLOPT_XFERINFOFUNCTION,
                   +[](void* stopping, curl_off_t, curl_off_t, curl_off_t, curl_off_t) -> int {
                     return static_cast<std::atomic<bool>*>(stopping)->load() ? 1 : 0;
                   });
  curl_easy_setopt(handle.get(), CURLOPT_WRITEDATA, &answer);
  curl_easy_setopt(handle.get(), CURLOPT_WRITEFUNCTION, +[](char* data, std::size_t size, std::size_t count, void* into) -> std::size_t {
    auto& kept = *static_cast<std::string*>(into);
    const std::string_view bytes(data, size * count);
    if (kept.size() + bytes.size() > kAnswerBytes) return 0;
    kept.append(bytes);
    return bytes.size();
  });
  const CURLcode result = curl_easy_perform(handle.get());
  long status = 0;
  curl_easy_getinfo(handle.get(), CURLINFO_RESPONSE_CODE, &status);

  // Every answer the door describes is a 200 naming its outcome (§6.5); a 400 is a request it could not take.
  if (status == 0 || result == CURLE_OPERATION_TIMEDOUT || result == CURLE_ABORTED_BY_CALLBACK)
    return {GrantAnswer::Outcome::unanswered, transportWord(result)};
  if (status == 400) return {GrantAnswer::Outcome::refused, "400"};
  if (status != 200) return {GrantAnswer::Outcome::unanswered, std::to_string(status)};
  if (result == CURLE_WRITE_ERROR) return {GrantAnswer::Outcome::unanswered, "malformed"};
  if (result != CURLE_OK) return {GrantAnswer::Outcome::unanswered, transportWord(result)};
  const std::optional<Json::Value> parsed = strictObject(answer);
  if (!parsed || !(*parsed)["outcome"].isString()) return {GrantAnswer::Outcome::unanswered, "malformed"};
  const auto word = kDoorWords.find((*parsed)["outcome"].asString());
  if (word == kDoorWords.end()) return {GrantAnswer::Outcome::unanswered, "malformed"};
  return {word->second, word->first};
}

}
