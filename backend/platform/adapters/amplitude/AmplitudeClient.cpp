#include "platform/adapters/amplitude/AmplitudeClient.h"

#include "platform/adapters/http/VendorCall.h"
#include "platform/application/WriteObservation.h"
#include <stdexcept>

#include <drogon/HttpClient.h>
#include <drogon/HttpRequest.h>
#include <drogon/HttpResponse.h>

#include <json/json.h>

#include <algorithm>
#include <charconv>
#include <memory>
#include <utility>

namespace wm {

namespace {
// The props were validated + stored as compact JSON text at the edge; parse them back into an
// object for event_properties. A parse failure drops the properties, never the event.
Json::Value propsObject(const std::string& props) {
  Json::CharReaderBuilder builder;
  const std::unique_ptr<Json::CharReader> reader(builder.newCharReader());
  Json::Value parsed;
  std::string errors;
  if (reader->parse(props.data(), props.data() + props.size(), &parsed, &errors) && parsed.isObject())
    return parsed;
  return Json::Value(Json::objectValue);
}

struct DeliveryCompletion {
  explicit DeliveryCompletion(std::function<void(ForwardOutcome)> callback) : callback_(std::move(callback)) {}
  ~DeliveryCompletion() { finish(ForwardOutcome::TransientFailure); }

  void finish(ForwardOutcome outcome) {
    if (done_.exchange(true) || !callback_) return;
    try {
      callback_(outcome);
    } catch (...) {
    }
  }

private:
  std::function<void(ForwardOutcome)> callback_;
  std::atomic<bool> done_{false};
};

std::string baseUrl(const std::string& host) {
  if (host.rfind("http://", 0) == 0 || host.rfind("https://", 0) == 0) return host;
  return "https://" + host;
}

void sendBatch(const drogon::HttpClientPtr& client, const drogon::HttpRequestPtr& request,
                const std::shared_ptr<FailureReporter>& failures, int attemptsLeft,
                const AmplitudeTiming& timing,
                const std::shared_ptr<WriteObservation>& observation,
                const std::shared_ptr<DeliveryCompletion>& completion) {
  VendorCall call("amplitude", "forward");
  client->sendRequest(request,
      [client, request, failures, attemptsLeft, timing, call, observation, completion](
          drogon::ReqResult result, const drogon::HttpResponsePtr& response) mutable {
        WriteContext context(*observation);
        if (call.succeeded(result, response)) {
          observation->finish();
          completion->finish(ForwardOutcome::Delivered);
          return;
        }
        const int status = response ? static_cast<int>(response->getStatusCode()) : 0;
        const bool transient = result != drogon::ReqResult::Ok || !response ||
                               status == 429 || status >= 500;
        if (transient && attemptsLeft > 1) {
          double delay = static_cast<double>(timing.attempts + 1 - attemptsLeft) * timing.retryBaseSeconds;
          if (response) {
            const std::string& header = response->getHeader("retry-after");
            int seconds = 0;
            const auto parsed = std::from_chars(header.data(), header.data() + header.size(), seconds);
            if (parsed.ec == std::errc{} && parsed.ptr == header.data() + header.size() && seconds >= 0)
              delay = std::min(seconds, 30);
          }
          client->getLoop()->runAfter(delay,
              [client, request, failures, attemptsLeft, timing, observation, completion] {
                sendBatch(client, request, failures, attemptsLeft - 1, timing, observation, completion);
              });
          return;
        }
        if (status >= 400 && status < 500) {
          observation->finish(status == 429 ? "rate_limited" : "http_" + std::to_string(status));
          completion->finish(status == 429 ? ForwardOutcome::TransientFailure : ForwardOutcome::Rejected);
          return;
        }
        observation->fail(std::runtime_error("Amplitude delivery failed"));
        completion->finish(ForwardOutcome::TransientFailure);
      }, timing.timeoutSeconds);
}
}

AmplitudeClient::AmplitudeClient(std::string apiKey, std::string host,
                                  std::shared_ptr<FailureReporter> failures,
                                  AmplitudeTiming timing)
    : apiKey_(std::move(apiKey)), host_(std::move(host)), failures_(std::move(failures)), timing_(timing) {
  if (timing_.attempts < 1) timing_.attempts = 1;
  loop_.run();
}

Json::Value amplitudeEvents(const std::string& sessionKey, const std::optional<UserId>& user,
                            const std::vector<FunnelEvent>& events, const std::string& idSeed) {
  Json::Value out(Json::arrayValue);
  int index = 0;
  for (const FunnelEvent& event : events) {
    Json::Value item(Json::objectValue);
    // Amplitude needs a device_id OR a user_id. A client's session key is always present; a server event told under its
    // account alone has none.
    if (!sessionKey.empty()) item["device_id"] = sessionKey;
    if (user) item["user_id"] = user->str();
    item["event_type"] = event.name;
    item["time"] = static_cast<Json::Int64>(event.clientMs);
    item["event_properties"] = propsObject(event.props);
    const Json::Value platform = item["event_properties"].get("platform", Json::Value());
    if (platform == "android") item["platform"] = "Android";
    if (platform == "ios") item["platform"] = "iOS";
    if (platform == "web") item["platform"] = "Web";
    // A stable insert_id lets Amplitude drop a retried batch as a duplicate. Name + batch index keep
    // two events sharing a session and a millisecond from colliding.
    item["insert_id"] = sessionKey + ":" + idSeed + ":" + std::to_string(event.clientMs) + ":" +
                        event.name + ":" + std::to_string(index++);
    if (!event.id.empty()) item["insert_id"] = sessionKey.empty() ? event.id : sessionKey + ":" + event.id;
    out.append(std::move(item));
  }
  return out;
}

void AmplitudeClient::forward(const std::string& sessionKey, const std::optional<UserId>& user,
                              const std::vector<FunnelEvent>& events, const std::string& idSeed) {
  forwardWithCallback(sessionKey, user, events, {}, idSeed);
}

void AmplitudeClient::forwardWithCallback(const std::string& sessionKey, const std::optional<UserId>& user,
                                          const std::vector<FunnelEvent>& events,
                                          std::function<void(ForwardOutcome)> onComplete, const std::string& idSeed) {
  auto completion = std::make_shared<DeliveryCompletion>(std::move(onComplete));
  if (apiKey_.empty() || events.empty() || stopping_.load()) {
    completion->finish(ForwardOutcome::TransientFailure);
    return;
  }
  auto observation = std::make_shared<WriteObservation>("amplitude.forward", "platform", "background",
                                                        freshWriteRequestId(), failures_.get());

  // The events are already stored: a forward that cannot even be sent fails this observation, never its caller.
  try {
    Json::Value payload(Json::objectValue);
    payload["api_key"] = apiKey_;
    payload["options"]["min_id_length"] = 1;
    payload["events"] = amplitudeEvents(sessionKey, user, events, idSeed);

    Json::StreamWriterBuilder builder;
    builder["indentation"] = "";
    const std::string body = Json::writeString(builder, payload);

    auto client = drogon::HttpClient::newHttpClient(baseUrl(host_), loop_.getLoop());
    auto req = drogon::HttpRequest::newHttpRequest();
    req->setMethod(drogon::Post);
    req->setPath("/2/httpapi");
    req->setContentTypeCode(drogon::CT_APPLICATION_JSON);
    req->setBody(body);
    sendBatch(client, req, failures_, timing_.attempts, timing_, observation, completion);
  } catch (const std::exception& error) {
    observation->fail(error);
    completion->finish(ForwardOutcome::TransientFailure);
  }
}

}
