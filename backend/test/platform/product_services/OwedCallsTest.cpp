#include "platform/application/WorkerPool.h"
#include "platform/product_services/CallAttempts.h"
#include "platform/product_services/CallSweep.h"
#include "platform/product_services/OwedCalls.h"
#include "platform/product_services/RoadmapSignupFork.h"
#include "platform/product_services/ServiceDoorsClient.h"
#include "platform/product_services/ServiceSettings.h"

#include "test/PlayedDoor.h"
#include "test/testing.h"

#include <trantor/net/EventLoopThread.h>
#include <trantor/utils/Logger.h>

#include <algorithm>
#include <array>
#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <deque>
#include <functional>
#include <future>
#include <map>
#include <mutex>
#include <optional>
#include <stdexcept>
#include <string>
#include <thread>
#include <utility>
#include <vector>

// The calls owed to a product service: their backoff and status classes, the settings that configure each service, the
// client over a played door, the sweep over fakes of the store, the doors and the platform's follow-ups, and the sign-up
// fork the roadmap service describes and plants.
using namespace wm;
using namespace wm::product_services;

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
struct FakeCalls : OwedCalls {
  std::map<std::int64_t, OwedCall> rows;
  std::vector<std::string> otherKinds;

  std::vector<OwedCall> due(ProductService service, Lane lane, std::int64_t nowMs, int limit) override {
    const std::vector<CallKind> kinds = calledKinds(service, lane);
    std::vector<OwedCall> found;
    for (const auto& [id, call] : rows)
      if (call.service == service && call.nextAtMs && *call.nextAtMs <= nowMs && static_cast<int>(found.size()) < limit &&
          std::find(kinds.begin(), kinds.end(), call.kind) != kinds.end())
        found.push_back(call);
    return found;
  }
  std::vector<std::string> otherKindsDue(ProductService, std::int64_t) override { return otherKinds; }
  std::optional<OwedCall> claimUnclaimedPlant(const UserId& account, const std::string& source,
                                                     std::int64_t nowMs) override {
    for (auto& [id, call] : rows)
      if (call.kind == CallKind::plantSignupFork && call.target == OwedCall::plantTarget(account, source) &&
          call.version == 0) {
        OwedCall claimed = call.claimed(nowMs);
        claimed.version = call.version + 1;
        call = claimed;
        return claimed;
      }
    return std::nullopt;
  }
  std::optional<OwedCall> update(const OwedCall& call) override {
    const auto row = rows.find(call.id);
    if (row == rows.end() || row->second.version != call.version) return std::nullopt;
    OwedCall written = call;
    written.version = call.version + 1;
    row->second = written;
    return written;
  }
  bool remove(const OwedCall& call) override {
    const auto row = rows.find(call.id);
    if (row == rows.end() || row->second.version != call.version) return false;
    rows.erase(row);
    return true;
  }
  Acknowledgement acknowledge(const OwedCall& call) override {
    const auto row = rows.find(call.id);
    if (row == rows.end() || row->second.version != call.version) return Acknowledgement::moved;

    std::vector<OwedCall> ending;
    for (const auto& [id, owed] : rows)
      if (owed.kind == call.kind && owed.target == call.target) ending.push_back(owed);
    if (call.completes(ending)) return Acknowledgement::last;

    row->second.acknowledged = true;
    row->second.nextAtMs = std::nullopt;
    ++row->second.version;
    return Acknowledgement::awaited;
  }
  bool removeEnding(const OwedCall& call) override {
    const auto row = rows.find(call.id);
    if (row == rows.end() || row->second.version != call.version) return false;
    std::erase_if(rows, [&call](const auto& entry) {
      return entry.second.kind == call.kind && entry.second.target == call.target;
    });
    return true;
  }
};

// The service, answering each call with the next answer queued and keeping what it was asked, as kind and target. Where
// `meanwhile` is set it runs inside the first call or description, as another backend would while this one waits.
struct FakeDoors : ServiceDoors, SignupForkDoor {
  std::deque<DoorAnswer> answers;
  std::vector<std::string> asked;
  std::function<void()> meanwhile;
  DoorAnswer call(const OwedCall& owed) override {
    asked.push_back(std::string(kindName(owed.kind)) + " " + owed.target);
    if (meanwhile) std::exchange(meanwhile, {})();
    DoorAnswer answer = answers.front();
    answers.pop_front();
    return answer;
  }
  // A description, answered from the same queue and kept as the source described.
  DoorAnswer describe(const std::string& source) override {
    asked.push_back("describe " + source);
    if (meanwhile) std::exchange(meanwhile, {})();
    DoorAnswer answer = answers.front();
    answers.pop_front();
    return answer;
  }
};

struct FakeAcknowledgements : ServiceAcknowledgements {
  std::vector<std::string> finished;
  void accountErased(const UserId& account, UnixMs) override { finished.push_back("erased " + account.str()); }
  void credentialRevoked(const std::string& id) override { finished.push_back("revoked " + id); }
};

OwedCall owed(std::int64_t id, CallKind kind, const std::string& target, std::int64_t nextAtMs,
              ProductService service = ProductService::roadmap) {
  return OwedCall{id, service, kind, target, "", 0, nextAtMs, "", 0};
}

// Every answer a sign-in's plant hands on, as the copy or `none`, in order.
struct Answered {
  std::mutex mutex;
  std::condition_variable handed;
  std::vector<std::string> copies;

  SignupFork::Planted planted() {
    return [this](const std::optional<std::string>& copy) {
      std::lock_guard lock{mutex};
      copies.push_back(copy.value_or("none"));
      handed.notify_all();
    };
  }
  // The first answer, or `unanswered` where none came within `limit`.
  std::string copy(std::chrono::milliseconds limit = std::chrono::seconds(10)) {
    std::unique_lock lock{mutex};
    if (!handed.wait_for(lock, limit, [this] { return !copies.empty(); })) return "unanswered";
    return copies.front();
  }
  std::vector<std::string> all() {
    std::lock_guard lock{mutex};
    return copies;
  }
};

// Every description a fork's describe hands on, as title and meta or `none`, in order, and the thread each came on.
struct AnsweredDescription {
  std::mutex mutex;
  std::condition_variable handed;
  std::vector<std::string> descriptions;
  std::vector<std::thread::id> threads;

