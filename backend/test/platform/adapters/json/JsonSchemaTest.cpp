#include "platform/adapters/json/JsonSchema.h"
#include "platform/adapters/json/JsonText.h"
#include "platform/domain/sync/Jcs.h"
#include "test/testing.h"

#include <algorithm>
#include <chrono>
#include <fstream>
#include <iterator>
#include <regex>
#include <stdexcept>
#include <string>

using namespace wm;

TEST(json_schema_check_names_the_first_break_at_every_depth) {
  const JsonSchema schema(parse(R"({
    "type":"object","additionalProperties":false,"required":["id","name","entries"],
    "properties":{
      "id":{"type":"string","minLength":8,"maxLength":64,"pattern":"^[A-Za-z0-9_-]{8,64}$"},
      "name":{"type":"string","maxLength":10},
      "position":{"type":"integer","minimum":0,"maximum":3},
      "kind":{"type":"string","enum":["a","b"]},
      "load":{"type":"number","multipleOf":0.5},
      "tags":{"type":"array","items":{"type":"string"},"minItems":1,"maxItems":2,"uniqueItems":true},
      "entries":{"type":"array","items":{"type":"object","additionalProperties":false,"required":["exerciseId"],
        "properties":{"exerciseId":{"type":"string"},"sets":{"type":"array","items":{"type":"object","additionalProperties":false,
          "properties":{"reps":{"type":"integer","minimum":1}}}}}}}
    }})"));
  const auto check = [&](const char* input) { return schema.violation(parse(input)).value_or(""); };
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push","entries":[{"exerciseId":"bench-press","sets":[{"reps":5}]}]})"), std::string(""));
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push"})"), std::string("the input is missing entries"));
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push","entries":[],"extra":1})"), std::string("the input does not take extra"));
  CHECK_EQ(check(R"({"id":"short","name":"Push","entries":[]})"), std::string("id is shorter than 8"));
  CHECK_EQ(check(R"({"id":"rt_0000000!","name":"Push","entries":[]})"), std::string("id does not match ^[A-Za-z0-9_-]{8,64}$"));
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push day of the week","entries":[]})"), std::string("name is longer than 10"));
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push","entries":[],"position":4})"), std::string("position is above 3"));
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push","entries":[],"position":1.5})"), std::string("position must be \"integer\", not number"));
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push","entries":[],"kind":"c"})"), std::string("kind must be one of [\"a\",\"b\"]"));
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push","entries":[],"load":0.75})"), std::string("load is not a multiple of 0.5"));
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push","entries":[],"tags":[]})"), std::string("tags holds fewer than 1 items"));
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push","entries":[],"tags":["x","x"]})"), std::string("tags repeats an item"));
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push","entries":[{"exerciseId":"a"},{"sets":[]}]})"), std::string("entries[1] is missing exerciseId"));
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push","entries":[{"exerciseId":"a","sets":[{"reps":0}]}]})"), std::string("entries[0].sets[0].reps is below 1"));
  CHECK_EQ(check(R"({"id":"rt_00000001","name":"Push","entries":[{"exerciseId":"a","sets":[{"tempo":3}]}]})"), std::string("entries[0].sets[0] does not take tempo"));
  CHECK_EQ(check(R"([])"), std::string("the input must be \"object\", not array"));
}

