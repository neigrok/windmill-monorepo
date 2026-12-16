#include "platform/domain/sync/Shape.h"

#include "platform/domain/sync/Jcs.h"
#include "platform/domain/sync/Wire.h"
#include "products/probe/ProbeRegistry.h"
#include "test/testing.h"

#include <string>

// What the golden corpus does not pin about §6.1 step 2's shape: of a server origin's writes, a number of an integer
// domain past the safe integers (§9.1) and a whole put whose stamps are not all null or all one stamp; of a restore, the
// clamp on a revival's times (§6.4).

using namespace wm;
using namespace wm::sync;

namespace {

// The code shapeIntent refuses a server origin's write of run.endedAt with, or "shaped".
std::string shapeOfEndedAt(const std::string& endedAt) {
  Json::Value intent = parseJson(R"({"scope": "self/probe", "d": [{"t": "run", "id": "run00001", "born": "2000:0:r_aaaaaaaaaaaa",
      "f": {"endedAt": [0, null]}}]})");
  intent["d"][0]["f"]["endedAt"][0] = parseJson(endedAt);
  try {
    shapeIntent(probe::registry(), intent, Sender{UserId{"A"}, true}, 1'000'000, 300'000);
  } catch (const Refusal& refusal) {
    return refusal.refused.code;
  }
  return "shaped";
}

// The code shapeIntent refuses a server origin's put of the wholePut type fact with, or "shaped".
std::string shapeOfServerFact(const std::string& lifeStamp, const std::string& valueStamp) {
  const Json::Value intent = parseJson(R"({"scope": "self/probe", "d": [{"t": "fact", "id": "2027-01-15", "life": ["alive", )" + lifeStamp +
                                       R"(], "f": {"value": [80, )" + valueStamp + R"(], "at": [5000, )" + lifeStamp + "]}}]}");
  try {
    shapeIntent(probe::registry(), intent, Sender{UserId{"A"}, true}, 1'000'000, 300'000);
  } catch (const Refusal& refusal) {
    return refusal.refused.code;
  }
  return "shaped";
}

}

TEST(shape_admits_an_integer_domain_up_to_the_largest_safe_integer_and_refuses_one_past_it_invalid) {
  CHECK_EQ(shapeOfEndedAt("9007199254740991"), std::string("shaped"));
  CHECK_EQ(shapeOfEndedAt("9007199254740992"), std::string("invalid"));
  CHECK_EQ(shapeOfEndedAt("18446744073709551615"), std::string("invalid"));
  CHECK_EQ(shapeOfEndedAt("1e300"), std::string("invalid"));
  CHECK_EQ(shapeOfEndedAt("2.5"), std::string("invalid"));
}

TEST(shape_admits_a_server_origin_s_whole_put_only_at_one_stamp_or_all_null) {
  CHECK_EQ(shapeOfServerFact("null", "null"), std::string("shaped"));
  CHECK_EQ(shapeOfServerFact(R"("5000:0:srv")", R"("5000:0:srv")"), std::string("shaped"));
  CHECK_EQ(shapeOfServerFact("null", R"("5000:0:srv")"), std::string("invalid"));
  CHECK_EQ(shapeOfServerFact(R"("5000:0:srv")", "null"), std::string("invalid"));
}

// No registry keeps a `time` on a keyed type yet, so the probe's day is given one here.
TEST(shape_clamps_the_times_a_restore_creates_and_revives_a_record_with_past_the_skew_bound) {
  Json::Value document = parseJson(probe::registryText());
  for (Json::Value& type : document["types"]) {
    if (type["type"] == "day") type["fields"]["wokeAt"] = parseJson(R"({"kind": "time", "writer": "client"})");
  }
  const Registry registry{document};
  const Json::Value intent = parseJson(R"({"scope": "self/probe", "cmd": {"name": "probe.restore", "args": {"expectedEpoch": "ep-1", "operations": [
      {"kind": "createRecord", "t": "run", "id": "run00001", "values": {"f": {"startedAt": 1300000}}},
      {"kind": "createRecord", "t": "run", "id": "run00002", "values": {"f": {"startedAt": 1300001}}},
      {"kind": "field", "t": "day", "id": "2000-01-01", "slot": {"kind": "life"}, "expected": {"kind": "stamp", "stamp": "1000:0:srv"},
       "before": "alive", "values": {"f": {"wokeAt": 1300000}}},
      {"kind": "field", "t": "day", "id": "2000-01-02", "slot": {"kind": "life"}, "expected": {"kind": "stamp", "stamp": "1000:0:srv"},
       "before": "alive", "values": {"f": {"wokeAt": 1300001}}}]}}})");

  const Shaped shaped = shapeIntent(registry, intent, Sender{UserId{"A"}, false}, 1'000'000, 300'000);

  Json::Value times(Json::arrayValue);
  for (const Json::Value& op : shaped.intent.cmd->args["operations"]) times.append(op["values"]["f"]);
  CHECK_EQ(jcs(times), std::string(R"([{"startedAt":1300000},{"startedAt":1000000},{"wokeAt":1300000},{"wokeAt":1000000}])"));
}

TEST(shape_counts_default_text_replacement_metadata_in_canonical_effect_bytes) {
  const ScopeKey scope = ScopeKey::overlay(UserId{"A"}, "b_00000001");
  Delta delta{.t = "mark", .id = RecordId(std::string("oak"))};
  delta.x.emplace("memo", TextWrite{.text = "one two", .replacement = true});
  Json::Value envelope(Json::objectValue);
  envelope["scope"] = scope.text();
  envelope["delta"] = effectWire(probe::registry(), scope, delta, true);
  const auto expected = R"({"delta":{"id":"oak","t":"mark","x":{"memo":{"archive":{},"archiveNonempty":false,"replace":true,"text":"one two"}}},"scope":"acct:A/overlay/b_00000001"})";
  CHECK_EQ(jcs(envelope), expected);
  CHECK_EQ(jcs(envelope).size(), 153u);
}
