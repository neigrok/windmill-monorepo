#include "platform/ai_installations/AiInstallationApi.h"
#include "platform/adapters/http/AccessLog.h"
#include "platform/adapters/http/WriteRoutes.h"
#include "platform/adapters/crypto/OpenSslTokenGenerator.h"
#include "test/DrogonLoopback.h"
#include "test/platform/Fakes.h"
#include "test/platform/ai_installations/FakeAiInstallationRepository.h"
#include "test/testing.h"

using namespace wm;
using namespace wm::fake;

namespace {

// Each installation reply byte for byte as released builds decode it, at the harness's clock: an installation's own,
// before and after an account holds it, and a bind's, which quotes the signed-in month that ends on 2027-01-01.
const std::string kIssued = R"({"allowance":{"budgetResetsAtMs":null,"code":"ok","configured":true,"currency":"USD",)"
                            R"("limit":"0.250000000","period":"lifetime","remaining":"0.250000000","reserved":"0.000000000",)"
                            R"("resetsAtMs":null,"tier":"anonymous","used":"0.000000000"},"bound":false,"credential":")";
const std::string kUnbound = R"({"allowance":{"budgetResetsAtMs":null,"code":"ok","configured":true,"currency":"USD",)"
                             R"("limit":"0.250000000","period":"lifetime","remaining":"0.250000000","reserved":"0.000000000",)"
                             R"("resetsAtMs":null,"tier":"anonymous","used":"0.000000000"},"bound":false})";
const std::string kBound = R"({"allowance":{"budgetResetsAtMs":null,"code":"device_bound","configured":true,"currency":"USD",)"
                           R"("limit":"0.250000000","period":"lifetime","remaining":"0.250000000","reserved":"0.000000000",)"
                           R"("resetsAtMs":null,"tier":"anonymous","used":"0.000000000"},"bound":true})";
const std::string kBind = R"({"allowance":{"budgetResetsAtMs":null,"code":"ok","configured":true,"currency":"USD",)"
                          R"("limit":"0.500000000","period":"calendar_month_utc","remaining":"0.500000000",)"
                          R"("reserved":"0.000000000","resetsAtMs":1798761600000,"tier":"logged_in","used":"0.000000000"},)"
                          R"("bound":true})";

struct InstallationFailures : FailureReporter {
  std::vector<std::string> reports;
  void report(const std::string&, const std::string& where, const std::string&) override { reports.push_back(where); }
  void reportWrite(const std::string& operation, const std::string&, const std::string&,
                   const std::string&, const std::string&, const std::string&) override { reports.push_back(operation); }
};

}

TEST(ai_installation_network_identity_is_canonical_and_never_trusts_ambiguous_headers) {
  CHECK_EQ(aiInstallationClientAddress({}, "127.0.0.1", AiInstallationProxy::Direct), std::optional<std::string>{"127.0.0.1"});
  CHECK_EQ(aiInstallationClientAddress({}, "::ffff:192.0.2.1", AiInstallationProxy::Direct), std::optional<std::string>{"192.0.2.1"});
  CHECK_EQ(aiInstallationClientAddress({{"CF-Connecting-IP", " 2001:0DB8:0:0:0:0:0:1 \t"}}, "127.0.0.1", AiInstallationProxy::Cloudflare),
           std::optional<std::string>{"2001:db8::"});
  for (const auto& headers : std::vector<sync::HeaderOccurrences>{
      {}, {{"CF-Connecting-IP", ""}}, {{"CF-Connecting-IP", "192.0.2.1, 192.0.2.2"}},
      {{"CF-Connecting-IP", "192.0.2.1"}, {"cf-connecting-ip", "192.0.2.1"}},
      {{"CF-Connecting-IP", "[::1]"}}, {{"CF-Connecting-IP", "::1%lo0"}},
      {{"CF-Connecting-IP", "192.0.2.1:443"}}, {{"X-Forwarded-For", "192.0.2.1"}},
      {{"CF-Connecting-IP", std::string("192.0.2.1\0private", 17)}}}) {
    CHECK_FALSE(aiInstallationClientAddress(headers, "127.0.0.1", AiInstallationProxy::Cloudflare));
  }
  for (const std::string header : {"Forwarded", "X-Forwarded-For", "CF-Connecting-IP"})
    CHECK_FALSE(aiInstallationClientAddress({{header, "192.0.2.1"}}, "127.0.0.1", AiInstallationProxy::Direct));
  CHECK_FALSE(aiInstallationClientAddress({}, "", AiInstallationProxy::Direct));
  CHECK_EQ(aiInstallationNetworkAddress("2001:db8:1234:5678::1"), aiInstallationNetworkAddress("2001:db8:1234:5678:ffff:ffff:ffff:ffff"));
  CHECK(aiInstallationNetworkAddress("2001:db8:1234:5678::1") != aiInstallationNetworkAddress("2001:db8:1234:5679::1"));
  CHECK_EQ(aiInstallationNetworkAddress("::ffff:192.0.2.1"), aiInstallationNetworkAddress("192.0.2.1"));
}