TEST(json_schema_check_follows_its_definitions_and_takes_any_of_their_shapes) {
  const JsonSchema schema(parse(R"({
    "type":"array","items":{"anyOf":[{"$ref":"#/$defs/served"},{"$ref":"#/$defs/counted"}]},
    "$defs":{
      "served":{"type":"object","additionalProperties":false,"required":["read"],"properties":{"read":{"type":"array","items":{"$ref":"#/$defs/id"}}}},
      "counted":{"type":"object","additionalProperties":false,"required":["read","truncated"],
        "properties":{"read":{"type":"integer","minimum":0},"truncated":{"enum":[true]}}},
      "id":{"type":"string","pattern":"^[a-z]{2}$"}
    }})"));
  const auto check = [&](const char* input) { return schema.violation(parse(input)).value_or(""); };
  CHECK_EQ(check(R"([{"read":["ab","cd"]},{"read":4,"truncated":true}])"), std::string(""));
  CHECK_EQ(check(R"([{"read":["ab"]},{"read":4}])"), std::string("[1] takes none of its 2 shapes"));
  CHECK_EQ(check(R"([{"read":["abc"]}])"), std::string("[0] takes none of its 2 shapes"));
  CHECK_EQ(check(R"([{"read":["ab"],"truncated":true}])"), std::string("[0] takes none of its 2 shapes"));
  CHECK_EQ(JsonSchema(parse(R"({"$ref":"#/$defs/id","$defs":{"id":{"type":"string","pattern":"^[a-z]{2}$"}}})")).violation(parse(R"("abc")")).value_or(""),
           std::string("the input does not match ^[a-z]{2}$"));
  CHECK_EQ(JsonSchema(parse(R"({"$ref":"#/$defs/missing"})")).violation(parse(R"("ab")")).value_or(""), std::string("the input names no definition #/$defs/missing"));
}

// A check follows `$ref` and anyOf on the value itself, so a chain of them that came back would never end, and such a
// schema is refused as it is read; so is a pattern that does not compile. A definition met again through items or
// properties reads a smaller value each time, and is read.
TEST(json_schema_refuses_as_it_is_read_a_schema_whose_check_could_not_end) {
  const auto refusal = [](const char* text) -> std::string {
    try {
      (void)JsonSchema(parse(text));
      return "";
    } catch (const std::invalid_argument& refused) {
      return refused.what();
    }
  };
  CHECK_EQ(refusal(R"({"$ref":"#/$defs/a","$defs":{"a":{"$ref":"#/$defs/a"}}})"), std::string("#/$defs/a refers back to itself"));
  CHECK_EQ(refusal(R"({"$defs":{"a":{"anyOf":[{"type":"string"},{"$ref":"#/$defs/b"}]},"b":{"$ref":"#/$defs/a"}}})"),
           std::string("#/$defs/a refers back to itself"));
  CHECK_EQ(refusal(R"({"$defs":{"list":{"type":"array","items":{"$ref":"#/$defs/list"}}}})"), std::string(""));
  bool unreadablePattern = false;
  try {
    (void)JsonSchema(parse(R"({"properties":{"id":{"type":"string","pattern":"("}}})"));
  } catch (const std::regex_error&) {
    unreadablePattern = true;
  }
  CHECK(unreadablePattern);
  const JsonSchema tree(parse(R"({"$ref":"#/$defs/node","$defs":{"node":{"type":"object","additionalProperties":false,
    "properties":{"child":{"$ref":"#/$defs/node"}}}}})"));
  CHECK_EQ(tree.violation(parse(R"({"child":{"child":{}}})")).value_or(""), std::string(""));
  CHECK_EQ(tree.violation(parse(R"({"child":{"child":{"leaf":1}}})")).value_or(""), std::string("child.child does not take leaf"));
}

// The sync door checks a Coach message's calls and receipt on every push; at their registers' bounds they name 3,680
// patterned ids. A pattern compiled per id cost libstdc++ about 97 ms a message; compiled as the schema is read, a few.
TEST(json_schema_checks_a_coach_message_at_its_bounds_in_a_few_milliseconds) {
#ifndef __OPTIMIZE__
  SKIP("a timing holds only in an optimized build");
#endif
  std::ifstream file(WM_GYM_DOMAIN_DIR "/coach-message.schema.json");
  const JsonSchema shapes(parse(std::string{std::istreambuf_iterator<char>(file), std::istreambuf_iterator<char>()}));
  const auto id = [](std::size_t ordinal, std::size_t width) {
    std::string text(width, 'a');
    for (std::size_t digit = 0; digit < width && ordinal; ++digit, ordinal /= 26) text[width - 1 - digit] = char('a' + ordinal % 26);
    return text;
  };
  Json::Value call = parse(R"({"callId":"c","created":[],"name":"n","outcome":"ok","read":{"sessions":[],"sets":[],"weeks":[]}})");
  for (std::size_t ordinal = 0; ordinal < 2970; ++ordinal) call["read"]["sets"].append(id(ordinal, 8));
  Json::Value receipt = parse(R"({"read":{"sets":0,"sessions":0,"weeks":0},"results":[]})");
  for (std::size_t ordinal = 0; ordinal < 710; ++ordinal) {
    Json::Value result(Json::objectValue);
    result["t"] = "note";
    result["id"] = id(ordinal, ordinal < 26 ? 1 : ordinal < 702 ? 2 : 3);
    receipt["results"].append(result);
  }
  Json::Value message(Json::objectValue);
  message["calls"].append(call);
  message["receipt"] = receipt;
  REQUIRE_EQ(sync::jcs(message["calls"]).size(), std::size_t(32768));
  REQUIRE_EQ(sync::jcs(message["receipt"]).size(), std::size_t(16366));
  double best = 1e9;
  for (int run = 0; run < 5; ++run) {
    const auto started = std::chrono::steady_clock::now();
    CHECK_EQ(shapes.violation(message).value_or(""), std::string(""));
    best = std::min(best, std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - started).count());
  }
  if (best >= 25) ::testing::fail(("the best of five checks took " + std::to_string(best) + " ms").c_str(), __FILE__, __LINE__);
}
