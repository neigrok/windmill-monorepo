#include "platform/roadmap_service/RoadmapCallSweep.h"
#include "platform/roadmap_service/RoadmapCalls.h"
#include "platform/roadmap_service/RoadmapDoorsClient.h"

#include "test/PlayedDoor.h"
#include "test/testing.h"

#include <trantor/utils/Logger.h>

#include <algorithm>
#include <cstdio>
#include <deque>
#include <functional>
#include <map>
#include <optional>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

// The calls owed to the roadmap service: their backoff and status classes, the client over a played door, and the sweep
// over fakes of the store, the doors and the platform's follow-ups.
using namespace wm;
using namespace wm::roadmap_service;

namespace {

std::string verdictWord(Verdict verdict) {
  switch (verdict) {
    case Verdict::done: return "done";
    case Verdict::transient: return "transient";
    case Verdict::fault: return "fault";
    case Verdict::stopped: return "stopped";
  }
  return "";
}

struct FakeClock : Clock {
  std::uint64_t now = 1'800'000'000'000;
  std::uint64_t nowMs() override { return now; }
};

// The owed calls in memory, each written only over the version it was read at, as Postgres writes them.
struct FakeCalls : OwedRoadmapCalls {
  std::map<std::int64_t, OwedRoadmapCall> rows;
  std::vector<std::string> otherKinds;

  std::vector<OwedRoadmapCall> due(Lane lane, std::int64_t nowMs, int limit) override {
    const std::vector<CallKind> kinds = kindsOf(lane);
    std::vector<OwedRoadmapCall> found;
    for (const auto& [id, call] : rows)
      if (call.nextAtMs && *call.nextAtMs <= nowMs && static_cast<int>(found.size()) < limit &&
          std::find(kinds.begin(), kinds.end(), call.kind) != kinds.end())
        found.push_back(call);
    return found;
  }
  std::vector<std::string> otherKindsDue(std::int64_t) override { return otherKinds; }
  std::optional<OwedRoadmapCall> update(const OwedRoadmapCall& call) override {
    const auto row = rows.find(call.id);
    if (row == rows.end() || row->second.version != call.version) return std::nullopt;
    OwedRoadmapCall written = call;
    written.version = call.version + 1;
    row->second = written;
    return written;
  }
  bool remove(const OwedRoadmapCall& call) override {
    const auto row = rows.find(call.id);
    if (row == rows.end() || row->second.version != call.version) return false;
    rows.erase(row);
    return true;
  }
};

// The service, answering each call with the next answer queued and keeping what it was asked, as kind and target. Where
// `meanwhile` is set it runs inside the first call, as another backend would while this one waits on the door.
struct FakeDoors : RoadmapDoors {
  std::deque<DoorAnswer> answers;
  std::vector<std::string> asked;
  std::function<void()> meanwhile;
  DoorAnswer call(const OwedRoadmapCall& owed) override {
    asked.push_back(std::string(kindName(owed.kind)) + " " + owed.target);
    if (meanwhile) std::exchange(meanwhile, {})();
    DoorAnswer answer = answers.front();
    answers.pop_front();
    return answer;
  }
};

struct FakeAcknowledgements : RoadmapAcknowledgements {
  std::vector<std::string> finished;
  void accountErased(const UserId& account, UnixMs) override { finished.push_back("erased " + account.str()); }
  void credentialRevoked(const std::string& id) override { finished.push_back("revoked " + id); }
};

OwedRoadmapCall owed(std::int64_t id, CallKind kind, const std::string& target, std::int64_t nextAtMs) {
  return OwedRoadmapCall{id, kind, target, "", 0, nextAtMs, "", 0};
}

// Each row as kind, target, attempts, next attempt and last outcome.
std::vector<std::string> rowsAsText(const FakeCalls& calls) {
  std::vector<std::string> text;
  for (const auto& [id, call] : calls.rows)
    text.push_back(std::string(kindName(call.kind)) + " " + call.target + " attempts=" + std::to_string(call.attempts) +
                   " next=" + (call.nextAtMs ? std::to_string(*call.nextAtMs) : "-") + " last=" + call.lastOutcome);
  return text;
}

const std::string kAda = "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61";
const std::string kSession = "9387ec65-ab17-4b8c-b145-fd0d622966db";

}

