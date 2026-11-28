#include "platform/ai_service/AiGrantsClient.h"

#include "platform/adapters/json/JsonText.h"
#include "test/testing.h"

#include <arpa/inet.h>
#include <netinet/in.h>
#include <poll.h>
#include <sys/socket.h>
#include <unistd.h>

#include <algorithm>
#include <cctype>
#include <fstream>
#include <optional>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

using namespace wm;

namespace {

// The AI service's internal listener on loopback at a port the OS picks: each connection it accepts is answered with the
// next scripted reply and closed, and each request is kept whole. A reply of none is a door that never answers: the
// connection stays open until the client gives up on it. A connection that never comes is given up after 15 s.
class PlayedDoor {
public:
  struct Request {
    std::string head;  // the request line and its field lines, the field names lowered
    std::string body;
  };

  explicit PlayedDoor(std::vector<std::optional<std::string>> replies) : listener_(::socket(AF_INET, SOCK_STREAM, 0)) {
    sockaddr_in address{};
    address.sin_family = AF_INET;
    address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    socklen_t size = sizeof address;
    if (listener_ < 0 || ::bind(listener_, reinterpret_cast<const sockaddr*>(&address), sizeof address) != 0 ||
        ::getsockname(listener_, reinterpret_cast<sockaddr*>(&address), &size) != 0 || ::listen(listener_, 4) != 0)
      throw std::runtime_error("the played door could not listen");
    port_ = ntohs(address.sin_port);
    server_ = std::thread([this, replies = std::move(replies)] {
      for (const std::optional<std::string>& reply : replies) {
        pollfd waiting{listener_, POLLIN, 0};
        if (::poll(&waiting, 1, 15'000) != 1) return;
        const int peer = ::accept(listener_, nullptr, nullptr);
        if (peer < 0) return;
        requests_.push_back(read(peer));
        if (reply) {
          ::send(peer, reply->data(), reply->size(), 0);
        } else {
          pollfd closing{peer, POLLIN, 0};
          ::poll(&closing, 1, 15'000);
        }
        ::close(peer);
      }
    });
  }

  ~PlayedDoor() {
    if (server_.joinable()) server_.join();
    ::close(listener_);
  }

  std::string url() const { return "http://127.0.0.1:" + std::to_string(port_); }

  std::vector<Request> requests() {
    if (server_.joinable()) server_.join();
    return requests_;
  }

  static std::string reply(int status, const Json::Value& body) {
    const std::string text = dump(body);
    return "HTTP/1.1 " + std::to_string(status) + " Played\r\nContent-Type: application/json\r\nContent-Length: " +
           std::to_string(text.size()) + "\r\nConnection: close\r\n\r\n" + text;
  }

  static std::string raw(int status, const std::string& body) {
    return "HTTP/1.1 " + std::to_string(status) + " Played\r\nContent-Length: " + std::to_string(body.size()) +
           "\r\nConnection: close\r\n\r\n" + body;
  }

private:
  // Through the end of the body its Content-Length names.
  static Request read(int peer) {
    std::string bytes;
    char buffer[4096];
    for (;;) {
      const auto headEnd = bytes.find("\r\n\r\n");
      if (headEnd != std::string::npos) {
        std::string head = bytes.substr(0, headEnd);
        std::transform(head.begin(), head.end(), head.begin(), [](unsigned char c) { return std::tolower(c); });
        const auto field = head.find("\r\ncontent-length:");
        const std::size_t length = field == std::string::npos ? 0 : std::stoul(head.substr(field + 17));
        if (bytes.size() >= headEnd + 4 + length) return {head, bytes.substr(headEnd + 4, length)};
      }
      const ssize_t got = ::recv(peer, buffer, sizeof buffer, 0);
      if (got <= 0) return {bytes, ""};
      bytes.append(buffer, static_cast<std::size_t>(got));
    }
  }

  int listener_;
  int port_ = 0;
  std::thread server_;
  std::vector<Request> requests_;
};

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
      outcomeOf(client.fund("period-vector", UserId{fund["accountId"].asString()}, fund["period"]["start"].asInt64(),
                            fund["period"]["end"].asInt64())),
      outcomeOf(client.fund("period-vector", UserId{fund["accountId"].asString()}, fund["period"]["start"].asInt64(),
                            fund["period"]["end"].asInt64())),
      outcomeOf(client.reopen("period-vector")),
      outcomeOf(client.close("unknown", fixture["internalRequests"]["close"]["closedAt"].asInt64())),
      outcomeOf(client.reopen("unknown"))};

  CHECK_EQ(answers, (std::vector<std::string>{"ok ok", "replay replay", "conflict conflict", "notFound not_found",
                                              "notFound not_found"}));
  const std::vector<PlayedDoor::Request> requests = door.requests();
  REQUIRE_EQ(requests.size(), std::size_t{5});
  const std::vector<std::string> lines{"put /internal/v1/grants/period-vector http/1.1",
                                       "put /internal/v1/grants/period-vector http/1.1",
                                       "post /internal/v1/grants/period-vector/reopen http/1.1",
                                       "post /internal/v1/grants/unknown/close http/1.1",
                                       "post /internal/v1/grants/unknown/reopen http/1.1"};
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
  for (int call = 0; call < 7; ++call) answers.push_back(outcomeOf(client.close("period-vector", 1)));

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
  CHECK_EQ(outcomeOf(client.fund("period-vector", UserId{"account-vector"}, 1, 2)), std::string("unanswered unreachable"));
  CHECK_EQ(outcomeOf(AiGrantsClient{AiGrantsAddress{"http://ai-internal.invalid:8085", kSecret}}.reopen("period-vector")),
           std::string("unanswered unreachable"));
}

TEST(ai_grants_address_is_both_variables_or_neither_and_never_names_a_value) {
  CHECK_FALSE(AiGrantsAddress::from(nullptr, nullptr).has_value());
  CHECK_FALSE(AiGrantsAddress::from("", "").has_value());
  const std::optional<AiGrantsAddress> both = AiGrantsAddress::from("http://ai:8085", kSecret);
  REQUIRE(both.has_value());
  CHECK_EQ(both->url, std::string("http://ai:8085"));
  CHECK_EQ(both->secret, std::string(kSecret));

  std::vector<std::string> refused;
  for (const auto& [url, secret] : std::vector<std::pair<const char*, const char*>>{
           {"http://ai:8085", nullptr}, {"http://ai:8085", ""}, {nullptr, kSecret}, {"", kSecret}, {"ai:8085", kSecret}}) {
    try {
      AiGrantsAddress::from(url, secret);
      refused.push_back("started");
    } catch (const std::invalid_argument& missing) {
      refused.push_back(missing.what());
    }
  }
  CHECK_EQ(refused, (std::vector<std::string>{
      "AI_FUNDING_SECRET is required with AI_INTERNAL_URL", "AI_FUNDING_SECRET is required with AI_INTERNAL_URL",
      "AI_INTERNAL_URL is required with AI_FUNDING_SECRET", "AI_INTERNAL_URL is required with AI_FUNDING_SECRET",
      "AI_INTERNAL_URL must be an http or https origin"}));
}
