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

// A PUT's body: the answer a person gave, or the sentence a body that holds none is refused with.
struct AiAnswerIn {
  std::optional<FeatureAnswer> answer;
  std::string refusal;

  static AiAnswerIn parse(const std::shared_ptr<Json::Value>& body);
};

// Every feature with its answer, an unasked one with a null `answeredAt`.
struct AiConsentOut {
  Json::Value body;

  explicit AiConsentOut(const AiConsent& consent);
};

// `GET /v1/me/ai-services` and `PUT /v1/me/ai-services/{feature}` (AUTH.md, AI services), each answering the whole set.
class AiConsentApi {
public:
  using Reply = std::function<void(const drogon::HttpResponsePtr&)>;

  AiConsentApi(std::shared_ptr<AuthService> auth, std::shared_ptr<AiConsentRepository> consent,
               std::shared_ptr<AnswerAiFeature> answering)
      : auth_(std::move(auth)), consent_(std::move(consent)), answering_(std::move(answering)) {}

  void get(const drogon::HttpRequestPtr& request, Reply&& reply);
  void put(const drogon::HttpRequestPtr& request, Reply&& reply, const std::string& feature);

private:
  std::shared_ptr<AuthService> auth_;
  std::shared_ptr<AiConsentRepository> consent_;
  std::shared_ptr<AnswerAiFeature> answering_;
};

}
