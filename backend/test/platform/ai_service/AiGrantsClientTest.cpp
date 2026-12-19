#include "platform/ai_service/AiGrantsClient.h"

#include "platform/adapters/json/JsonText.h"
#include "test/PlayedDoor.h"
#include "test/testing.h"

#include <algorithm>
#include <chrono>
#include <fstream>
#include <optional>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

using namespace wm;

namespace {

Json::Value fixtures() {
  std::ifstream file(std::string(WM_API_CONTRACT_DIR) + "/ai/wire/fixtures.json");
  Json::Value value;
  file >> value;
  return value;
}

// The refusal the fixtures pin for `code`, with its status.
std::string refusal(const Json::Value& fixture, const std::string& code) {
  for (const Json::Value& refused : fixture["refusals"])
    if (refused["body"]["code"].asString() == code) return PlayedDoor::reply(refused["status"].asInt(), refused["body"]);
  throw std::runtime_error("the fixtures pin no refusal " + code);
}

std::string outcomeOf(const GrantAnswer& answer) {
  switch (answer.outcome) {
    case GrantAnswer::Outcome::ok: return "ok " + answer.answer;
    case GrantAnswer::Outcome::replay: return "replay " + answer.answer;
    case GrantAnswer::Outcome::conflict: return "conflict " + answer.answer;
    case GrantAnswer::Outcome::notFound: return "notFound " + answer.answer;
    case GrantAnswer::Outcome::refused: return "refused " + answer.answer;
    case GrantAnswer::Outcome::unanswered: return "unanswered " + answer.answer;
  }
  return "?";
}

constexpr const char* kSecret = "funding-secret-0123456789abcdefghij";
constexpr const char* kVector = "e2b8f0a4-7c19-4d6e-a3f5-91c0d7b42e86";
constexpr const char* kUnknown = "6a1d2c3b-4e5f-4a6b-8c7d-9e0f1a2b3c4d";
}

TEST(ai_grants_client_funds_closes_and_reopens_as_the_contract_pins_under_the_funding_secret) {
  const Json::Value fixture = fixtures();
  const Json::Value& outcomes = fixture["grantOutcomes"];
  const Json::Value& fund = fixture["internalRequests"]["fund"];
  PlayedDoor door{{PlayedDoor::reply(200, outcomes[0]), PlayedDoor::reply(200, outcomes[1]),
                   PlayedDoor::reply(200, outcomes[2]), PlayedDoor::reply(200, outcomes[3]),
                   PlayedDoor::reply(200, outcomes[3])}};
  AiGrantsClient client{AiGrantsAddress{door.url() + "/", kSecret}};

  const std::vector<std::string> answers{
      outcomeOf(client.fund(kVector, UserId{fund["accountId"].asString()}, fund["period"]["start"].asInt64(),
                            fund["period"]["end"].asInt64())),
      outcomeOf(client.fund(kVector, UserId{fund["accountId"].asString()}, fund["period"]["start"].asInt64(),
                            fund["period"]["end"].asInt64())),
      outcomeOf(client.reopen(kVector)),
      outcomeOf(client.close(kUnknown, fixture["internalRequests"]["close"]["closedAt"].asInt64())),
      outcomeOf(client.reopen(kUnknown))};

  CHECK_EQ(answers, (std::vector<std::string>{"ok ok", "replay replay", "conflict conflict", "notFound not_found",
                                              "notFound not_found"}));
  const std::vector<PlayedDoor::Request> requests = door.requests();
  REQUIRE_EQ(requests.size(), std::size_t{5});
  const std::string vector = std::string("/internal/v1/grants/") + kVector, unknown = std::string("/internal/v1/grants/") + kUnknown;
  const std::vector<std::string> lines{"put " + vector + " http/1.1", "put " + vector + " http/1.1",
                                       "post " + vector + "/reopen http/1.1", "post " + unknown + "/close http/1.1",
                                       "post " + unknown + "/reopen http/1.1"};
  for (std::size_t at = 0; at < requests.size(); ++at) {
    CHECK_EQ(requests[at].head.substr(0, requests[at].head.find("\r\n")), lines[at]);
    CHECK(requests[at].head.find("\r\nauthorization: bearer " + std::string(kSecret) + "\r\n") != std::string::npos);
    CHECK(requests[at].head.find("\r\nhost: 127.0.0.1:") != std::string::npos);
  }
  CHECK(parseWhole(requests[0].body) == std::optional<Json::Value>{fund});
  CHECK(parseWhole(requests[1].body) == std::optional<Json::Value>{fund});
  CHECK(parseWhole(requests[3].body) == std::optional<Json::Value>{fixture["internalRequests"]["close"]});
  // Reopen has no body (fixtures: `"reopen": null`).
  CHECK(fixture["internalRequests"]["reopen"].isNull());
  CHECK_EQ(requests[2].body, std::string());
  CHECK(requests[2].head.find("\r\ncontent-length: 0") != std::string::npos);
  CHECK_EQ(requests[4].body, std::string());
}

