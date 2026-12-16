#include "platform/ai_consent/AiConsentApi.h"

#include "platform/adapters/http/WriteRoutes.h"
#include "test/DrogonLoopback.h"
#include "test/platform/Fakes.h"
#include "test/platform/ai_consent/FakeAiConsent.h"
#include "test/testing.h"

#include <functional>
#include <map>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

using namespace wm;
using namespace wm::fake;

namespace {

// Every account that turned the watched feature on, in order.
struct TurnedOn : AiConsentWatcher {
  std::vector<std::string> accounts;
  void turnedOn(const UserId& account) override { accounts.push_back(account.str()); }
};

// Answers no read: the store is down.
struct UnreadableConsent : AiConsentRepository {
  AiConsent load(const UserId&) override { throw std::runtime_error("ai_consent is unreachable"); }
  bool save(const UserId&, AiFeature, const FeatureAnswer&, UnixMs) override { return false; }
  std::vector<UserId> turnedOnSince(AiFeature, UnixMs) override { return {}; }
};

// The door over a signed-in session `valid-account`, the answers in memory and a clock at 1,800,000,000,000.
struct ConsentHarness {
  FakeAuthRepository accounts;
  FakeEmail email;
  FakeTokens tokens;
  FakeClock clock;
  FakeAccountFootprint footprint;
  FakeSessionRevocations revocations;
  std::shared_ptr<AuthService> auth =
      std::make_shared<AuthService>(accounts, email, tokens, clock, footprint, revocations, "https://windmill.works");
  std::shared_ptr<FakeAiConsent> consent = std::make_shared<FakeAiConsent>();
  TurnedOn echoes;
  TurnedOn talk;
  AiConsentApi api{auth, consent,
                   std::make_shared<AnswerAiFeature>(
                       *consent,
                       std::map<AiFeature, std::reference_wrapper<AiConsentWatcher>>{{AiFeature::echoes, echoes},
                                                                                       {AiFeature::talk, talk}},
                       clock)};
  wm::test::DrogonLoopback::Connection wire;
  std::vector<WriteCompletion> lines;

  ConsentHarness() {
    clock.now = 1'800'000'000'000;
    const User account{UserId{"55555555-5555-4555-8555-555555555555"}, Email{"consent@example.test"}, "Consent", {}};
    accounts.usersById[account.id.str()] = account;
    accounts.insertSession(tokens.digestOf("valid-account"), account.id, clock.now + 1'000'000, "", clock.now);
    installWriteSink([this](const WriteCompletion& line) { lines.push_back(line); });
  }
  ~ConsentHarness() { installWriteSink({}); }

  // The status, Cache-Control and body of a GET to `door`.
  std::string get(AiConsentApi& door, const std::string& credentials) {
    const auto request = wire.exchange("GET /v1/me/ai-services HTTP/1.1\r\nHost: localhost\r\n" + credentials + "\r\n").request;
    drogon::HttpResponsePtr response;
    door.get(request, [&](const drogon::HttpResponsePtr& value) { response = value; });
    return shown(response);
  }

  // The status, Cache-Control and body of a PUT, through the write route main.cpp registers.
  std::string put(const std::string& feature, const std::string& body, const std::string& credentials) {
    const auto request = wire.exchange("PUT /v1/me/ai-services/" + feature + " HTTP/1.1\r\nHost: localhost\r\n"
                                       "Content-Type: application/json\r\nContent-Length: " + std::to_string(body.size()) +
                                       "\r\n" + credentials + "\r\n" + body).request;
    const WriteRoute route{"/v1/me/ai-services/{feature}", "ai.consent.answer", "platform", "rest", {drogon::Put}};
    auto handler = [this](const drogon::HttpRequestPtr& incoming, WriteHttpCallback&& reply, const std::string& named) {
      api.put(incoming, std::move(reply), named);
    };
    drogon::HttpResponsePtr response;
    detail::ObservedHttpHandler<decltype(&decltype(handler)::operator())>::wrap(route, handler)(
        request, [&](const drogon::HttpResponsePtr& value) { response = value; }, feature);
    return shown(response);
  }

