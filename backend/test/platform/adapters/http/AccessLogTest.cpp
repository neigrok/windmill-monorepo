#include "platform/adapters/http/AccessLog.h"
#include "platform/adapters/http/JsonReply.h"
#include "platform/adapters/http/WriteRoutes.h"
#include "platform/ai_passes/AiPassApi.h"

#include "test/testing.h"

#include <stdexcept>
#include <string>

using namespace wm;

TEST(access_log_levels_split_our_failures_from_refusals_from_traffic) {
  CHECK(severityForStatus(200) == Severity::info);
  CHECK(severityForStatus(201) == Severity::info);
  CHECK(severityForStatus(304) == Severity::info);
  CHECK(severityForStatus(399) == Severity::info);
  CHECK(severityForStatus(400) == Severity::warn);
  CHECK(severityForStatus(401) == Severity::warn);
  CHECK(severityForStatus(409) == Severity::warn);
  CHECK(severityForStatus(499) == Severity::warn);
  CHECK(severityForStatus(500) == Severity::error);
  CHECK(severityForStatus(503) == Severity::error);
}

// An expected 5xx refusal is a refusal on the access log too, read under the route WriteRoutes declared, a read route's
// included; a request whose write observation failed or reported is an error whatever it answered, as are a server
// failure and a 503 nobody declared, such as the installation read answering what only the issue door refuses with.
TEST(access_log_reads_an_expected_5xx_refusal_as_a_warning_and_keeps_failures_errors) {
  const auto answer = [](drogon::HttpStatusCode status, const char* code) { return error(status, "PRIVATE BODY", code); };
  const auto request = [](drogon::HttpMethod method, const std::string& path) {
    auto incoming = drogon::HttpRequest::newHttpRequest();
    incoming->setMethod(method);
    incoming->setPath(path);
    return incoming;
  };
  const auto written = [&](const std::string& operation) {
    auto incoming = request(drogon::Post, "/v1/test/access");
    beginWriteRequest(incoming, {"/v1/test/access", operation, "platform", "rest", {drogon::Post}});
    return incoming;
  };
  declareReadRoute({"/v1/test/access/{id}/current", "platform.GET.v1.ai.installations.current", "platform", "rest", {drogon::Get}});
  const auto read = request(drogon::Get, "/v1/test/access/private-id/current");
  const auto unrouted = request(drogon::Get, "/v1/test/unrouted");

  CHECK(accessSeverity(written("ai.installation.issue"), answer(drogon::k503ServiceUnavailable, "anonymous_ai_unavailable")) == Severity::warn);
  CHECK(accessSeverity(read, answer(drogon::k503ServiceUnavailable, "anonymous_ai_unavailable")) == Severity::error);
  CHECK(accessSeverity(read, answer(drogon::k503ServiceUnavailable, "temporarily_unavailable")) == Severity::warn);
  CHECK(accessSeverity(unrouted, answer(drogon::k503ServiceUnavailable, "unavailable")) == Severity::warn);
  CHECK(accessSeverity(unrouted, answer(drogon::k503ServiceUnavailable, "anonymous_ai_unavailable")) == Severity::error);
  CHECK(accessSeverity(written("ai.installation.issue"), answer(drogon::k503ServiceUnavailable, "ai_accounting_unavailable")) == Severity::error);
  // A route's own policy names the 503s it expects, as the pass door's does.
  const auto pass = request(drogon::Post, "/v1/test/access");
  beginWriteRequest(pass, {"/v1/test/access", "ai.pass.sign", "platform", "rest", {drogon::Post}, false, kAiPassRoutePolicy});
  CHECK(accessSeverity(pass, answer(drogon::k503ServiceUnavailable, "anonymous_ai_unavailable")) == Severity::warn);
  CHECK(accessSeverity(pass, answer(drogon::k503ServiceUnavailable, "ai_accounting_unavailable")) == Severity::error);
  CHECK(accessSeverity(unrouted, answer(drogon::k500InternalServerError, "unavailable")) == Severity::error);
  CHECK(accessSeverity(unrouted, answer(drogon::k502BadGateway, "")) == Severity::error);
  CHECK(accessSeverity(unrouted, answer(drogon::k404NotFound, "not_found")) == Severity::warn);
  CHECK(accessSeverity(unrouted, drogon::HttpResponse::newHttpResponse()) == Severity::info);

  const auto failed = written("sync.push");
  writeHttpFailure(failed, std::runtime_error("PRIVATE FAILURE"));
  CHECK(accessSeverity(failed, answer(drogon::k503ServiceUnavailable, "unavailable")) == Severity::error);
  const auto reported = written("platform.DELETE.v1.me");
  {
    WriteContext context(*beginWriteRequest(reported));
    reportCurrentWriteFailure(std::runtime_error("PRIVATE FAILURE"));
  }
  CHECK(accessSeverity(reported, answer(drogon::k503ServiceUnavailable, "temporarily_unavailable")) == Severity::error);
  CHECK(accessSeverity(reported, drogon::HttpResponse::newHttpResponse()) == Severity::error);
}

// A write that settled as an expected outcome before its answer logs its access line at INFO, whatever 4xx it answered:
// the internal replica door's 404 for a session gone is no fault (roadmap-service.md §8.5). A server failure after it is
// still an error.
TEST(access_log_reads_a_write_settled_as_expected_before_its_answer_as_traffic) {
  const auto gone = drogon::HttpRequest::newHttpRequest();
  gone->setMethod(drogon::Put);
  gone->setPath("/v1/test/access");
  beginWriteRequest(gone, {"/v1/test/access", "auth.session.roadmap_replica", "platform", "internal", {drogon::Put}});
  const auto refused = drogon::HttpResponse::newHttpResponse();
  refused->setStatusCode(drogon::k404NotFound);

  CHECK(accessSeverity(gone, refused) == Severity::warn);

  {
    WriteContext context(*beginWriteRequest(gone));
    finishCurrentWriteUnchanged();
  }
  CHECK(accessSeverity(gone, refused) == Severity::info);

  const auto failed = drogon::HttpResponse::newHttpResponse();
  failed->setStatusCode(drogon::k500InternalServerError);
  CHECK(accessSeverity(gone, failed) == Severity::error);
}