TEST(ai_grants_client_reads_each_end_that_is_no_answer_as_a_bounded_word) {
  const Json::Value fixture = fixtures();
  Json::Value unknownWord(Json::objectValue);
  unknownWord["outcome"] = "funded";
  PlayedDoor door{{refusal(fixture, "pass_signature"), refusal(fixture, "invalid_request"),
                   refusal(fixture, "accounting_unavailable"), PlayedDoor::raw(200, "PRIVATE_BODY not json"),
                   PlayedDoor::reply(200, unknownWord), PlayedDoor::raw(502, "PRIVATE_BODY"), std::nullopt}};
  AiGrantsClient client{AiGrantsAddress{door.url(), kSecret}};

  std::vector<std::string> answers;
  for (int call = 0; call < 7; ++call) answers.push_back(outcomeOf(client.close(kVector, 1)));

  CHECK_EQ(answers, (std::vector<std::string>{"unanswered 401", "refused 400", "unanswered 503", "unanswered malformed",
                                              "unanswered malformed", "unanswered 502", "unanswered timeout"}));
  CHECK_EQ(door.requests().size(), std::size_t{7});
}

TEST(ai_grants_client_reads_a_door_that_is_not_listening_as_unreachable) {
  std::string url;
  {
    PlayedDoor gone{{}};
    url = gone.url();
  }
  AiGrantsClient client{AiGrantsAddress{url, kSecret}};
  CHECK_EQ(outcomeOf(client.fund(kVector, UserId{"account-vector"}, 1, 2)), std::string("unanswered unreachable"));
  CHECK_EQ(outcomeOf(AiGrantsClient{AiGrantsAddress{"http://ai-internal.invalid:8085", kSecret}}.reopen(kVector)),
           std::string("unanswered unreachable"));
}