  // Each line of the door's own: its operation, outcome and labels; a session's refresh writes lines of its own beside.
  std::string written() const {
    std::string shown;
    for (const WriteCompletion& line : lines) {
      if (!line.operation.starts_with("ai.consent.")) continue;
      const auto feature = line.metadata.find("feature");
      const auto answer = line.metadata.find("answer");
      shown += line.operation + " " + line.outcome + " " + (feature == line.metadata.end() ? "-" : feature->second) + " " +
               (answer == line.metadata.end() ? "-" : answer->second) + "\n";
    }
    return shown;
  }

  static std::string shown(const drogon::HttpResponsePtr& response) {
    return std::to_string(response->getStatusCode()) + " " + std::string(response->getHeader("cache-control")) + " " +
           std::string(response->getBody());
  }
};

}

TEST(ai_services_door_keeps_the_last_answer_given_and_wakes_echoes_only_when_turned_on) {
  ConsentHarness harness;
  const std::string session = "Authorization: Bearer valid-account\r\n";

  const std::string unasked = harness.get(harness.api, session);
  const std::string turnedOn = harness.put("echoes", R"({"answer":"on","answeredAt":1799999990000})", session);
  const std::string older = harness.put("echoes", R"({"answer":"off","answeredAt":1799999980000})", session);
  const std::string turnedOff = harness.put("echoes", R"({"answer":"off","answeredAt":1799999995000})", session);
  const std::string turnedOnAgain = harness.put("echoes", R"({"answer":"on","answeredAt":1799999996000})", session);
  const std::string aheadOfTheClock = harness.put("talk", R"({"answer":"on","answeredAt":1800000300001})", session);
  const std::string answered = harness.get(harness.api, session);

  CHECK_EQ(unasked, std::string(R"(200 no-store {"coach":{"answer":"unasked","answeredAt":null},)"
                                R"("echoes":{"answer":"unasked","answeredAt":null},"talk":{"answer":"unasked","answeredAt":null}})"));
  CHECK_EQ(turnedOn, std::string(R"(200 no-store {"coach":{"answer":"unasked","answeredAt":null},)"
                                 R"("echoes":{"answer":"on","answeredAt":1799999990000},"talk":{"answer":"unasked","answeredAt":null}})"));
  CHECK_EQ(older, turnedOn);
  CHECK_EQ(turnedOff, std::string(R"(200 no-store {"coach":{"answer":"unasked","answeredAt":null},)"
                                  R"("echoes":{"answer":"off","answeredAt":1799999995000},"talk":{"answer":"unasked","answeredAt":null}})"));
  CHECK_EQ(turnedOnAgain, std::string(R"(200 no-store {"coach":{"answer":"unasked","answeredAt":null},)"
                                      R"("echoes":{"answer":"on","answeredAt":1799999996000},"talk":{"answer":"unasked","answeredAt":null}})"));
  CHECK_EQ(aheadOfTheClock, std::string(R"(200 no-store {"coach":{"answer":"unasked","answeredAt":null},)"
                                        R"("echoes":{"answer":"on","answeredAt":1799999996000},"talk":{"answer":"on","answeredAt":1800000000000}})"));
  CHECK_EQ(answered, aheadOfTheClock);

  CHECK_EQ(harness.echoes.accounts, (std::vector<std::string>{"55555555-5555-4555-8555-555555555555",
                                                               "55555555-5555-4555-8555-555555555555"}));
  CHECK_EQ(harness.talk.accounts, std::vector<std::string>{"55555555-5555-4555-8555-555555555555"});
  CHECK_EQ(harness.written(), std::string("ai.consent.answer ok echoes on\n"
                                          "ai.consent.answer unchanged echoes off\n"
                                          "ai.consent.answer ok echoes off\n"
                                          "ai.consent.answer ok echoes on\n"
                                          "ai.consent.answer ok talk on\n"));
}