struct InstallationHarness {
  FakeAuthRepository accounts;
  FakeEmail email;
  FakeTokens authTokens;
  OpenSslTokenGenerator installationTokens;
  FakeClock clock;
  FakeAccountFootprint footprint;
  FakeSessionRevocations revocations;
  std::shared_ptr<AuthService> auth = std::make_shared<AuthService>(accounts, email, authTokens, clock, footprint,
                                                                    revocations, "https://windmill.works");
  FakeAiInstallationRepository rows;
  std::shared_ptr<InstallationFailures> failures = std::make_shared<InstallationFailures>();
  wm::test::DrogonLoopback::Connection wire;
  const User account{UserId{"44444444-4444-4444-4444-444444444444"}, Email{"test@example.test"}, "Test", {}};

  InstallationHarness() {
    clock.now = 1'796'844'902'960;
    accounts.usersById[account.id.str()] = account;
    accounts.insertSession(authTokens.digestOf("valid-account"), account.id, clock.now + 1'000'000, "", "", clock.now);
  }

  drogon::HttpRequestPtr request(const std::string& headers, const std::string& path = "/v1/ai/installations") {
    return wire.exchange("POST " + path + " HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 2\r\n" +
                         headers + "\r\n{}").request;
  }
};

TEST(ai_installation_headers_never_downgrade_invalid_accounts_or_mint_over_existing_credentials) {
  InstallationHarness harness;
  auto installations = std::make_shared<AiInstallations>(harness.rows, harness.installationTokens, harness.clock,
                                                         std::string(32, 'k'));
  AiInstallationApi api{installations, harness.auth, harness.failures, AiInstallationProxy::Direct};
  drogon::HttpResponsePtr response;
  api.issue(harness.request(""), [&](const auto& value) { response = value; });
  REQUIRE(response);
  REQUIRE(response->getJsonObject());
  CHECK_EQ(response->getStatusCode(), drogon::k201Created);
  const auto token = (*response->getJsonObject())["credential"].asString();
  REQUIRE(validAiInstallationCredential(token));
  CHECK_EQ(harness.rows.rows.size(), std::size_t{1});
  CHECK_FALSE(harness.rows.rows.begin()->second.tokenDigest == token);
  CHECK_EQ(std::string(response->getBody()), kIssued + token + "\"}");
  CHECK_EQ(response->getHeader("cache-control"), std::string{"no-store"});
  const std::string installation = "X-Windmill-Installation: " + token + "\r\n";
  for (const std::string headers : std::vector<std::string>{
      "X-Windmill-Installation: invalid\r\n", installation + installation,
      installation + "Authorization: Bearer invalid\r\n",
      installation + "Authorization: Bearer valid-account\r\nAuthorization: Bearer valid-account\r\n",
      installation + "Authorization: Bearer valid-account\r\nCookie: wm_session=invalid\r\n"}) {
    const auto incoming = harness.request(headers);
    REQUIRE(incoming);
    CHECK_FALSE(api.resolve(incoming).refusal.empty());
    api.issue(incoming, [&](const auto& value) { response = value; });
    CHECK_EQ(response->getStatusCode(), drogon::k401Unauthorized);
    CHECK_EQ(harness.rows.rows.size(), std::size_t{1});
  }
  api.issue(harness.request(installation), [&](const auto& value) { response = value; });
  CHECK_EQ(response->getStatusCode(), drogon::k409Conflict);
  api.current(harness.request(installation), [&](const auto& value) { response = value; });
  CHECK_EQ(response->getStatusCode(), drogon::k200OK);
  CHECK_EQ(std::string(response->getBody()), kUnbound);
  for (int attempt = 0; attempt < 2; ++attempt) {
    api.bind(harness.request(installation + "Authorization: Bearer valid-account\r\n"), [&](const auto& value) { response = value; });
    CHECK_EQ(response->getStatusCode(), drogon::k200OK);
    CHECK_EQ(std::string(response->getBody()), kBind);
  }
  api.current(harness.request(installation), [&](const auto& value) { response = value; });
  CHECK_EQ(std::string(response->getBody()), kBound);
  const auto principal = installations->authenticate(token);
  REQUIRE(principal);
  CHECK_EQ(principal->boundAccount(), std::optional<std::string>{harness.account.id.str()});
  CHECK_EQ(installations->admitPass(*principal, "127.0.0.1"), AiInstallationCode::DeviceBound);
  const User other{UserId{"55555555-5555-5555-5555-555555555555"}, Email{"other@example.test"}, "Other", {}};
  harness.accounts.usersById[other.id.str()] = other;
  harness.accounts.insertSession(harness.authTokens.digestOf("other-account"), other.id, harness.clock.now + 1'000'000, "", "",
                                 harness.clock.now);
  api.bind(harness.request(installation + "Authorization: Bearer other-account\r\n"), [&](const auto& value) { response = value; });
  CHECK_EQ(response->getStatusCode(), drogon::k409Conflict);
  CHECK_EQ(std::string(response->getBody()), R"({"code":"installation_bound","error":"Anonymous AI access could not be linked."})");
  CHECK_EQ(harness.rows.boundAccounts, (std::map<std::string, std::string>{{principal->id(), harness.account.id.str()}}));
  harness.rows.fail = true;
  api.current(harness.request(installation), [&](const auto& value) { response = value; });
  CHECK_EQ(response->getStatusCode(), drogon::k503ServiceUnavailable);
  CHECK_EQ(harness.failures->reports, (std::vector<std::string>{"ai.installation.read"}));
  CHECK_EQ(harness.rows.rows.size(), std::size_t{1});
}