TEST(ai_grants_address_is_both_variables_or_neither_an_origin_and_a_secret_and_never_names_a_value) {
  CHECK_FALSE(AiGrantsAddress::from(nullptr, nullptr).has_value());
  CHECK_FALSE(AiGrantsAddress::from("", "").has_value());
  std::vector<std::string> taken;
  for (const char* url : {"http://ai:8085", "http://ai:8085/", "HTTPS://Ai-Internal.example:443", "http://127.0.0.1:8194",
                          "http://[::1]:8085"})
    taken.push_back(AiGrantsAddress::from(url, kSecret)->url);
  CHECK_EQ(taken, (std::vector<std::string>{"http://ai:8085", "http://ai:8085", "https://Ai-Internal.example:443",
                                            "http://127.0.0.1:8194", "http://[::1]:8085"}));
  CHECK_EQ(AiGrantsAddress::from("http://ai:8085", kSecret)->secret, std::string(kSecret));

  std::vector<std::string> refused;
  for (const auto& [url, secret] : std::vector<std::pair<const char*, const char*>>{
           {"http://ai:8085", nullptr}, {"http://ai:8085", ""}, {nullptr, kSecret}, {"", kSecret}, {"ai:8085", kSecret},
           {"http://ai:8085 ", kSecret}, {" http://ai:8085", kSecret}, {"http://", kSecret}, {"ftp://ai:8085", kSecret},
           {"http://u:p@ai:8085", kSecret}, {"http://ai:8085/base/", kSecret}, {"http://ai:8085?x=1", kSecret},
           {"http://ai:8085#f", kSecret}, {"http://ai:0", kSecret}, {"http://ai:99999", kSecret}, {"http://ai:", kSecret},
           {"http://ai:8085", "   "}, {"http://ai:8085", "secret with spaces"}, {"http://ai:8085", "secret\r\nX-Injected: 1"}}) {
    try {
      AiGrantsAddress::from(url, secret);
      refused.push_back("started");
    } catch (const std::invalid_argument& missing) {
      refused.push_back(missing.what());
    }
  }
  const std::string origin = "AI_INTERNAL_URL must be an http or https origin";
  const std::string blank = "AI_FUNDING_SECRET must hold no whitespace or control characters";
  CHECK_EQ(refused, (std::vector<std::string>{
      "AI_FUNDING_SECRET is required with AI_INTERNAL_URL", "AI_FUNDING_SECRET is required with AI_INTERNAL_URL",
      "AI_INTERNAL_URL is required with AI_FUNDING_SECRET", "AI_INTERNAL_URL is required with AI_FUNDING_SECRET",
      origin, origin, origin, origin, origin, origin, origin, origin, origin, origin, origin, origin, blank, blank, blank}));
}

TEST(ai_grants_client_sends_nothing_for_a_reference_that_is_not_a_period_id) {
  PlayedDoor door{{}};
  AiGrantsClient client{AiGrantsAddress{door.url(), kSecret}};
  CHECK_EQ(outcomeOf(client.close("..", 1)), std::string("refused reference"));
  CHECK_EQ(outcomeOf(client.reopen("a/../../b?c#d")), std::string("refused reference"));
  CHECK_EQ(outcomeOf(client.fund("period-vector", UserId{"account-vector"}, 1, 2)), std::string("refused reference"));
  CHECK(door.requests().empty());
}

TEST(ai_grants_client_reads_a_repeated_key_as_malformed_and_a_cut_body_as_the_transport_failing) {
  PlayedDoor door{{PlayedDoor::raw(200, R"({"outcome":"conflict","outcome":"ok"})"),
                   PlayedDoor::raw(200, R"({"outcome":"ok"} x)"),
                   std::string("HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\n{\"outc")}};
  AiGrantsClient client{AiGrantsAddress{door.url(), kSecret}};
  std::vector<std::string> answers;
  for (int call = 0; call < 3; ++call) answers.push_back(outcomeOf(client.close(kVector, 1)));
  CHECK_EQ(answers, (std::vector<std::string>{"unanswered malformed", "unanswered malformed", "unanswered network"}));
}

TEST(ai_grants_client_stopped_ends_the_call_in_flight_at_once_and_sends_no_other) {
  PlayedDoor door{{std::nullopt}};
  AiGrantsClient client{AiGrantsAddress{door.url(), kSecret}};
  std::string answer;
  std::thread calling([&] { answer = outcomeOf(client.reopen(kVector)); });
  for (int waited = 0; waited < 200 && door.accepted() == 0; ++waited) std::this_thread::sleep_for(std::chrono::milliseconds(10));
  const auto began = std::chrono::steady_clock::now();
  client.stop();
  calling.join();
  CHECK(std::chrono::steady_clock::now() - began < std::chrono::seconds(3));
  CHECK_EQ(answer, std::string("unanswered stopping"));
  CHECK_EQ(outcomeOf(client.close(kVector, 1)), std::string("unanswered stopping"));
  CHECK_EQ(door.requests().size(), std::size_t{1});
}
