#include "platform/adapters/http/AiAllowanceApi.h"
#include "test/DrogonLoopback.h"
#include "test/platform/Fakes.h"
#include "test/testing.h"
#include "platform/application/WriteObservation.h"

#include <stdexcept>

using namespace wm;
using namespace wm::fake;

namespace {
struct ReadFailures : FailureReporter {
  std::vector<std::string> reports;
  void report(const std::string& kind, const std::string& operation, const std::string& detail) override {
    reports.push_back(kind + "|" + operation + "|" + detail);
  }
  void reportWrite(const std::string& operation, const std::string& product, const std::string& door,
                   const std::string& outcome, const std::string&, const std::string&) override {
    reports.push_back(product + "|" + operation + "|" + door + "|" + outcome);
  }
};

// Sessions that cannot be read once `unreadable` is set.
struct Accounts : FakeAuthRepository {
  bool unreadable = false;
  std::optional<StoredSession> findSession(const std::string& digest) override {
    if (unreadable) throw std::runtime_error("PRIVATE session store detail");
    return FakeAuthRepository::findSession(digest);
  }
};
}

// The backend keeps no allowance: a signed-in caller is told it is not enabled, a caller who is not is refused, and a
// session store that cannot be read is a failure.
TEST(ai_allowance_answers_disabled_to_an_account_and_refuses_ambiguous_credentials) {
  Accounts accounts;
  FakeEmail email;
  FakeTokens tokens;
  FakeClock clock;
  clock.now = 1'792'281'600'000;
  FakeAccountFootprint footprint;
  FakeSessionRevocations revocations;
  auto auth = std::make_shared<AuthService>(accounts, email, tokens, clock, footprint,
                                           revocations, "https://windmill.works");
  const User user{UserId{"44444444-4444-4444-4444-444444444444"}, Email{"sam@example.com"}, "Sam", {}};
  accounts.usersById[user.id.str()] = user;
  accounts.usersByEmail[user.email.value] = user;
  accounts.insertSession(tokens.digestOf("s-good"), user.id, clock.now + 1'000'000, "", "", clock.now);
  auto failures = std::make_shared<ReadFailures>();
  struct ReportScope {
    explicit ReportScope(const std::shared_ptr<ReadFailures>& reports) { installWriteReporter(reports); }
    ~ReportScope() { installWriteReporter(nullptr); }
  } scope{failures};
  AiAllowanceApi api{auth, failures};
  wm::test::DrogonLoopback::Connection wire;
  const auto get = [&](const std::string& header) {
    const auto exchange = wire.exchange("GET /v1/ai/allowance HTTP/1.1\r\nHost: localhost\r\n" + header + "\r\n");
    if (!exchange.request) throw std::runtime_error("allowance request did not parse");
    drogon::HttpResponsePtr response;
    api.get(exchange.request, [&](const auto& result) { response = result; });
    if (!response) throw std::runtime_error("allowance request was not answered");
    CHECK_EQ(response->getHeader("cache-control"), std::string{"no-store"});
    return response;
  };
  for (const std::string header : {"", "Authorization: Bearer invalid\r\n",
      "Cookie: wm_session=s-good\r\nAuthorization: Bearer invalid\r\n",
      "Authorization: Bearer s-good\r\nAuthorization: Bearer s-good\r\n"}) {
    const auto refused = get(header);
    CHECK_EQ(refused->getStatusCode(), drogon::k401Unauthorized);
    CHECK_EQ(std::string(refused->getBody()), std::string(R"({"code":"unauthenticated","error":"Sign in to view your AI allowance."})"));
  }
  const auto disabled = get("Authorization: Bearer s-good\r\n");
  CHECK_EQ(disabled->getStatusCode(), drogon::k503ServiceUnavailable);
  CHECK_EQ(std::string(disabled->getBody()), std::string(R"({"code":"ai_allowance_disabled","error":"AI allowances are not enabled."})"));
  CHECK(failures->reports.empty());

  accounts.unreadable = true;
  const auto unavailable = get("Authorization: Bearer s-good\r\n");
  CHECK_EQ(unavailable->getStatusCode(), drogon::k503ServiceUnavailable);
  CHECK_EQ(std::string(unavailable->getBody()), std::string(R"({"code":"ai_accounting_unavailable","error":"AI allowance is unavailable."})"));
  CHECK(failures->reports == std::vector<std::string>{"platform|ai.allowance.read|rest|failed"});
}