// A bind quotes the signed-in month under way in UTC, to the millisecond either side of its turn and over a leap day.
TEST(ai_installation_bind_quotes_the_signed_in_allowance_for_the_utc_month_under_way) {
  InstallationHarness harness;
  AiInstallations installations{harness.rows, harness.installationTokens, harness.clock};
  for (const auto& [now, monthEnd] : std::vector<std::pair<long long, long long>>{
           {1'798'761'599'999, 1'798'761'600'000}, {1'798'761'600'000, 1'801'440'000'000},
           {1'803'816'000'000, 1'803'859'200'000}, {1'835'416'800'000, 1'835'481'600'000}}) {
    harness.clock.now = now;
    CHECK(installations.accountAllowance() ==
          (AiInstallationAllowance{"ok", "logged_in", "calendar_month_utc", 500'000'000, monthEnd}));
  }
}

TEST(ai_installation_binding_survives_disabled_anonymous_admission_without_a_network_secret) {
  InstallationHarness harness;
  AiInstallations enabled{harness.rows, harness.installationTokens, harness.clock, std::string(32, 'k')};
  const auto bound = enabled.issue("192.0.2.1");
  const auto unbound = enabled.issue("192.0.2.1");
  REQUIRE(bound.principal);
  REQUIRE(unbound.principal);
  REQUIRE(enabled.bind(*bound.principal, harness.account.id) == AiInstallationCode::Ok);

  auto disabled = std::make_shared<AiInstallations>(harness.rows, harness.installationTokens, harness.clock);
  CHECK_FALSE(disabled->anonymousEnabled());
  for (const std::string invalidKey : {std::string{}, std::string(31, 'k')}) {
    bool refused = false;
    try { AiInstallations invalid{harness.rows, harness.installationTokens, harness.clock, invalidKey}; }
    catch (const std::invalid_argument&) { refused = true; }
    CHECK(refused);
  }
  AiInstallationApi api{disabled, harness.auth, harness.failures, AiInstallationProxy::Direct};
  drogon::HttpResponsePtr response;
  for (const auto& credential : {bound.credential, unbound.credential, unbound.credential}) {
    const std::string installation = "X-Windmill-Installation: " + credential + "\r\n";
    api.bind(harness.request(installation + "Authorization: Bearer valid-account\r\n"), [&](const auto& value) { response = value; });
    REQUIRE(response);
    CHECK_EQ(response->getStatusCode(), drogon::k200OK);
    CHECK_EQ(std::string(response->getBody()), kBind);
    api.current(harness.request(installation), [&](const auto& value) { response = value; });
    CHECK_EQ(response->getStatusCode(), drogon::k200OK);
    CHECK_EQ(std::string(response->getBody()), kBound);
    const auto principal = disabled->authenticate(credential);
    REQUIRE(principal);
    CHECK_EQ(disabled->admitPass(*principal, "192.0.2.1"), AiInstallationCode::Unavailable);
  }
  api.issue(harness.request(""), [&](const auto& value) { response = value; });
  CHECK_EQ(response->getStatusCode(), drogon::k503ServiceUnavailable);
  CHECK_EQ((*response->getJsonObject())["code"].asString(), std::string{"anonymous_ai_unavailable"});
  CHECK_EQ(disabled->issue("192.0.2.1").code, AiInstallationCode::Unavailable);
  CHECK_EQ(disabled->bind(*bound.principal, UserId{"55555555-5555-5555-5555-555555555555"}), AiInstallationCode::DeviceBound);
  CHECK_EQ(harness.rows.rows.size(), std::size_t{2});
  CHECK_EQ(harness.rows.issues.size(), std::size_t{2});
  CHECK(harness.rows.admissions.empty());
  CHECK(harness.failures->reports.empty());
}

