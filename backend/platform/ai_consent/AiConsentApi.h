#pragma once

#include "platform/ai_consent/AiConsent.h"
#include "platform/ai_consent/AnswerAiFeature.h"
#include "platform/application/AuthService.h"

#include <drogon/HttpRequest.h>
#include <drogon/HttpResponse.h>
#include <json/value.h>

#include <functional>
#include <memory>
#include <optional>
#include <string>

namespace wm {

// The body of a PUT: the answer a person gave, or the sentence a body that holds none is refused with.
struct AiAnswerIn {
  std::optional<FeatureAnswer> answer;
  std::string refusal;

  static AiAnswerIn parse(const std::shared_ptr<Json::Value>& body);
};

// The account's answers as both doors reply them: every feature, an unasked one with a null `answeredAt`.
struct AiConsentOut {
  Json::Value body;

  explicit AiConsentOut(const AiConsent& consent);
};

// The account's answers to the asks before Coach, Talk and Echoes use an AI service (AUTH.md, AI services), read and
// answered by the signed-in person. Every reply is the account's answers whole, so a device adopts what the server holds.
class AiConsentApi {
public:
  using Reply = std::function<void(const drogon::HttpResponsePtr&)>;

  AiConsentApi(std::shared_ptr<AuthService> auth, std::shared_ptr<AiConsentRepository> consent,
               std::shared_ptr<AnswerAiFeature> answering)
      : auth_(std::move(auth)), consent_(std::move(consent)), answering_(std::move(answering)) {}

  // GET /v1/me/ai-services
  void get(const drogon::HttpRequestPtr& request, Reply&& reply);

  // PUT /v1/me/ai-services/{feature}: an answer of on or off, the last one given winning. One that changes nothing
  // completes `unchanged` and answers what stands.
  void put(const drogon::HttpRequestPtr& request, Reply&& reply, const std::string& feature);

private:
  std::shared_ptr<AuthService> auth_;
  std::shared_ptr<AiConsentRepository> consent_;
  std::shared_ptr<AnswerAiFeature> answering_;
};

}
