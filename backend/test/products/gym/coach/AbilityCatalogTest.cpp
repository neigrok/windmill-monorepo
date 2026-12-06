#include "products/gym/coach/AbilityCatalog.h"

#include "platform/adapters/json/JsonSchema.h"
#include "platform/adapters/json/JsonText.h"
#include "products/gym/adapters/mcp/GymToolCatalog.h"
#include "platform/domain/sync/Digest.h"
#include "platform/domain/sync/Jcs.h"
#include "test/testing.h"

#include <map>
#include <set>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

using namespace wm;
using namespace wm::gym;
using namespace wm::gym::coach;

namespace {

std::set<std::string> names(const std::vector<ToolDeclaration>& declarations) {
  std::set<std::string> out;
  for (const ToolDeclaration& declaration : declarations) out.insert(declaration.name());
  return out;
}

}  // namespace

// catalog/2 and catalog/3 offer one set of abilities, each over its own file's declarations.
TEST(gym_ability_catalog_offers_appendix_c_minus_withheld_and_seats_each_ability) {
  CHECK_EQ(gymAbilityCatalog().version(), 3);
  CHECK_EQ(gymAbilityCatalog().abilities().size(), gymToolCatalog().size());
  for (const int version : {2, 3}) {
    const AbilityCatalog& catalog = gymCatalogs().at(version);
    CHECK_EQ(catalog.version(), version);
    const std::set<std::string> anon = names(catalog.offered(Seat::anon));
    CHECK_EQ(anon, (std::set<std::string>{"list_exercises", "list_sessions", "get_session", "get_sessions", "last_time",
                                          "get_last_times", "list_routines", "get_stats", "list_notes", "list_bodyweight",
                                          "create_routine", "create_exercise", "propose_routine_change",
                                          "propose_routine_removal", "propose_workout_change"}));
    std::set<std::string> bound = anon;
    bound.insert({"save_note", "share_session", "revoke_share"});
    CHECK_EQ(names(catalog.offered(Seat::bound)), bound);

    // Every declared name the appendix withholds, or does not list, is offered on no seat.
    for (const char* withheld : {"start_session", "log_set", "log_sets", "import_session", "finish_session",
                                 "discard_session", "update_exercise"}) {
      REQUIRE(catalog.find(withheld));
      CHECK(catalog.find(withheld)->agent == AgentRule::withheld);
    }
    CHECK(catalog.find("propose_workout_change")->target == ProposalTarget::workout);
    CHECK(catalog.find("propose_routine_removal")->target == ProposalTarget::routine);
    CHECK(catalog.find("share_session")->host == AbilityHost::server);
    CHECK(catalog.find("revoke_share")->host == AbilityHost::server);
    CHECK(catalog.find("save_note")->seats == AbilitySeats::bound);
    CHECK(catalog.find("propose_routine_removal")->cls == AbilityClass::remove);
    CHECK(catalog.find("propose_routine_removal")->agent == AgentRule::proposes);
    CHECK_FALSE(catalog.find("get_record"));
  }

  // A catalog/1 turn is offered and gated by catalog/1: catalog.json's abilities but what catalog/2 added.
  const AbilityCatalog& second = gymCatalogs().at(2);
  const AbilityCatalog& first = gymCatalogs().at(1);
  CHECK_EQ(first.version(), 1);
  CHECK_EQ(first.abilities().size(), second.abilities().size() - 1);
  CHECK_FALSE(first.find("propose_workout_change"));
  std::set<std::string> older = names(second.offered(Seat::bound));
  older.erase("propose_workout_change");
  CHECK_EQ(names(first.offered(Seat::bound)), older);
  CHECK_EQ(sync::jcs(first.find("list_sessions")->declaration.descriptor),
           sync::jcs(second.find("list_sessions")->declaration.descriptor));
}

// Each catalog file is a catalog of record: every ability the C++ table holds carries its class, agent and seats.
TEST(gym_ability_catalog_class_agent_and_seats_are_each_catalog_file_s) {
  for (const auto& [version, text] : std::vector<std::pair<int, std::string_view>>{{2, catalog2Text()}, {3, catalog3Text()}}) {
    const Json::Value catalog = sync::parseJson(text);
    std::map<std::string, Json::Value> pinned;
    for (const Json::Value& ability : catalog["abilities"]) pinned.emplace(ability["name"].asString(), ability);
    for (const Ability& ability : gymCatalogs().at(version).abilities()) {
      const auto found = pinned.find(ability.name());
      if (found == pinned.end()) {
        ::testing::fail((catalog["catalog"].asString() + " holds no " + ability.name()).c_str(), __FILE__, __LINE__);
        continue;
      }
      Json::Value table(Json::objectValue);
      table["class"] = std::string(nameOf(ability.cls));
      table["agent"] = std::string(nameOf(ability.agent));
      table["seats"] = ability.seats == AbilitySeats::bound ? "bound" : "any";
      if (ability.since != 1) table["since"] = "catalog/" + std::to_string(ability.since);
      Json::Value json(Json::objectValue);
      for (const char* field : {"class", "agent", "seats", "since"})
        if (found->second.isMember(field)) json[field] = found->second[field];
      if (table != json)
        ::testing::fail((ability.name() + " drifts from " + catalog["catalog"].asString() + ": the table says " + dump(table) +
                         ", the file " + dump(json)).c_str(),
                        __FILE__, __LINE__);
    }
  }
}