// One request is one completion, the route's: an expected refusal is one WARN line under door `rest`, and its access-log
// line a warning; a storage failure is one failed line and one Issue, under the same operation.
TEST(ai_installation_issue_completes_once_under_its_route) {
  InstallationHarness harness;
  auto& rows = harness.rows;
  auto& failures = harness.failures;
  std::vector<WriteCompletion> lines;
  installWriteSink([&](const WriteCompletion& completion) { lines.push_back(completion); });
  installWriteReporter(failures);
  const WriteRoute route{"/v1/ai/installations", "ai.installation.issue", "platform", "rest", {drogon::Post}};
  const auto issue = [&](AiInstallationApi& api) {
    const auto request = harness.wire.exchange("POST /v1/ai/installations HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n"
                                       "Content-Length: 2\r\n\r\n{}").request;
    auto handler = [&api](const drogon::HttpRequestPtr& incoming, WriteHttpCallback&& reply) { api.issue(incoming, std::move(reply)); };
    drogon::HttpResponsePtr response;
    detail::ObservedHttpHandler<decltype(&decltype(handler)::operator())>::wrap(route, handler)(
        request, [&](const drogon::HttpResponsePtr& value) { response = value; });
    return std::make_pair(request, response);
  };

  AiInstallationApi disabled{std::make_shared<AiInstallations>(rows, harness.installationTokens, harness.clock), harness.auth,
                             failures, AiInstallationProxy::Direct};
  const auto [refusing, refused] = issue(disabled);
  REQUIRE(refused);
  CHECK_EQ(refused->getStatusCode(), drogon::k503ServiceUnavailable);
  CHECK(accessSeverity(refusing, refused) == Severity::warn);
  REQUIRE_EQ(lines.size(), std::size_t{1});
  CHECK_EQ(lines[0].operation, std::string{"ai.installation.issue"});
  CHECK_EQ(lines[0].product, std::string{"platform"});
  CHECK_EQ(lines[0].door, std::string{"rest"});
  CHECK_EQ(lines[0].outcome, std::string{"anonymous_ai_unavailable"});
  CHECK(lines[0].severity == WriteSeverity::warn);
  CHECK(failures->reports.empty());

  AiInstallationApi enabled{std::make_shared<AiInstallations>(rows, harness.installationTokens, harness.clock, std::string(32, 'k')),
                            harness.auth, failures, AiInstallationProxy::Direct};
  rows.fail = true;
  const auto [failing, failed] = issue(enabled);
  REQUIRE(failed);
  CHECK_EQ(failed->getStatusCode(), drogon::k503ServiceUnavailable);
  CHECK(accessSeverity(failing, failed) == Severity::error);
  REQUIRE_EQ(lines.size(), std::size_t{2});
  CHECK_EQ(lines[1].operation, std::string{"ai.installation.issue"});
  CHECK_EQ(lines[1].door, std::string{"rest"});
  CHECK_EQ(lines[1].outcome, std::string{"failed"});
  CHECK(lines[1].severity == WriteSeverity::error);
  CHECK_EQ(failures->reports, (std::vector<std::string>{"ai.installation.issue"}));
  installWriteSink({});
  installWriteReporter({});
}