TEST(ai_services_door_refuses_a_signed_out_caller_an_unknown_feature_and_an_answer_it_cannot_read) {
  ConsentHarness harness;
  const std::string session = "Authorization: Bearer valid-account\r\n";

  const std::vector<std::string> replies{
      harness.get(harness.api, ""),
      harness.put("echoes", R"({"answer":"on","answeredAt":1})", ""),
      harness.put("journal", R"({"answer":"on","answeredAt":1})", session),
      harness.put("echoes", "[]", session),
      harness.put("echoes", "answer=on", session),
      harness.put("echoes", R"({"answer":"unasked","answeredAt":1})", session),
      harness.put("echoes", R"({"answer":true,"answeredAt":1})", session),
      harness.put("echoes", R"({"answeredAt":1})", session),
      harness.put("echoes", R"({"answer":"on","answeredAt":0})", session),
      harness.put("echoes", R"({"answer":"on","answeredAt":1.5})", session),
      harness.put("echoes", R"({"answer":"on","answeredAt":"1799999990000"})", session),
      harness.put("echoes", R"({"answer":"on","answeredAt":9007199254740992})", session),
  };

  const std::string at = "answeredAt must be a whole number of epoch milliseconds above 0 and below 2^53, not ";
  CHECK_EQ(replies, (std::vector<std::string>{
      R"(401 no-store {"code":"unauthenticated","error":"sign in to read your AI services"})",
      R"(401 no-store {"code":"unauthenticated","error":"sign in to answer for your AI services"})",
      R"(404 no-store {"code":"unknown-feature","error":"no AI feature is named journal: the features are coach, talk and echoes"})",
      R"(400 no-store {"code":"malformed","error":"send a JSON object of answer and answeredAt, not []"})",
      R"(400 no-store {"code":"malformed","error":"send a JSON object of answer and answeredAt: the body is no JSON"})",
      R"(400 no-store {"code":"malformed","error":"unasked is no answer: answer must be on or off"})",
      R"(400 no-store {"code":"malformed","error":"answer must be on or off, not true"})",
      R"(400 no-store {"code":"malformed","error":"answer must be on or off, not null"})",
      R"(400 no-store {"code":"malformed","error":")" + at + R"(0"})",
      R"(400 no-store {"code":"malformed","error":")" + at + R"(1.5"})",
      R"(400 no-store {"code":"malformed","error":")" + at + R"(\"1799999990000\""})",
      R"(400 no-store {"code":"malformed","error":")" + at + R"(9007199254740992"})",
  }));

  CHECK(harness.consent->rows.empty());
  CHECK(harness.echoes.accounts.empty());
  CHECK_EQ(harness.written(), std::string("ai.consent.answer unauthenticated - -\n"
                                          "ai.consent.answer unknown-feature - -\n"
                                          "ai.consent.answer malformed - -\n"
                                          "ai.consent.answer malformed - -\n"
                                          "ai.consent.answer malformed - -\n"
                                          "ai.consent.answer malformed - -\n"
                                          "ai.consent.answer malformed - -\n"
                                          "ai.consent.answer malformed - -\n"
                                          "ai.consent.answer malformed - -\n"
                                          "ai.consent.answer malformed - -\n"
                                          "ai.consent.answer malformed - -\n"));
}

TEST(ai_services_door_answers_a_read_the_store_could_not_serve_with_503_and_a_failed_line) {
  ConsentHarness harness;
  AiConsentApi unreadable{harness.auth, std::make_shared<UnreadableConsent>(), nullptr};

  const std::string reply = harness.get(unreadable, "Authorization: Bearer valid-account\r\n");

  CHECK_EQ(reply, std::string(R"(503 no-store {"code":"ai-services-unavailable","error":"your AI services could not be read"})"));
  CHECK_EQ(harness.written(), std::string("ai.consent.read failed - -\n"));
}