TEST(gym_ability_catalog_marks_the_phone_creates_whose_ids_the_server_mints) {
  const AbilityCatalog& catalog = gymAbilityCatalog();
  for (const char* mints : {"create_routine", "create_exercise", "save_note", "propose_routine_change", "propose_routine_removal",
                            "propose_workout_change"})
    CHECK(catalog.find(mints)->mintsId());
  for (const char* keeps : {"share_session", "revoke_share", "list_routines", "last_time", "log_set"})
    CHECK_FALSE(catalog.find(keeps)->mintsId());
}

TEST(gym_ability_schema_check_validates_the_real_catalog_inputs) {
  const AbilityCatalog& catalog = gymCatalogs().at(2);
  const JsonSchema& routine = catalog.find("create_routine")->input;
  CHECK_EQ(routine.violation(parse(R"({"id":"rt_00000001","name":"Push A","position":0,"entries":[{"exerciseId":"bench-press","sets":[{"reps":5,"weightKg":80}],"restSeconds":120}]})")).value_or(""), std::string(""));
  CHECK_EQ(routine.violation(parse(R"({"id":"rt_00000001","name":"Push A","position":0,"entries":[{"exerciseId":"bench-press","sets":[]}]})")).value_or(""), std::string("entries[0].sets holds fewer than 1 items"));
  const JsonSchema& exercise = catalog.find("create_exercise")->input;
  CHECK_EQ(exercise.violation(parse(R"({"id":"ex_00000001","name":"Pause bench","pattern":"nope","equipment":"barbell"})")).value_or(""),
           std::string("pattern must be one of [\"squat\",\"hinge\",\"press\",\"pull\",\"carry\",\"core\",\"isolation\"]"));
}

// G-3's sentence is a gate refusal's text, so the check answers each served catalog's inputs byte for byte as it always
// has: each input schema against probing values, alone and as every property's value, top level and nested in a list.
// A catalog changed on purpose re-pins the digest.
TEST(gym_ability_input_checks_answer_every_served_catalog_as_pinned) {
  std::vector<Json::Value> probes;
  for (const char* text : {"null", "true", "false", "0", "-1", "1.5", "2147483648", R"("")", R"("x")", R"("rt_00000001")",
                           R"("bench-press")", "[]", "[1]", R"(["a","a"])", "{}", R"({"name":""})", R"({"name":"Push","entries":[]})",
                           R"({"sessionId":"s"})", R"({"limit":0})", R"({"limit":1000})",
                           R"({"entries":[{"exerciseId":"a","sets":[{"reps":0}]}]})", R"({"extra":1})"})
    probes.push_back(parse(text));
  std::string answers;
  std::size_t count = 0;
  for (int version : {1, 2, 3}) {
    for (const Ability& ability : gymCatalogs().at(version).abilities()) {
      const Json::Value& input = ability.declaration.descriptor["inputSchema"];
      std::vector<Json::Value> values = probes;
      for (const std::string& property : input["properties"].getMemberNames()) {
        for (const Json::Value& probe : probes) {
          Json::Value whole(Json::objectValue);
          for (const Json::Value& required : input["required"]) whole[required.asString()] = probe;
          whole[property] = probe;
          values.push_back(whole);
          Json::Value nested(Json::objectValue);
          nested[property].append(whole);
          values.push_back(nested);
        }
      }
      for (const Json::Value& value : values) {
        answers += "catalog/" + std::to_string(version) + " " + ability.name() + " " + sync::jcs(value) + " -> " +
                   ability.input.violation(value).value_or("takes the shape") + "\n";
        ++count;
      }
    }
  }
  CHECK_EQ(count, std::size_t(10296));
  CHECK_EQ(sync::sha256(answers).hex(), std::string("0fc3ef228aca14f5247b69e8a8a99d95d55477c6fde42b5b027a738d048909df"));
}
