#include "platform/ai_consent/AiConsentApi.h"

#include "platform/adapters/http/Caller.h"
#include "platform/adapters/http/JsonReply.h"
#include "platform/adapters/json/JsonText.h"
#include "platform/application/WriteObservation.h"

#include <exception>
#include <string>
#include <utility>
#include <vector>

namespace wm {

namespace {

// Times a JSON number holds exactly, so a device written in JavaScript reads back the time it sent.
constexpr UnixMs kExactMsBound = 1ULL << 53;

const WriteMetadataField kFeatureLabel{"feature", [] {
  std::vector<std::string_view> features;
  for (const AiFeature feature : kAiFeatures) features.push_back(aiFeatureName(feature));
  return features;
}()};

const WriteMetadataField kAnswerLabel{"answer", [] {
  std::vector<std::string_view> answers;
  for (const AiAnswer answer : kAiAnswers) answers.push_back(aiAnswerName(answer));
  return answers;
}()};

// Every reply is the caller's own answers or a refusal of them, so none is stored on the way.
AiConsentApi::Reply unstored(AiConsentApi::Reply reply) {
  return [reply = std::move(reply)](const drogon::HttpResponsePtr& response) {
    response->addHeader("Cache-Control", "no-store");
    reply(response);
  };
}

}

AiAnswerIn AiAnswerIn::parse(const std::shared_ptr<Json::Value>& body) {
  if (!body) return {std::nullopt, "send a JSON object of answer and answeredAt: the body is no JSON"};
  if (!body->isObject()) return {std::nullopt, "send a JSON object of answer and answeredAt, not " + dump(*body)};
  const Json::Value& fields = *body;

  const Json::Value& answer = fields["answer"];
  const std::optional<AiAnswer> given = answer.isString() ? parseAiAnswer(answer.asString()) : std::nullopt;
  if (!given && answer.isString() && answer.asString() == "unasked")
    return {std::nullopt, "unasked is no answer: answer must be on or off"};
  if (!given) return {std::nullopt, "answer must be on or off, not " + dump(answer)};

  const Json::Value& answeredAt = fields["answeredAt"];
  const bool whole = answeredAt.type() == Json::intValue || answeredAt.type() == Json::uintValue;
  if (!whole || !answeredAt.isUInt64() || answeredAt.asUInt64() == 0 || answeredAt.asUInt64() >= kExactMsBound)
    return {std::nullopt,
            "answeredAt must be a whole number of epoch milliseconds above 0 and below 2^53, not " + dump(answeredAt)};

  return {FeatureAnswer{*given, answeredAt.asUInt64()}, ""};
}

AiConsentOut::AiConsentOut(const AiConsent& consent) : body(Json::objectValue) {
  for (const AiFeature feature : kAiFeatures) {
    const std::optional<FeatureAnswer> answer = consent.answer(feature);
    Json::Value entry(Json::objectValue);
    entry["answer"] = answer ? std::string(aiAnswerName(answer->answer)) : std::string("unasked");
    entry["answeredAt"] = answer ? Json::Value(static_cast<Json::UInt64>(answer->answeredAtMs)) : Json::Value();
    body[std::string(aiFeatureName(feature))] = entry;
  }
}

void AiConsentApi::get(const drogon::HttpRequestPtr& request, Reply&& reply) {
  const Reply answer = unstored(std::move(reply));
  WriteObservation observation{"ai.consent.read", "platform", "rest"};
  WriteContext context{observation};
  try {
    const std::optional<UserId> caller = SentCaller::of(request, *auth_).account();
    if (!caller) {
      observation.skip();
      answer(error(drogon::k401Unauthorized, "sign in to read your AI services", "unauthenticated"));
      return;
    }

    const AiConsent consent = consent_->load(*caller);
    observation.skip();
    answer(jsonResponse(AiConsentOut{consent}.body));
  } catch (const std::exception& failure) {
    observation.fail(failure);
    answer(error(drogon::k503ServiceUnavailable, "your AI services could not be read", "ai-services-unavailable"));
  }
}

void AiConsentApi::put(const drogon::HttpRequestPtr& request, Reply&& reply, const std::string& feature) {
  const Reply answer = unstored(std::move(reply));
  const std::optional<UserId> caller = SentCaller::of(request, *auth_).account();
  if (!caller) {
    answer(error(drogon::k401Unauthorized, "sign in to answer for your AI services", "unauthenticated"));
    return;
  }

  const std::optional<AiFeature> asked = parseAiFeature(feature);
  if (!asked) {
    std::string features;
    for (std::size_t i = 0; i < kAiFeatures.size(); ++i) {
      if (i > 0) features += i + 1 == kAiFeatures.size() ? " and " : ", ";
      features += aiFeatureName(kAiFeatures[i]);
    }
    answer(error(drogon::k404NotFound, "no AI feature is named " + feature + ": the features are " + features,
                 "unknown-feature"));
    return;
  }

  const AiAnswerIn given = AiAnswerIn::parse(request->getJsonObject());
  if (!given.answer) {
    answer(error(drogon::k400BadRequest, given.refusal, "malformed"));
    return;
  }

  labelCurrentWrite(kFeatureLabel, std::string(aiFeatureName(*asked)));
  labelCurrentWrite(kAnswerLabel, std::string(aiAnswerName(given.answer->answer)));
  const AnsweredConsent answered = answering_->run(*caller, *asked, *given.answer);
  if (!answered.changed) finishCurrentWriteUnchanged();

  answer(jsonResponse(AiConsentOut{answered.consent}.body));
}

}