  SignupFork::Described described() {
    return [this](const std::optional<ForkDescription>& description) {
      std::lock_guard lock{mutex};
      descriptions.push_back(description ? description->title + ", " + description->meta : "none");
      threads.push_back(std::this_thread::get_id());
      handed.notify_all();
    };
  }
  // The first description, or `unanswered` where none came within `limit`.
  std::string words(std::chrono::milliseconds limit) {
    std::unique_lock lock{mutex};
    if (!handed.wait_for(lock, limit, [this] { return !descriptions.empty(); })) return "unanswered";
    return descriptions.front();
  }
  std::vector<std::string> all() {
    std::lock_guard lock{mutex};
    return descriptions;
  }
  std::vector<std::thread::id> handedOn() {
    std::lock_guard lock{mutex};
    return threads;
  }
};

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

TEST(owed_call_an_owed_call_waits_a_second_doubling_to_five_minutes) {
  OwedCall call = owed(1, CallKind::revokeCredential, kSession, 0);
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

TEST(owed_call_each_kind_reads_its_doors_status_classes) {
  const std::vector<DoorAnswer> answers{DoorAnswer::answered(200), DoorAnswer::answered(204), DoorAnswer::answered(404),
                                        DoorAnswer::answered(409), DoorAnswer::answered(410), DoorAnswer::answered(400),
                                        DoorAnswer::answered(503), DoorAnswer::answered(401), DoorAnswer::answered(500),
                                        DoorAnswer::unanswered("timeout")};
  std::vector<std::string> read;
  for (const CallKind kind : {CallKind::putAccount, CallKind::eraseAccount, CallKind::revokeCredential,
                              CallKind::plantSignupFork, CallKind::releaseFence, CallKind::putEchoes}) {
    std::string line(kindName(kind));
    for (const DoorAnswer& answer : answers) line += " " + answer.word() + "=" + verdictWord(owed(1, kind, kAda, 0).verdictOn(answer));
    read.push_back(line);
  }

  CHECK_EQ(read, (std::vector<std::string>{
                     "put-account 200=fault 204=done 404=fault 409=fault 410=done 400=stopped 503=transient 401=fault "
                     "500=fault timeout=transient",
                     "erase-account 200=fault 204=done 404=fault 409=fault 410=fault 400=stopped 503=transient 401=fault "
                     "500=fault timeout=transient",
                     "revoke-credential 200=fault 204=done 404=fault 409=fault 410=fault 400=fault 503=transient 401=fault "
                     "500=fault timeout=transient",
                     "plant-signup-fork 200=done 204=fault 404=done 409=done 410=fault 400=done 503=transient 401=fault "
                     "500=fault timeout=transient",
                     "release-fence 200=fault 204=done 404=fault 409=fault 410=fault 400=stopped 503=transient 401=fault "
                     "500=fault timeout=transient",
                     "put-echoes 200=fault 204=done 404=fault 409=fault 410=done 400=stopped 503=transient 401=fault "
                     "500=fault timeout=transient"}));
  CHECK_EQ(owed(1, CallKind::eraseAccount, kAda, 0).deadlineMs(), std::int64_t{30'000});
  CHECK_EQ(owed(1, CallKind::plantSignupFork, kAda, 0).deadlineMs(), std::int64_t{5'000});
  CHECK_EQ(owed(1, CallKind::putAccount, kAda, 0).deadlineMs(), std::int64_t{2'000});
  CHECK_EQ(owed(1, CallKind::revokeCredential, kAda, 0).deadlineMs(), std::int64_t{2'000});
  CHECK_EQ(owed(1, CallKind::releaseFence, kAda, 0).deadlineMs(), std::int64_t{2'000});
  CHECK_EQ(owed(1, CallKind::putEchoes, kAda, 0).deadlineMs(), std::int64_t{2'000});
  CHECK(kindFrom("release-fence") == std::optional<CallKind>{CallKind::releaseFence});
  CHECK(kindFrom("put-echoes") == std::optional<CallKind>{CallKind::putEchoes});
}

TEST(owed_call_each_service_is_called_only_for_what_it_takes) {
  std::vector<std::string> called;
  for (const ProductService service : kProductServices)
    for (const Lane lane : kLanes) {
      std::string line = productServiceName(service);
      for (const CallKind kind : calledKinds(service, lane)) line += " " + std::string(kindName(kind));
      called.push_back(line);
    }

  CHECK_EQ(called, (std::vector<std::string>{"roadmap put-account revoke-credential release-fence",
                                             "roadmap plant-signup-fork", "roadmap erase-account",
                                             "gym put-account revoke-credential release-fence", "gym", "gym erase-account",
                                             "journal put-account revoke-credential release-fence put-echoes", "journal",
                                             "journal erase-account"}));
}

// Both fork doors send the secret and JSON and keep a whole answer's body; a cut body is a fault, a hang ends at 2 s.
TEST(owed_call_the_client_plants_and_describes_a_fork_and_keeps_only_a_whole_answers_body) {
  Json::Value receipt(Json::objectValue);
  receipt["tree"] = "t_0000000000000002";
  Json::Value words(Json::objectValue);
  words["title"] = "Big task";
  words["meta"] = "2 steps";
  const std::string cut = "HTTP/1.1 200 Played\r\nContent-Length: 40\r\nConnection: close\r\n\r\n{\"tree\"";
  PlayedDoor door{{PlayedDoor::reply(200, receipt), cut, PlayedDoor::reply(200, words), std::nullopt}};
  ServiceDoorsClient client{ProductService::roadmap, ServiceAddress{door.url(), "played-secret"}};
  OwedCall plant = owed(1, CallKind::plantSignupFork, kAda + "/t_0000000000000001", 0);
  plant.body = R"({"account":")" + kAda + R"(","source":"t_0000000000000001"})";

  const DoorAnswer planted = client.call(plant);
  const DoorAnswer cutShort = client.call(plant);
  const DoorAnswer described = client.describe("t_0000000000000001");
  const auto began = std::chrono::steady_clock::now();
  const DoorAnswer hung = client.describe("t_0000000000000001");
  const auto waited = std::chrono::steady_clock::now() - began;
  const std::vector<PlayedDoor::Request> requests = door.requests();

  CHECK_EQ(planted.word() + " " + planted.body, std::string(R"(200 {"tree":"t_0000000000000002"})"));
  CHECK_EQ(cutShort.word() + " " + cutShort.body, std::string("cut "));
  CHECK_EQ(described.word() + " " + described.body, std::string(R"(200 {"meta":"2 steps","title":"Big task"})"));
  CHECK_EQ(hung.word() + " " + hung.body, std::string("timeout "));
  CHECK(waited < std::chrono::milliseconds(ServiceDoorsClient::kDescribeDeadlineMs + 1'000));
  REQUIRE_EQ(requests.size(), std::size_t{4});
  CHECK_EQ(requests[0].head.substr(0, requests[0].head.find("\r\n")), std::string("post /internal/signup-forks http/1.1"));
  CHECK((requests[0].head + "\r\n").find("\r\nauthorization: bearer played-secret\r\n") != std::string::npos);
  CHECK(requests[0].head.find("\r\ncontent-type: application/json") != std::string::npos);
  CHECK_EQ(requests[0].body, plant.body);
  CHECK_EQ(requests[1].body, plant.body);
  CHECK_EQ(requests[2].head.substr(0, requests[2].head.find("\r\n")),
           std::string("post /internal/signup-forks/describe http/1.1"));
  CHECK((requests[2].head + "\r\n").find("\r\nauthorization: bearer played-secret\r\n") != std::string::npos);
  CHECK_EQ(requests[2].body, std::string(R"({"source":"t_0000000000000001"})"));
}

TEST(owed_call_the_client_calls_each_door_with_the_secret_and_reads_every_answer_in_turn) {
  const std::string cut = "HTTP/1.1 503 Played\r\nContent-Length: 40\r\nConnection: close\r\n\r\nPRIVATE";
  PlayedDoor door{{PlayedDoor::raw(204, ""), PlayedDoor::raw(410, ""), PlayedDoor::raw(400, "PRIVATE_BODY"),
                   PlayedDoor::raw(503, ""), PlayedDoor::raw(500, "PRIVATE_BODY"), std::nullopt, cut,
                   PlayedDoor::raw(204, ""), PlayedDoor::raw(204, ""), PlayedDoor::raw(204, ""), PlayedDoor::raw(204, "")}};
  ServiceDoorsClient client{ProductService::journal, ServiceAddress{door.url(), "played-secret"}};
  OwedCall put = owed(1, CallKind::putAccount, kAda, 0);
  put.body = R"({"name":"Ada Lovelace"})";

  std::vector<std::string> answers;
  for (int asked = 0; asked < 7; ++asked) answers.push_back(client.call(put).word());
  const DoorAnswer erased = client.call(owed(2, CallKind::eraseAccount, kAda, 0));
  const DoorAnswer revoked = client.call(owed(3, CallKind::revokeCredential, kSession, 0));
  OwedCall release = owed(4, CallKind::releaseFence, kAda, 0);
  release.body = OwedCall::fenceBody(FenceOrder{5});
  const DoorAnswer released = client.call(release);
  OwedCall echoes = owed(5, CallKind::putEchoes, kAda, 0, ProductService::journal);
  echoes.body = OwedCall::echoesBody(true, 1'798'761'600'000);
  const DoorAnswer answered = client.call(echoes);
  const std::vector<PlayedDoor::Request> requests = door.requests();

  CHECK_EQ(answers, (std::vector<std::string>{"204", "410", "400", "503", "500", "timeout", "cut"}));
  CHECK_EQ(erased.word(), std::string("204"));
  CHECK_EQ(revoked.word(), std::string("204"));
  CHECK_EQ(released.word(), std::string("204"));
  CHECK_EQ(answered.word(), std::string("204"));
  REQUIRE_EQ(requests.size(), std::size_t{11});
  CHECK_EQ(requests[0].head.substr(0, requests[0].head.find("\r\n")), "put /internal/accounts/" + kAda + " http/1.1");
  CHECK((requests[0].head + "\r\n").find("\r\nauthorization: bearer played-secret\r\n") != std::string::npos);
  CHECK(requests[0].head.find("\r\ncontent-type: application/json") != std::string::npos);
  CHECK_EQ(requests[0].body, std::string(R"({"name":"Ada Lovelace"})"));
  CHECK_EQ(requests[7].head.substr(0, requests[7].head.find("\r\n")), "delete /internal/accounts/" + kAda + " http/1.1");
  CHECK_EQ(requests[7].body, std::string());
  CHECK_EQ(requests[8].head.substr(0, requests[8].head.find("\r\n")),
           "post /internal/credentials/" + kSession + "/revoke http/1.1");
  CHECK((requests[8].head + "\r\n").find("\r\nauthorization: bearer played-secret\r\n") != std::string::npos);
  CHECK_EQ(requests[9].head.substr(0, requests[9].head.find("\r\n")), "delete /internal/accounts/" + kAda + "/fence http/1.1");
  CHECK((requests[9].head + "\r\n").find("\r\nauthorization: bearer played-secret\r\n") != std::string::npos);
  CHECK(requests[9].head.find("\r\ncontent-type: application/json") != std::string::npos);
  CHECK_EQ(requests[9].body, std::string(R"({"order":5})"));
  CHECK_EQ(requests[10].head.substr(0, requests[10].head.find("\r\n")), "put /internal/accounts/" + kAda + "/echoes http/1.1");
  CHECK((requests[10].head + "\r\n").find("\r\nauthorization: bearer played-secret\r\n") != std::string::npos);
  CHECK_EQ(requests[10].body, std::string(R"({"answeredAt":1798761600000,"on":true})"));
}

TEST(owed_call_a_footprint_reads_holds_only_from_a_whole_200_answer) {
  Json::Value holds(Json::objectValue);
  holds["holds"] = true;
  Json::Value empty(Json::objectValue);
  empty["holds"] = false;
  PlayedDoor door{{PlayedDoor::reply(200, holds), PlayedDoor::reply(200, empty), PlayedDoor::raw(500, ""),
                   PlayedDoor::raw(200, "PRIVATE not json"), PlayedDoor::raw(200, R"({"holds":"no"})")}};
  ServiceDoorsClient client{ProductService::roadmap, ServiceAddress{door.url(), "played-secret"}};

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
                         "the roadmap service's footprint door answered 500, not 200",
                         "the roadmap service's footprint door answered 200 with no JSON object",
                         "the roadmap service's footprint door answered 200 with no boolean holds"}));
  CHECK_EQ(requests[0].head.substr(0, requests[0].head.find("\r\n")),
           "get /internal/accounts/" + kAda + "/footprint http/1.1");
}

// The fence is the footprint's question asked by POST under the link's order, read as strictly: a link's locked ask,
// never its pre-check. Only the service's refusal of the order answers superseded; a busy service and an ask nobody
// answered throw unanswered, worded from it.
TEST(owed_call_a_fence_is_asked_by_post_under_its_order_and_reads_holds_only_from_a_whole_200_answer) {
  Json::Value holds(Json::objectValue);
  holds["holds"] = true;
  Json::Value fenced(Json::objectValue);
  fenced["holds"] = false;
  Json::Value superseded(Json::objectValue);
  superseded["code"] = "fence-superseded";
  superseded["error"] = "PRIVATE";
  Json::Value conflict(Json::objectValue);
  conflict["code"] = "conflict";
  Json::Value busy(Json::objectValue);
  busy["code"] = "busy";
  PlayedDoor door{{PlayedDoor::reply(200, fenced), PlayedDoor::reply(200, holds), PlayedDoor::reply(409, superseded),
                   PlayedDoor::reply(409, conflict), PlayedDoor::reply(503, busy), PlayedDoor::raw(404, ""),
                   PlayedDoor::raw(200, R"({"holds":"no"})"), std::nullopt}};
  ServiceDoorsClient client{ProductService::roadmap, ServiceAddress{door.url(), "played-secret"}};

  const FenceAnswer first = client.fenceUnlessHolding(UserId{kAda}, FenceOrder{5});
  const FenceAnswer second = client.fenceUnlessHolding(UserId{kAda}, FenceOrder{6});
  const FenceAnswer third = client.fenceUnlessHolding(UserId{kAda}, FenceOrder{7});
  std::vector<std::string> failures;
  for (int asked = 0; asked < 5; ++asked) {
    try {
      client.fenceUnlessHolding(UserId{kAda}, FenceOrder{7});
      failures.push_back("answered");
    } catch (const FootprintUnanswered& unanswered) {
      failures.push_back(std::string("unanswered: ") + unanswered.what());
    } catch (const std::runtime_error& failure) {
      failures.push_back(failure.what());
    }
  }
  const std::vector<PlayedDoor::Request> requests = door.requests();

  CHECK(first == FenceAnswer::fenced);
  CHECK(second == FenceAnswer::holds);
  CHECK(third == FenceAnswer::superseded);
  CHECK_EQ(failures, (std::vector<std::string>{
                         "the roadmap service's fence door answered 409, not 200",
                         "unanswered: the roadmap service is busy or stopping and did not answer the fence",
                         "the roadmap service's fence door answered 404, not 200",
                         "the roadmap service's fence door answered 200 with no boolean holds",
                         "unanswered: the roadmap service did not answer the fence: timeout"}));
  REQUIRE_EQ(requests.size(), std::size_t{8});
  CHECK_EQ(requests[0].head.substr(0, requests[0].head.find("\r\n")), "post /internal/accounts/" + kAda + "/fence http/1.1");
  CHECK((requests[0].head + "\r\n").find("\r\nauthorization: bearer played-secret\r\n") != std::string::npos);
  CHECK(requests[0].head.find("\r\ncontent-type: application/json") != std::string::npos);
  CHECK_EQ(requests[0].body + " " + requests[1].body + " " + requests[2].body,
           std::string(R"({"order":5} {"order":6} {"order":7})"));
}

TEST(owed_call_each_service_has_an_address_of_two_variables_or_none_and_a_platform_secret_of_its_own) {
  const ServiceSettings off = ServiceSettings::from({{ProductService::roadmap, nullptr, "", ""}, {ProductService::gym}});
  const ServiceSettings answeredOnly =
      ServiceSettings::from({{ProductService::roadmap, nullptr, nullptr, "roadmap-platform"}});
  const ServiceSettings all = ServiceSettings::from(
      {{ProductService::roadmap, "http://roadmap:8098/", "roadmap-internal", "roadmap-platform"},
       {ProductService::gym, "http://gym:8098", "gym-internal", "gym-platform"},
       {ProductService::journal, "https://journal:8098", "journal-internal", "journal-platform"}});

  CHECK(off.called().empty());
  CHECK(off.platformSecrets.empty());
  CHECK(answeredOnly.called().empty());
  CHECK(answeredOnly.platformSecrets == (std::map<ProductService, std::string>{{ProductService::roadmap, "roadmap-platform"}}));
  CHECK(all.called() == (std::vector<ProductService>{ProductService::roadmap, ProductService::gym, ProductService::journal}));
  CHECK_EQ(all.addresses.at(ProductService::roadmap).url + " " + all.addresses.at(ProductService::gym).secret + " " +
               all.platformSecrets.at(ProductService::journal),
           std::string("http://roadmap:8098 gym-internal journal-platform"));
}

TEST(owed_call_a_half_configured_service_a_malformed_value_and_two_equal_secrets_are_refused_naming_only_variables) {
  std::vector<std::string> refusals;
  const auto refuse = [&](const std::vector<ServiceVariables>& variables) {
    try {
      ServiceSettings::from(variables);
      refusals.push_back("accepted");
    } catch (const std::invalid_argument& refused) {
      refusals.push_back(refused.what());
    }
  };

  refuse({{ProductService::roadmap, "http://roadmap:8098"}});
  refuse({{ProductService::gym, "", "PRIVATE_SECRET"}});
  refuse({{ProductService::roadmap, "roadmap:8098", "PRIVATE_SECRET"}});
  refuse({{ProductService::journal, "http://journal:8098/internal", "PRIVATE_SECRET"}});
  refuse({{ProductService::roadmap, "http://roadmap:8098", "PRIVATE SECRET"}});
  refuse({{ProductService::gym, nullptr, nullptr, "PRIVATE\nSECRET"}});
  refuse({{ProductService::roadmap, nullptr, nullptr, "PRIVATE_SECRET"}, {ProductService::gym, nullptr, nullptr, "PRIVATE_SECRET"}});
  refuse({{ProductService::roadmap, "http://roadmap:8098", "PRIVATE_SECRET"},
          {ProductService::journal, "http://journal:8098", "PRIVATE_SECRET"}});
  refuse({{ProductService::journal, "http://journal:8098", "PRIVATE_SECRET", "PRIVATE_SECRET"}});

  CHECK_EQ(refusals, (std::vector<std::string>{
                         "ROADMAP_INTERNAL_SECRET is required with ROADMAP_INTERNAL_URL",
                         "GYM_INTERNAL_URL is required with GYM_INTERNAL_SECRET",
                         "ROADMAP_INTERNAL_URL must be an http or https origin, such as http://roadmap:8098",
                         "JOURNAL_INTERNAL_URL must be an http or https origin, such as http://journal:8098",
                         "ROADMAP_INTERNAL_SECRET must hold no whitespace or control characters",
                         "GYM_PLATFORM_SECRET must hold no whitespace or control characters",
                         "ROADMAP_PLATFORM_SECRET and GYM_PLATFORM_SECRET hold one secret: each door must open to a secret of "
                         "its own",
                         "ROADMAP_INTERNAL_SECRET and JOURNAL_INTERNAL_SECRET hold one secret: each door must open to a "
                         "secret of its own",
                         "JOURNAL_INTERNAL_SECRET and JOURNAL_PLATFORM_SECRET hold one secret: each door must open to a "
                         "secret of its own"}));
}

TEST(owed_call_the_sweep_finishes_what_an_answer_ended_and_moves_what_it_left_owed_erasures_in_their_own_lane) {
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
  CallAttempts attempts{calls, doors, acknowledgements, clock};
  CallSweep sweep{ProductService::roadmap, calls, attempts, clock};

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

TEST(owed_call_a_call_another_backend_moved_meanwhile_is_neither_finished_nor_moved_here) {
  FakeClock clock;
  const auto now = static_cast<std::int64_t>(clock.now);
  FakeCalls calls;
  calls.rows.emplace(1, owed(1, CallKind::eraseAccount, kAda, now));
  FakeDoors doors;
  doors.answers = {DoorAnswer::answered(204)};
  doors.meanwhile = [&] { calls.rows.at(1).version += 1; };
  FakeAcknowledgements acknowledgements;
  CallAttempts attempts{calls, doors, acknowledgements, clock};
  CallSweep sweep{ProductService::roadmap, calls, attempts, clock};

  sweep.pass(Lane::erasures);

  CHECK(acknowledgements.finished.empty());
  CHECK_EQ(calls.rows.size(), std::size_t{1});
  CHECK_EQ(calls.rows.at(1).attempts, 0);
  CHECK_EQ(*calls.rows.at(1).nextAtMs, now + 30'000 + OwedCall::kLeaseSlackMs);
}

namespace {
// Every line logged while it lives, appended to `text`.
struct Logged {
  trantor::Logger::LogLevel level = trantor::Logger::logLevel();
  std::mutex mutex;
  explicit Logged(std::string& text) {
    trantor::Logger::setLogLevel(trantor::Logger::kInfo);
    trantor::Logger::setOutputFunction(
        [this, &text](const char* message, std::uint64_t length) {
          std::lock_guard lock{mutex};
          text.append(message, length);
        },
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
TEST(owed_call_the_sweep_reports_each_kind_it_does_not_call_once) {
  FakeClock clock;
  FakeCalls calls;
  calls.otherKinds = {"release-fence"};
  FakeDoors doors;
  FakeAcknowledgements acknowledgements;
  CallAttempts attempts{calls, doors, acknowledgements, clock};
  CallSweep sweep{ProductService::roadmap, calls, attempts, clock};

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

namespace {
// Each line `logged` holds of a `kind` call, as its level and its fields up to the outcome.
std::vector<std::string> callLines(const std::string& logged, const std::string& kind) {
  std::vector<std::string> lines;
  const std::string marker = "roadmap call=" + kind + " ";
  std::size_t from = 0;
  for (std::size_t end = logged.find('\n'); end != std::string::npos; from = end + 1, end = logged.find('\n', from)) {
    const std::string line = logged.substr(from, end - from);
    const std::size_t at = line.find(marker);
    if (at == std::string::npos) continue;

    std::string level = "-";
    for (const char* known : {"INFO", "WARN", "ERROR"})
      if (line.find(std::string(" ") + known + " ") != std::string::npos) level = known;
    const std::string fields = line.substr(at + marker.size());
    const std::size_t outcome = fields.find("outcome=");
    lines.push_back(level + " " + fields.substr(0, fields.find(' ', outcome)));
  }
  return lines;
}
}

// Every refusal ends a plant, logged by its code: a bug of ours as an error, a copy the person never gets as a warning.
TEST(owed_call_plants_run_in_a_lane_of_their_own_and_end_on_a_receipt_or_a_refusal) {
  FakeClock clock;
  const auto now = static_cast<std::int64_t>(clock.now);
  FakeCalls calls;
  for (std::int64_t id = 1; id <= 7; ++id)
    calls.rows.emplace(id, owed(id, CallKind::plantSignupFork, kAda + "/t_000000000000000" + std::to_string(id), now));
  calls.rows.emplace(8, owed(8, CallKind::putAccount, kAda, now));
  calls.rows.emplace(9, owed(9, CallKind::revokeCredential, kSession, now));
  calls.rows.emplace(10, owed(10, CallKind::eraseAccount, kAda, now));
  FakeDoors doors;
  doors.answers = {DoorAnswer::answered(200, R"({"tree":"t_0000000000000009"})"),
                   DoorAnswer::answered(409, R"({"code":"not-a-root","error":"PRIVATE"})"),
                   DoorAnswer::answered(409, R"({"code":"source-moved","error":"PRIVATE"})"),
                   DoorAnswer::answered(409, R"({"code":"copy-gone","error":"PRIVATE"})"),
                   DoorAnswer::answered(409, R"({"code":"fork-failed","error":"PRIVATE"})"),
                   DoorAnswer::answered(503, R"({"code":"busy","error":"PRIVATE"})"), DoorAnswer::unanswered("timeout")};
  FakeAcknowledgements acknowledgements;
  CallAttempts attempts{calls, doors, acknowledgements, clock};
  CallSweep sweep{ProductService::roadmap, calls, attempts, clock};

  std::string logged;
  {
    const Logged capture{logged};
    sweep.pass(Lane::plants);
  }

  std::vector<std::string> plants;
  for (int planted = 1; planted <= 7; ++planted)
    plants.push_back("plant-signup-fork " + kAda + "/t_000000000000000" + std::to_string(planted));
  CHECK_EQ(doors.asked, plants);
  CHECK(acknowledgements.finished.empty());
  CHECK_EQ(rowsAsText(calls), (std::vector<std::string>{
                                  "plant-signup-fork " + kAda + "/t_0000000000000006 attempts=1 next=" +
                                      std::to_string(now + 1'000) + " last=503",
                                  "plant-signup-fork " + kAda + "/t_0000000000000007 attempts=1 next=" +
                                      std::to_string(now + 1'000) + " last=timeout",
                                  "put-account " + kAda + " attempts=0 next=" + std::to_string(now) + " last=",
                                  "revoke-credential " + kSession + " attempts=0 next=" + std::to_string(now) + " last=",
                                  "erase-account " + kAda + " attempts=0 next=" + std::to_string(now) + " last="}));
  CHECK_EQ(callLines(logged, "plant-signup-fork"),
           (std::vector<std::string>{"INFO answer=200 outcome=done", "INFO answer=409 code=not-a-root outcome=done",
                                     "WARN answer=409 code=source-moved outcome=done",
                                     "WARN answer=409 code=copy-gone outcome=done",
                                     "ERROR answer=409 code=fork-failed outcome=done",
                                     "WARN answer=503 code=busy outcome=owed", "WARN answer=timeout outcome=owed"}));
  CHECK_EQ(logged.find("PRIVATE"), std::string::npos);
}

// Only a receipt names the copy: a 503, a 200 with no tree, a refusal naming a tree, a claimed plant and none owed do not.
TEST(owed_call_a_sign_in_makes_its_owed_plant_once_and_names_the_copy_only_from_a_receipt) {
  FakeClock clock;
  const auto now = static_cast<std::int64_t>(clock.now);
  FakeCalls calls;
  calls.rows.emplace(1, owed(1, CallKind::plantSignupFork, kAda + "/t_0000000000000001", now + 15'000));
  calls.rows.emplace(2, owed(2, CallKind::plantSignupFork, kAda + "/t_0000000000000002", now + 15'000));
  OwedCall attempted = owed(3, CallKind::plantSignupFork, kAda + "/t_0000000000000003", now + 1'000);
  attempted.attempts = 1;
  attempted.version = 2;
  calls.rows.emplace(3, attempted);
  calls.rows.emplace(4, owed(4, CallKind::plantSignupFork, kAda + "/t_0000000000000004", now + 15'000));
  calls.rows.emplace(5, owed(5, CallKind::plantSignupFork, kAda + "/t_0000000000000005", now + 15'000));
  FakeDoors doors;
  doors.answers = {DoorAnswer::answered(200, R"({"tree":"t_0000000000000009"})"), DoorAnswer::answered(503),
                   DoorAnswer::answered(200, "PRIVATE not a receipt"),
                   DoorAnswer::answered(409, R"({"code":"id-taken","tree":"t_0000000000000008"})")};
  FakeAcknowledgements acknowledgements;
  CallAttempts attempts{calls, doors, acknowledgements, clock};
  WorkerPool descriptionWorkers{"fork-descriptions-test", 1, 8};
  WorkerPool plantWorkers{"sign-in-plants-test", 1, 8};
  trantor::EventLoopThread deadlines;
  deadlines.run();
  RoadmapSignupFork fork{attempts, doors, descriptionWorkers, plantWorkers, *deadlines.getLoop(),
                         std::chrono::milliseconds{5'000}};

  std::vector<std::string> planted;
  for (const std::string source : {"t_0000000000000001", "t_0000000000000002", "t_0000000000000003", "t_0000000000000004",
                                   "t_0000000000000005", "t_0000000000000006"}) {
    Answered answered;
    fork.plant(source, UserId{kAda}, answered.planted());
    planted.push_back(answered.copy());
  }

  CHECK_EQ(planted, (std::vector<std::string>{"t_0000000000000009", "none", "none", "none", "none", "none"}));
  CHECK_EQ(doors.asked, (std::vector<std::string>{"plant-signup-fork " + kAda + "/t_0000000000000001",
                                                  "plant-signup-fork " + kAda + "/t_0000000000000002",
                                                  "plant-signup-fork " + kAda + "/t_0000000000000004",
                                                  "plant-signup-fork " + kAda + "/t_0000000000000005"}));
  CHECK_EQ(rowsAsText(calls), (std::vector<std::string>{
                                  "plant-signup-fork " + kAda + "/t_0000000000000002 attempts=1 next=" +
                                      std::to_string(now + 1'000) + " last=503",
                                  "plant-signup-fork " + kAda + "/t_0000000000000003 attempts=1 next=" +
                                      std::to_string(now + 1'000) + " last="}));
}

// A sign-in the plant workers cannot take answers plain at once, its plant left unclaimed for the sweep.
TEST(owed_call_a_sign_in_the_plant_workers_cannot_take_answers_plain_at_once_and_leaves_its_plant_owed) {
  FakeClock clock;
  const auto now = static_cast<std::int64_t>(clock.now);
  FakeCalls calls;
  for (std::int64_t id = 1; id <= 3; ++id)
    calls.rows.emplace(id, owed(id, CallKind::plantSignupFork, kAda + "/t_000000000000000" + std::to_string(id),
                                now + 15'000));
  std::promise<void> release;
  std::shared_future<void> released = release.get_future().share();
  FakeDoors doors;
  doors.answers = {DoorAnswer::answered(200, R"({"tree":"t_0000000000000008"})"),
                   DoorAnswer::answered(200, R"({"tree":"t_0000000000000009"})")};
  doors.meanwhile = [released] { released.wait(); };
  FakeAcknowledgements acknowledgements;
  CallAttempts attempts{calls, doors, acknowledgements, clock};
  WorkerPool descriptionWorkers{"fork-descriptions-test", 1, 1};
  WorkerPool plantWorkers{"sign-in-plants-test", 1, 1};
  trantor::EventLoopThread deadlines;
  deadlines.run();
  RoadmapSignupFork fork{attempts, doors, descriptionWorkers, plantWorkers, *deadlines.getLoop(),
                         std::chrono::milliseconds{5'000}};

  std::string logged;
  Answered first;
  Answered second;
  Answered third;
  {
    const Logged capture{logged};
    fork.plant("t_0000000000000001", UserId{kAda}, first.planted());
    while (plantWorkers.queued() != 0) std::this_thread::yield();
    fork.plant("t_0000000000000002", UserId{kAda}, second.planted());
    fork.plant("t_0000000000000003", UserId{kAda}, third.planted());
  }
  const std::string thirdAtOnce = third.copy(std::chrono::milliseconds{0});
  release.set_value();

  CHECK_EQ(thirdAtOnce, std::string("none"));
  CHECK_EQ((std::vector<std::string>{first.copy(), second.copy(), third.copy()}),
           (std::vector<std::string>{"t_0000000000000008", "t_0000000000000009", "none"}));
  CHECK_EQ(doors.asked, (std::vector<std::string>{"plant-signup-fork " + kAda + "/t_0000000000000001",
                                                  "plant-signup-fork " + kAda + "/t_0000000000000002"}));
  CHECK_EQ(rowsAsText(calls), (std::vector<std::string>{"plant-signup-fork " + kAda +
                                                        "/t_0000000000000003 attempts=0 next=" +
                                                        std::to_string(now + 15'000) + " last="}));
  CHECK_EQ(calls.rows.at(3).version, std::int64_t{0});
  CHECK(logged.find("roadmap service: a sign-in answers plain and leaves its plant owed to the sweep, the plant workers "
                    "full") != std::string::npos);
}

// A sign-in its deadline answered is answered once: its plant ending after hands nothing on, though it planted a copy.
TEST(owed_call_a_sign_in_its_deadline_answered_is_never_answered_again_by_its_plant) {
  FakeClock clock;
  const auto now = static_cast<std::int64_t>(clock.now);
  FakeCalls calls;
  calls.rows.emplace(1, owed(1, CallKind::plantSignupFork, kAda + "/t_0000000000000001", now + 15'000));

  std::promise<void> release;
  std::shared_future<void> released = release.get_future().share();
  FakeDoors doors;
  doors.answers = {DoorAnswer::answered(200, R"({"tree":"t_0000000000000009"})")};
  doors.meanwhile = [released] { released.wait(); };

  FakeAcknowledgements acknowledgements;
  CallAttempts attempts{calls, doors, acknowledgements, clock};
  WorkerPool descriptionWorkers{"fork-descriptions-test", 1, 1};
  WorkerPool plantWorkers{"sign-in-plants-test", 1, 1};
  trantor::EventLoopThread deadlines;
  deadlines.run();
  RoadmapSignupFork fork{attempts, doors, descriptionWorkers, plantWorkers, *deadlines.getLoop(),
                         std::chrono::milliseconds{100}};

  std::string logged;
  Answered answered;
  std::promise<void> plantEnded;
  std::promise<void> deadlineLogged;
  {
    const Logged capture{logged};
    fork.plant("t_0000000000000001", UserId{kAda}, answered.planted());
    const std::string atTheDeadline = answered.copy(std::chrono::seconds{5});

    release.set_value();
    REQUIRE(plantWorkers.post([&plantEnded] { plantEnded.set_value(); }));
    plantEnded.get_future().wait();
    deadlines.getLoop()->queueInLoop([&deadlineLogged] { deadlineLogged.set_value(); });
    deadlineLogged.get_future().wait();

    CHECK_EQ(atTheDeadline, std::string("none"));
  }

  CHECK_EQ(answered.all(), (std::vector<std::string>{"none"}));
  CHECK_EQ(doors.asked, (std::vector<std::string>{"plant-signup-fork " + kAda + "/t_0000000000000001"}));
  CHECK(calls.rows.empty());
  CHECK(logged.find("roadmap service: a sign-in answers plain at its plant's 100 ms deadline") != std::string::npos);
}

// A plant that reaches a worker after its deadline answered its sign-in never claims, so the sweep makes it unclaimed.
TEST(owed_call_a_plant_that_reaches_a_worker_after_its_sign_in_was_answered_is_never_claimed) {
  FakeClock clock;
  const auto now = static_cast<std::int64_t>(clock.now);
  FakeCalls calls;
  calls.rows.emplace(1, owed(1, CallKind::plantSignupFork, kAda + "/t_0000000000000001", now + 15'000));
  calls.rows.emplace(2, owed(2, CallKind::plantSignupFork, kAda + "/t_0000000000000002", now + 15'000));

  std::promise<void> release;
  std::shared_future<void> released = release.get_future().share();
  FakeDoors doors;
  doors.answers = {DoorAnswer::answered(200, R"({"tree":"t_0000000000000008"})"),
                   DoorAnswer::answered(200, R"({"tree":"t_0000000000000009"})")};
  doors.meanwhile = [released] { released.wait(); };

  FakeAcknowledgements acknowledgements;
  CallAttempts attempts{calls, doors, acknowledgements, clock};
  WorkerPool descriptionWorkers{"fork-descriptions-test", 1, 1};
  WorkerPool plantWorkers{"sign-in-plants-test", 1, 2};
  trantor::EventLoopThread deadlines;
  deadlines.run();
  RoadmapSignupFork fork{attempts, doors, descriptionWorkers, plantWorkers, *deadlines.getLoop(),
                         std::chrono::milliseconds{100}};

  std::string logged;
  Answered first;
  Answered second;
  std::promise<void> queueEnded;
  std::promise<void> deadlinesLogged;
  {
    const Logged capture{logged};
    fork.plant("t_0000000000000001", UserId{kAda}, first.planted());
    while (plantWorkers.queued() != 0) std::this_thread::yield();
    fork.plant("t_0000000000000002", UserId{kAda}, second.planted());
    const std::string secondAtTheDeadline = second.copy(std::chrono::seconds{5});

    REQUIRE(plantWorkers.post([&queueEnded] { queueEnded.set_value(); }));
    release.set_value();
    queueEnded.get_future().wait();
    deadlines.getLoop()->queueInLoop([&deadlinesLogged] { deadlinesLogged.set_value(); });
    deadlinesLogged.get_future().wait();

    CHECK_EQ(secondAtTheDeadline, std::string("none"));
  }

  CHECK_EQ((std::vector<std::string>{first.copy(), second.copy()}), (std::vector<std::string>{"none", "none"}));
  CHECK_EQ(doors.asked, (std::vector<std::string>{"plant-signup-fork " + kAda + "/t_0000000000000001"}));
  CHECK_EQ(rowsAsText(calls), (std::vector<std::string>{"plant-signup-fork " + kAda +
                                                        "/t_0000000000000002 attempts=0 next=" +
                                                        std::to_string(now + 15'000) + " last="}));
  CHECK_EQ(calls.rows.at(2).version, std::int64_t{0});
  CHECK(logged.find("roadmap service: a sign-in's plant reached a worker after its sign-in was answered, so it is left "
                    "owed to the sweep") != std::string::npos);
}

// A fork is described on a worker, never on the asking thread; the gate opens itself after 5 s, so a block fails here.
TEST(owed_call_a_fork_is_described_on_a_worker_and_never_on_the_thread_that_asks) {
  FakeClock clock;
  FakeCalls calls;

  std::promise<void> release;
  std::shared_future<void> released = release.get_future().share();
  FakeDoors doors;
  doors.answers = {DoorAnswer::answered(200, R"({"meta":"2 steps","title":"Big task"})")};
  doors.meanwhile = [released] { released.wait_for(std::chrono::seconds{5}); };

  FakeAcknowledgements acknowledgements;
  CallAttempts attempts{calls, doors, acknowledgements, clock};
  WorkerPool descriptionWorkers{"fork-descriptions-test", 1, 1};
  WorkerPool plantWorkers{"sign-in-plants-test", 1, 1};
  trantor::EventLoopThread deadlines;
  deadlines.run();
  RoadmapSignupFork fork{attempts, doors, descriptionWorkers, plantWorkers, *deadlines.getLoop(),
                         std::chrono::milliseconds{5'000}};

  AnsweredDescription answered;
  std::promise<void> describeEnded;
  fork.describe("t_0000000000000001", answered.described());
  const std::string whileTheServiceWaits = answered.words(std::chrono::milliseconds{0});

  release.set_value();
  answered.words(std::chrono::seconds{10});
  REQUIRE(descriptionWorkers.post([&describeEnded] { describeEnded.set_value(); }));
  describeEnded.get_future().wait();

  CHECK_EQ(whileTheServiceWaits, std::string("unanswered"));
  CHECK_EQ(answered.all(), (std::vector<std::string>{"Big task, 2 steps"}));
  CHECK(answered.handedOn() != (std::vector<std::thread::id>{std::this_thread::get_id()}));
}

// A fork link the description workers cannot take is described as nothing at once, and each description comes once.
TEST(owed_call_a_fork_link_the_description_workers_cannot_take_is_described_as_nothing_at_once) {
  FakeClock clock;
  FakeCalls calls;

  std::promise<void> release;
  std::shared_future<void> released = release.get_future().share();
  FakeDoors doors;
  doors.answers = {DoorAnswer::answered(200, R"({"meta":"2 steps","title":"Big task"})"),
                   DoorAnswer::answered(200, R"({"meta":"3 steps","title":"Small task"})")};
  doors.meanwhile = [released] { released.wait_for(std::chrono::seconds{5}); };

  FakeAcknowledgements acknowledgements;
  CallAttempts attempts{calls, doors, acknowledgements, clock};
  WorkerPool descriptionWorkers{"fork-descriptions-test", 1, 1};
  WorkerPool plantWorkers{"sign-in-plants-test", 1, 1};
  trantor::EventLoopThread deadlines;
  deadlines.run();
  RoadmapSignupFork fork{attempts, doors, descriptionWorkers, plantWorkers, *deadlines.getLoop(),
                         std::chrono::milliseconds{5'000}};

  std::string logged;
  AnsweredDescription first;
  AnsweredDescription second;
  AnsweredDescription third;
  {
    const Logged capture{logged};
    fork.describe("t_0000000000000001", first.described());
    REQUIRE(first.all().empty());
    while (descriptionWorkers.queued() != 0) std::this_thread::yield();
    fork.describe("t_0000000000000002", second.described());
    fork.describe("t_0000000000000003", third.described());
  }
  const std::vector<std::string> thirdAtOnce = third.all();

  std::promise<void> describesEnded;
  release.set_value();
  second.words(std::chrono::seconds{10});
  REQUIRE(descriptionWorkers.post([&describesEnded] { describesEnded.set_value(); }));
  describesEnded.get_future().wait();

  CHECK_EQ(thirdAtOnce, (std::vector<std::string>{"none"}));
  CHECK_EQ((std::vector<std::vector<std::string>>{first.all(), second.all(), third.all()}),
           (std::vector<std::vector<std::string>>{{"Big task, 2 steps"}, {"Small task, 3 steps"}, {"none"}}));
  CHECK_EQ(doors.asked, (std::vector<std::string>{"describe t_0000000000000001", "describe t_0000000000000002"}));
  CHECK(logged.find("roadmap service: a fork link mails plain at once, the description workers full") !=
        std::string::npos);
}

// Only a 200 with both words describes a fork; every other answer is one line naming neither the source nor the words.
TEST(owed_call_a_fork_is_described_only_by_the_services_words_and_every_other_answer_is_one_line) {
  FakeClock clock;
  FakeCalls calls;
  FakeDoors doors;
  doors.answers = {DoorAnswer::answered(200, R"({"meta":"2 steps","title":"Big task"})"), DoorAnswer::answered(404),
                   DoorAnswer::answered(400), DoorAnswer::answered(503), DoorAnswer::unanswered("timeout"),
                   DoorAnswer::answered(500), DoorAnswer::answered(200, R"({"title":"Big task"})")};
  FakeAcknowledgements acknowledgements;
  CallAttempts attempts{calls, doors, acknowledgements, clock};
  WorkerPool descriptionWorkers{"fork-descriptions-test", 1, 8};
  WorkerPool plantWorkers{"sign-in-plants-test", 1, 8};
  trantor::EventLoopThread deadlines;
  deadlines.run();
  RoadmapSignupFork fork{attempts, doors, descriptionWorkers, plantWorkers, *deadlines.getLoop(),
                         std::chrono::milliseconds{5'000}};

  std::string logged;
  std::array<AnsweredDescription, 7> answered;
  std::promise<void> describesEnded;
  {
    const Logged capture{logged};
    for (AnsweredDescription& description : answered) fork.describe("t_0000000000000001", description.described());
    REQUIRE(descriptionWorkers.post([&describesEnded] { describesEnded.set_value(); }));
    describesEnded.get_future().wait();
  }

  std::vector<std::vector<std::string>> described;
  for (AnsweredDescription& description : answered) described.push_back(description.all());
  CHECK_EQ(described, (std::vector<std::vector<std::string>>{{"Big task, 2 steps"}, {"none"}, {"none"}, {"none"},
                                                              {"none"}, {"none"}, {"none"}}));
  CHECK_EQ(doors.asked, std::vector<std::string>(7, "describe t_0000000000000001"));
  CHECK_EQ(callLines(logged, "describe-signup-fork"),
           (std::vector<std::string>{"INFO answer=200 outcome=described", "INFO answer=404 outcome=none",
                                     "INFO answer=400 outcome=none", "WARN answer=503 outcome=none",
                                     "WARN answer=timeout outcome=none", "ERROR answer=500 outcome=none",
                                     "ERROR answer=200 outcome=unreadable"}));
  CHECK_EQ(logged.find("t_0000000000000001"), std::string::npos);
  CHECK_EQ(logged.find("Big task"), std::string::npos);
}
