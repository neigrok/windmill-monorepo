#include "products/gym/sync/GymRules.h"

#include "products/gym/sync/GymProduct.h"
#include "platform/application/WriteObservation.h"
#include "test/platform/application/sync/SyncWorld.h"
#include "test/platform/application/sync/SyncCorpusRunners.h"
#include "test/testing.h"
#include "test/SyncCorpus.h"

using namespace wm;
using namespace wm::sync;
using namespace wm::gym::engine;

TEST(gym_import_receipts_compare_raw_arguments) {
  const auto vectors = corpus::readCorpusFile(WM_SYNC_CONTRACT_DIR "/corpus/gym/admit.json");
  Json::Value input = vectors[0]["input"];
  input["intent"] = parseJson(R"({"scope":"self/gym","cmd":{"name":"gym.importSession","args":{"id":"session0099","startedAt":1760007200000,"finishedAt":1760010800000,"sets":[]}}})");
  wm::sync::test::FakeWorld world(sync::test::WorldProduct::gym);
  const auto first = wm::sync::test::gymAdmitVector(world, input);
  CHECK_EQ(first["result"]["s"].asString(), std::string("ok"));
  input["state"] = first["state"];
  const auto replay = wm::sync::test::gymAdmitVector(world, input);
  CHECK_EQ(jcs(replay["state"]), jcs(first["state"]));
  input["intent"]["cmd"]["args"]["routineId"] = "routine0001";
  CHECK_EQ(wm::sync::test::gymAdmitVector(world, input)["result"]["code"].asString(), std::string("payload-conflict"));
}

TEST(gym_prefs_keep_unwritten_defaults_off_the_wire) {
  wm::sync::test::FakeWorld world(sync::test::WorldProduct::gym);
  const Json::Value input = parseJson(R"({"state":{"epoch":"ep-1","clock":{"ms":0,"counter":0}},"origin":{"kind":"replica","account":"A","replica":"r_aaaaaaaaaaaa","n":1},"intent":{"scope":"self/gym","d":[{"t":"prefs","id":"prefs","f":{"units":["lb","1000:0:r_aaaaaaaaaaaa"]}}]},"serverNow":1000})");
  const auto after = wm::sync::test::gymAdmitVector(world, input);
  CHECK_EQ(after["result"]["s"].asString(), std::string("ok"));
  CHECK_EQ(jcs(after["state"]["rows"]["acct:A/gym"][0]["f"]), std::string(R"({"units":["lb","1000:0:r_aaaaaaaaaaaa"]})"));
}

TEST(gym_additive_correction_keeps_more_than_two_hundred_standing_sets) {
  Json::Value input;
  for (const auto& vector : corpus::readCorpusFile(WM_SYNC_CONTRACT_DIR "/corpus/gym/admit.json")) {
    if (vector["name"] == "an additive correction keeps unnamed sets and creates the missing set with its note") input = vector["input"];
  }
  REQUIRE(input.isObject());
  auto& rows = input["state"]["rows"]["acct:A/gym"];
  Json::Value source;
  for (const auto& row : rows) if (row["t"] == "set" && row["id"] == "set00000001") source = row;
  REQUIRE(source.isObject());
  for (int number = 3; number <= 201; ++number) {
    auto row = source;
    row["id"] = "standing_" + std::to_string(number);
    row["seq"] = number + 10;
    row["v"]["setNumber"] = number;
    rows.append(row);
  }
  std::vector<Json::Value> standing(rows.begin(), rows.end());
  input["state"]["scopes"]["acct:A/gym"]["seq"] = 211;
  input["state"]["scopes"]["acct:A/gym"]["digest"] = scopeDigest(standing).hex();
  input["intent"]["cmd"]["args"]["sets"][0]["setNumber"] = 202;
  wm::sync::test::FakeWorld world(sync::test::WorldProduct::gym);
  const auto after = wm::sync::test::gymAdmitVector(world, input);
  REQUIRE_EQ(after["result"]["s"].asString(), std::string("ok"));
  std::map<std::string, Json::Value> actual;
  for (const auto& row : after["state"]["rows"]["acct:A/gym"]) if (row["t"] == "set") actual.emplace(row["id"].asString(), row);
  CHECK_EQ(actual.size(), 202U);
  for (const auto& row : standing) if (row["t"] == "set") CHECK_EQ(jcs(actual.at(row["id"].asString())), jcs(row));
  CHECK_EQ(actual.at("set00000009")["v"]["setNumber"].asInt(), 202);
  input["state"] = after["state"];
  CHECK_EQ(jcs(wm::sync::test::gymAdmitVector(world, input)["state"]), jcs(after["state"]));
}

// A refusal of a Coach message's calls or receipt, or of a load past the load bound, names its rule on the admission's
// line, so those refusals can be counted; another refusal of the same code names none, and no line carries any part of
// the message or the load.
TEST(gym_a_named_rule_refusal_names_its_rule_on_the_admission_line) {
  std::map<std::string, Json::Value> inputs;
  for (const auto& vector : corpus::readCorpusFile(WM_SYNC_CONTRACT_DIR "/corpus/gym/admit.json")) inputs[vector["name"].asString()] = vector["input"];
  wm::sync::test::FakeWorld world(sync::test::WorldProduct::gym);
  std::vector<std::string> lines;
  installWriteSink([&](const WriteCompletion& completion) {
    if (completion.operation != "sync.admit") return;
    Json::Value line = parseJson(writeCompletionJson(completion));
    line.removeMember("duration_ms");
    line.removeMember("request_id");
    lines.push_back(jcs(line));
  });
  for (const char* name : {"a receipt result whose id ends in a line break is refused invalid", "a call whose round is of another form is refused invalid",
                           "a new set of 2000.01 kg is invalid", "a fix moving a set's load past the bound is invalid",
                           "a routine created with a target of -2000.01 kg is invalid",
                           "apply of a workout proposal stored with a line past the bound is refused invalid",
                           "a lifter message beyond 8,000 bytes is refused invalid"})
    CHECK_EQ(wm::sync::test::gymAdmitVector(world, inputs.at(name))["result"]["code"].asString(), std::string("invalid"));
  installWriteSink({});
  const std::string shape = R"({"door":"sync","operation":"sync.admit","outcome":"invalid","product":"gym","rule":"coach-message-shape"})";
  const std::string bound = R"({"door":"sync","operation":"sync.admit","outcome":"invalid","product":"gym","rule":"load-bound"})";
  CHECK_EQ(lines, (std::vector<std::string>{shape, shape, bound, bound, bound, bound,
                                            R"({"door":"sync","operation":"sync.admit","outcome":"invalid","product":"gym"})"}));
}
