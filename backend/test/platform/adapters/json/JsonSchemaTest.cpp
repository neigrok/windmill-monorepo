#include "platform/adapters/json/JsonSchema.h"
#include "platform/adapters/json/JsonText.h"
#include "test/testing.h"

#include <string>

using namespace wm;

TEST(json_schema_check_names_the_first_break_at_every_depth) {
  const Json::Value schema = parse(R"({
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
    }})");
  const auto check = [&](const char* input) { return schemaViolation(schema, parse(input)).value_or(""); };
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
  const Json::Value schema = parse(R"({
    "type":"array","items":{"anyOf":[{"$ref":"#/$defs/served"},{"$ref":"#/$defs/counted"}]},
    "$defs":{
      "served":{"type":"object","additionalProperties":false,"required":["read"],"properties":{"read":{"type":"array","items":{"$ref":"#/$defs/id"}}}},
      "counted":{"type":"object","additionalProperties":false,"required":["read","truncated"],
        "properties":{"read":{"type":"integer","minimum":0},"truncated":{"enum":[true]}}},
      "id":{"type":"string","pattern":"^[a-z]{2}$"}
    }})");
  const auto check = [&](const char* input) { return schemaViolation(schema, parse(input)).value_or(""); };
  CHECK_EQ(check(R"([{"read":["ab","cd"]},{"read":4,"truncated":true}])"), std::string(""));
  CHECK_EQ(check(R"([{"read":["ab"]},{"read":4}])"), std::string("[1] takes none of its 2 shapes"));
  CHECK_EQ(check(R"([{"read":["abc"]}])"), std::string("[0] takes none of its 2 shapes"));
  CHECK_EQ(check(R"([{"read":["ab"],"truncated":true}])"), std::string("[0] takes none of its 2 shapes"));
  CHECK_EQ(schemaViolation(parse(R"({"$ref":"#/$defs/id","$defs":{"id":{"type":"string","pattern":"^[a-z]{2}$"}}})"), parse(R"("abc")")).value_or(""),
           std::string("the input does not match ^[a-z]{2}$"));
  CHECK_EQ(schemaViolation(parse(R"({"$ref":"#/$defs/missing"})"), parse(R"("ab")")).value_or(""), std::string("the input names no definition #/$defs/missing"));
}