TEST(access_log_line_carries_the_verb_route_status_cost_and_caller) {
  CHECK_EQ(accessLine("POST", "/v1/gym/sessions", 200, 12'300, "u_8f3"),
           std::string("http POST /v1/gym/sessions 200 12.3ms caller=u_8f3"));
}

TEST(access_log_says_anon_rather_than_dropping_the_caller_field) {
  CHECK_EQ(accessLine("GET", "/v1/trees", 200, 900, ""),
           std::string("http GET /v1/trees 200 0.9ms caller=anon"));
}

TEST(access_log_keeps_one_decimal_so_fast_and_free_stay_different) {
  CHECK_EQ(accessLine("GET", "/v1/me", 200, 40, ""), std::string("http GET /v1/me 200 0.0ms caller=anon"));
  CHECK_EQ(accessLine("GET", "/v1/me", 200, 450, ""), std::string("http GET /v1/me 200 0.4ms caller=anon"));
  CHECK_EQ(accessLine("GET", "/v1/me", 200, 1'000'000, ""),
           std::string("http GET /v1/me 200 1000.0ms caller=anon"));
}

TEST(access_log_admits_an_unmeasured_request_instead_of_inventing_a_duration) {
  CHECK_EQ(accessLine("GET", "/v1/me", 200, -1, ""), std::string("http GET /v1/me 200 ?ms caller=anon"));
}

// Capability credentials are omitted in full.
TEST(access_log_cuts_a_capability_token_out_of_the_path_it_rides_in) {
  CHECK_EQ(accessLine("GET", "/v1/gym/shared/9hvKmReOUhBljovMD9kFkralo4JNiL9DjEnNIjWWkF8", 200,
                      2'300, ""),
           std::string("http GET /v1/gym/shared/{token} 200 2.3ms caller=anon"));
  CHECK_EQ(redactedPath("/v1/gym/shared/9hvKmReOUhBljovMD9kFkralo4JNiL9DjEnNIjWWkF8"),
           std::string("/v1/gym/shared/{token}"));

  CHECK_EQ(redactedPath("/v1/gym/sessions/s_8f3/sets"), std::string("/v1/gym/sessions/s_8f3/sets"));
  CHECK_EQ(redactedPath("/v1/gym/shared/"), std::string("/v1/gym/shared/"));
  CHECK_EQ(redactedPath("/v1/gym/shared"), std::string("/v1/gym/shared"));
}

// Drogon URL-DECODES the path, so `%0a` arrives as a real newline. Percent-encoding puts it back on one line.
TEST(access_log_cannot_be_split_into_a_second_forged_line_by_a_control_character) {
  const std::string forged =
      "/v1/sessions/abc\n20260816 99:99:99.000000 UTC 1 ERROR auth: account closed "
      "user=INJECTED - AuthService.cpp:269";
  const std::string line = accessLine("DELETE", forged, 401, 40, "");

  CHECK_EQ(line.find('\n'), std::string::npos);
  CHECK_EQ(line,
           std::string("http DELETE /v1/sessions/abc%0A20260816 99:99:99.000000 UTC 1 ERROR auth: "
                       "account closed user=INJECTED - AuthService.cpp:269 401 0.0ms caller=anon"));

  CHECK_EQ(accessLine("GE\rT", "/v1/me", 200, 40, "u_1\nfake"),
           std::string("http GE%0DT /v1/me 200 0.0ms caller=u_1%0Afake"));
  CHECK_EQ(loggableField("plain/path-1_2.3"), std::string("plain/path-1_2.3"));
}

// Drogon ROUTES case-insensitively and `path()` preserves what the caller typed, so the redaction table must be case-insensitive.
TEST(access_log_redacts_a_capability_token_however_the_caller_cased_the_route) {
  const std::string token = "9hvKmReOUhBljovMD9kFkralo4JNiL9DjEnNIjWWkF8";

  CHECK_EQ(redactedPath("/V1/GYM/SHARED/" + token),
           std::string("/V1/GYM/SHARED/{token}"));
  CHECK_EQ(redactedPath("/v1/Gym/Shared/" + token), std::string("/v1/Gym/Shared/{token}"));
  CHECK_EQ(redactedPath("/V1/gym/SHARED/AbCdEfGhIjKl"), std::string("/V1/gym/SHARED/{token}"));
}

TEST(access_log_caps_a_field_a_stranger_can_make_as_long_as_they_like) {
  const std::string huge = "/v1/me/" + std::string(60'000, 'a');
  const std::string line = accessLine("GET", huge, 404, 900, "");

  // "http GET " + 1024 kept bytes + "~truncated" + " 404 0.9ms caller=anon"; the cut is said out loud.
  CHECK_EQ(line.size(), std::size_t{9 + 1'024 + 10 + 22});
  CHECK(line.find("aaa~truncated 404 0.9ms caller=anon") != std::string::npos);

  // The cap is measured on what is WRITTEN: control bytes triple on the way through, so 341 encoded newlines carry it past 1024.
  CHECK_EQ(loggableField(std::string(2'000, '\n')).size(), std::size_t{1'026 + 10});
  CHECK_EQ(loggableField(std::string(1'024, 'a')), std::string(1'024, 'a'));   // exactly at the cap
}