TEST(roadmap_call_an_owed_call_waits_a_second_doubling_to_five_minutes) {
  OwedRoadmapCall call = owed(1, CallKind::revokeCredential, kSession, 0);
  std::vector<std::int64_t> waits;
  for (int attempt = 0; attempt < 11; ++attempt) {
    call = call.retried(DoorAnswer::unanswered("timeout"), 0);
    waits.push_back(*call.nextAtMs);
  }

  CHECK_EQ(waits, (std::vector<std::int64_t>{1'000, 2'000, 4'000, 8'000, 16'000, 32'000, 64'000, 128'000, 256'000,
                                             300'000, 300'000}));
  CHECK_EQ(call.attempts, 11);
  CHECK_EQ(call.lastOutcome, std::string("timeout"));
}

TEST(roadmap_call_each_kind_reads_its_doors_status_classes) {
  const std::vector<DoorAnswer> answers{DoorAnswer::answered(204), DoorAnswer::answered(410), DoorAnswer::answered(400),
                                        DoorAnswer::answered(503), DoorAnswer::answered(401), DoorAnswer::answered(500),
                                        DoorAnswer::unanswered("timeout")};
  std::vector<std::string> read;
  for (const CallKind kind : {CallKind::putAccount, CallKind::eraseAccount, CallKind::revokeCredential}) {
    std::string line(kindName(kind));
    for (const DoorAnswer& answer : answers) line += " " + answer.word() + "=" + verdictWord(owed(1, kind, kAda, 0).verdictOn(answer));
    read.push_back(line);
  }

  CHECK_EQ(read, (std::vector<std::string>{
                     "put-account 204=done 410=done 400=stopped 503=transient 401=fault 500=fault timeout=transient",
                     "erase-account 204=done 410=fault 400=stopped 503=transient 401=fault 500=fault timeout=transient",
                     "revoke-credential 204=done 410=fault 400=fault 503=transient 401=fault 500=fault timeout=transient"}));
  CHECK_EQ(owed(1, CallKind::eraseAccount, kAda, 0).deadlineMs(), std::int64_t{30'000});
  CHECK_EQ(owed(1, CallKind::putAccount, kAda, 0).deadlineMs(), std::int64_t{2'000});
  CHECK_EQ(owed(1, CallKind::revokeCredential, kAda, 0).deadlineMs(), std::int64_t{2'000});
}

TEST(roadmap_call_the_client_calls_each_door_with_the_secret_and_reads_every_answer_in_turn) {
  const std::string cut = "HTTP/1.1 503 Played\r\nContent-Length: 40\r\nConnection: close\r\n\r\nPRIVATE";
  PlayedDoor door{{PlayedDoor::raw(204, ""), PlayedDoor::raw(410, ""), PlayedDoor::raw(400, "PRIVATE_BODY"),
                   PlayedDoor::raw(503, ""), PlayedDoor::raw(500, "PRIVATE_BODY"), std::nullopt, cut,
                   PlayedDoor::raw(204, ""), PlayedDoor::raw(204, "")}};
  RoadmapDoorsClient client{RoadmapServiceAddress{door.url(), "played-secret"}};
  OwedRoadmapCall put = owed(1, CallKind::putAccount, kAda, 0);
  put.body = R"({"name":"Ada Lovelace"})";

  std::vector<std::string> answers;
  for (int asked = 0; asked < 7; ++asked) answers.push_back(client.call(put).word());
  const DoorAnswer erased = client.call(owed(2, CallKind::eraseAccount, kAda, 0));
  const DoorAnswer revoked = client.call(owed(3, CallKind::revokeCredential, kSession, 0));
  const std::vector<PlayedDoor::Request> requests = door.requests();

  CHECK_EQ(answers, (std::vector<std::string>{"204", "410", "400", "503", "500", "timeout", "cut"}));
  CHECK_EQ(erased.word(), std::string("204"));
  CHECK_EQ(revoked.word(), std::string("204"));
  REQUIRE_EQ(requests.size(), std::size_t{9});
  CHECK_EQ(requests[0].head.substr(0, requests[0].head.find("\r\n")), "put /internal/accounts/" + kAda + " http/1.1");
  CHECK((requests[0].head + "\r\n").find("\r\nauthorization: bearer played-secret\r\n") != std::string::npos);
  CHECK(requests[0].head.find("\r\ncontent-type: application/json") != std::string::npos);
  CHECK_EQ(requests[0].body, std::string(R"({"name":"Ada Lovelace"})"));
  CHECK_EQ(requests[7].head.substr(0, requests[7].head.find("\r\n")), "delete /internal/accounts/" + kAda + " http/1.1");
  CHECK_EQ(requests[7].body, std::string());
  CHECK_EQ(requests[8].head.substr(0, requests[8].head.find("\r\n")),
           "post /internal/credentials/" + kSession + "/revoke http/1.1");
  CHECK((requests[8].head + "\r\n").find("\r\nauthorization: bearer played-secret\r\n") != std::string::npos);
}

TEST(roadmap_call_a_footprint_reads_holds_only_from_a_whole_200_answer) {
  Json::Value holds(Json::objectValue);
  holds["holds"] = true;
  Json::Value empty(Json::objectValue);
  empty["holds"] = false;
  PlayedDoor door{{PlayedDoor::reply(200, holds), PlayedDoor::reply(200, empty), PlayedDoor::raw(503, ""),
                   PlayedDoor::raw(200, "PRIVATE not json"), PlayedDoor::raw(200, R"({"holds":"no"})")}};
  RoadmapDoorsClient client{RoadmapServiceAddress{door.url(), "played-secret"}};

  const bool first = client.anyData(UserId{kAda});
  const bool second = client.anyData(UserId{kAda});
  std::vector<std::string> failures;
  for (int asked = 0; asked < 3; ++asked) {
    try {
      client.anyData(UserId{kAda});
      failures.push_back("answered");
    } catch (const std::runtime_error& failure) {
      failures.push_back(failure.what());
    }
  }
  const std::vector<PlayedDoor::Request> requests = door.requests();

  CHECK(first);
  CHECK(!second);
  CHECK_EQ(failures, (std::vector<std::string>{
                         "the roadmap service's footprint door answered 503, not 200",
                         "the roadmap service's footprint door answered 200 with no JSON object",
                         "the roadmap service's footprint door answered 200 with no boolean holds"}));
  CHECK_EQ(requests[0].head.substr(0, requests[0].head.find("\r\n")),
           "get /internal/accounts/" + kAda + "/footprint http/1.1");
}

TEST(roadmap_call_an_address_is_both_variables_or_neither_and_a_refusal_names_a_variable) {
  std::vector<std::string> refusals;
  const auto refusal = [&](const char* url, const char* secret) {
    try {
      RoadmapServiceAddress::from(url, secret);
      refusals.push_back("accepted");
    } catch (const std::invalid_argument& refused) {
      refusals.push_back(refused.what());
    }
  };

  const std::optional<RoadmapServiceAddress> off = RoadmapServiceAddress::from(nullptr, "");
  const std::optional<RoadmapServiceAddress> on = RoadmapServiceAddress::from("http://roadmap:8098/", "s3cret");
  refusal("http://roadmap:8098", nullptr);
  refusal("", "PRIVATE_SECRET");
  refusal("roadmap:8098", "PRIVATE_SECRET");
  refusal("http://roadmap:8098/internal", "PRIVATE_SECRET");
  refusal("http://roadmap:8098", "PRIVATE SECRET");

  CHECK(!off);
  REQUIRE(on.has_value());
  CHECK_EQ(on->url, std::string("http://roadmap:8098"));
  CHECK_EQ(refusals, (std::vector<std::string>{
                         "ROADMAP_INTERNAL_SECRET is required with ROADMAP_INTERNAL_URL",
                         "ROADMAP_INTERNAL_URL is required with ROADMAP_INTERNAL_SECRET",
                         "ROADMAP_INTERNAL_URL must be an http or https origin, such as http://roadmap:8098",
                         "ROADMAP_INTERNAL_URL must be an http or https origin, such as http://roadmap:8098",
                         "ROADMAP_INTERNAL_SECRET must hold no whitespace or control characters"}));
}

TEST(roadmap_call_the_sweep_finishes_what_an_answer_ended_and_moves_what_it_left_owed_erasures_in_their_own_lane) {
  FakeClock clock;
  const auto now = static_cast<std::int64_t>(clock.now);
  FakeCalls calls;
  calls.rows.emplace(1, owed(1, CallKind::revokeCredential, kSession, now));
  calls.rows.emplace(2, owed(2, CallKind::eraseAccount, kAda, now));
  calls.rows.emplace(3, owed(3, CallKind::putAccount, kAda, now - 1));
  calls.rows.emplace(4, owed(4, CallKind::putAccount, "4b1e0f9a-0000-4000-8000-000000000004", now));
  calls.rows.emplace(5, owed(5, CallKind::revokeCredential, "later", now + 1));
  FakeDoors doors;
  doors.answers = {DoorAnswer::answered(204), DoorAnswer::answered(400), DoorAnswer::unanswered("cut"),
                   DoorAnswer::answered(503)};
  FakeAcknowledgements acknowledgements;
  RoadmapCallSweep sweep{calls, doors, acknowledgements, clock};

  sweep.pass(Lane::prompt);
  sweep.pass(Lane::erasures);

  CHECK_EQ(doors.asked, (std::vector<std::string>{"revoke-credential " + kSession, "put-account " + kAda,
                                                  "put-account 4b1e0f9a-0000-4000-8000-000000000004",
                                                  "erase-account " + kAda}));
  CHECK_EQ(acknowledgements.finished, (std::vector<std::string>{"revoked " + kSession}));
  CHECK_EQ(rowsAsText(calls), (std::vector<std::string>{
                                  "erase-account " + kAda + " attempts=1 next=" + std::to_string(now + 1'000) + " last=503",
                                  "put-account " + kAda + " attempts=1 next=- last=400",
                                  "put-account 4b1e0f9a-0000-4000-8000-000000000004 attempts=1 next=" +
                                      std::to_string(now + 1'000) + " last=cut",
                                  "revoke-credential later attempts=0 next=" + std::to_string(now + 1) + " last="}));
}

TEST(roadmap_call_a_call_another_backend_moved_meanwhile_is_neither_finished_nor_moved_here) {
  FakeClock clock;
  const auto now = static_cast<std::int64_t>(clock.now);
  FakeCalls calls;
  calls.rows.emplace(1, owed(1, CallKind::eraseAccount, kAda, now));
  FakeDoors doors;
  doors.answers = {DoorAnswer::answered(204)};
  doors.meanwhile = [&] { calls.rows.at(1).version += 1; };
  FakeAcknowledgements acknowledgements;
  RoadmapCallSweep sweep{calls, doors, acknowledgements, clock};

  sweep.pass(Lane::erasures);

  CHECK_EQ(acknowledgements.finished, (std::vector<std::string>{"erased " + kAda}));
  CHECK_EQ(calls.rows.size(), std::size_t{1});
  CHECK_EQ(calls.rows.at(1).attempts, 0);
  CHECK_EQ(*calls.rows.at(1).nextAtMs, now + 30'000 + OwedRoadmapCall::kLeaseSlackMs);
}

namespace {
// Every line logged while it lives, appended to `text`.
struct Logged {
  trantor::Logger::LogLevel level = trantor::Logger::logLevel();
  explicit Logged(std::string& text) {
    trantor::Logger::setLogLevel(trantor::Logger::kInfo);
    trantor::Logger::setOutputFunction([&text](const char* message, std::uint64_t length) { text.append(message, length); },
                                       [] {});
  }
  ~Logged() {
    trantor::Logger::setOutputFunction([](const char* message, std::uint64_t length) { fwrite(message, 1, length, stdout); },
                                       [] { fflush(stdout); });
    trantor::Logger::setLogLevel(level);
  }
};
}

// A kind this image does not call is reported in the first pass that meets it, and never again by this process, however
// often the sweep passes it by.
TEST(roadmap_call_the_sweep_reports_each_kind_it_does_not_call_once) {
  FakeClock clock;
  FakeCalls calls;
  calls.otherKinds = {"release-fence"};
  FakeDoors doors;
  FakeAcknowledgements acknowledgements;
  RoadmapCallSweep sweep{calls, doors, acknowledgements, clock};

  std::string logged;
  {
    const Logged capture{logged};
    sweep.pass(Lane::prompt);
    sweep.pass(Lane::prompt);
    calls.otherKinds = {"later-kind", "release-fence"};
    sweep.pass(Lane::prompt);
    sweep.pass(Lane::erasures);
  }

  std::vector<std::string> reported;
  const std::string marker = "owed calls of kind ";
  for (std::size_t at = logged.find(marker); at != std::string::npos; at = logged.find(marker, at + 1)) {
    const std::size_t from = at + marker.size();
    reported.push_back(logged.substr(from, logged.find(',', from) - from));
  }
  CHECK_EQ(reported, (std::vector<std::string>{"release-fence", "later-kind"}));
}
