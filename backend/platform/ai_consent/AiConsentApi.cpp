#include "platform/ai_consent/AiConsentApi.h"

#include "platform/adapters/http/Caller.h"
#include "platform/adapters/http/JsonReply.h"
#include "platform/application/WriteObservation.h"

#include <cstdint>
#include <string>
#include <utility>

namespace wm {

namespace {

// Times a JSON number holds exactly, so a device written in JavaScript reads back the time it sent.
constexpr std::uint64_t kExactMsBound = 1ULL << 53;

// What a PUT's line names the answer by, beside its outcome.
const WriteMetadataField kFeatureLabel{"feature", {"coach", "talk", "echoes"}};
const WriteMetadataField kAnswerLabel{"answer", {"on", "off"}};

// Every reply is the caller's own answers or a refusal of them, so none is stored on the way.
AiConsentApi::Reply unstored(AiConsentApi::Reply reply) {
  return [reply = std::move(reply)](const drogon::HttpResponsePtr& response) {
    response->addHeader("Cache-Control", "no-store");
    reply(response);
  };
}

// The refusal of a path naming no feature, listing the ones there are.
std::string unknownFeature() {
  std::string named;
  for (std::size_t i = 0; i < kAiFeatures.size(); ++i) {
    if (i > 0) named += i + 1 == kAiFeatures.size() ? " and " : ", ";
    named += aiFeatureName(kAiFeatures[i]);
  }
  return "no such AI feature: the features are " + named;
}

}

AiAnswerIn AiAnswerIn::parse(const std::shared_ptr<Json::Value>& body) {
  if (!body || !body->isObject()) return {std::nullopt, "send a JSON object of answer and answeredAt"};
  const Json::Value& fields = *body;

  const Json::Value& answer = fields["answer"];
  const std::optional<AiAnswer> given = answer.isString() ? parseAiAnswer(answer.asString()) : std::nullopt;
  if (!given && answer.isString() && answer.asString() == "unasked")
    return {std::nullopt, "unasked is no answer: answer must be on or off"};
  if (!given) return {std::nullopt, "answer must be on or off"};

  const Json::Value& answeredAt = fields["answeredAt"];
  const bool whole = answeredAt.type() == Json::intValue || answeredAt.type() == Json::uintValue;
  if (!whole || !answeredAt.isUInt64() || answeredAt.asUInt64() == 0 || answeredAt.asUInt64() >= kExactMsBound)
    return {std::nullopt, "answeredAt must be a whole number of epoch milliseconds above 0 and below 2^53"};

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
  const std::optional<UserId> caller = SentCaller::of(request, *auth_).account();
  if (!caller) {
    answer(error(drogon::k401Unauthorized, "sign in to read your AI services", "unauthenticated"));
    return;
  }

  answer(jsonResponse(AiConsentOut{consent_->load(*caller)}.body));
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
    answer(error(drogon::k404NotFound, unknownFeature(), "unknown-feature"));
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
