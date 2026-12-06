#include "products/gym/coach/AbilityCatalog.h"

#include "platform/adapters/json/JsonText.h"
#include "products/gym/adapters/mcp/GymToolCatalog.h"
#include "platform/domain/sync/Jcs.h"
#include "test/testing.h"

#include <map>
#include <set>
#include <string>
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

TEST(gym_ability_catalog_offers_appendix_c_minus_withheld_and_seats_each_ability) {
  const AbilityCatalog& catalog = gymAbilityCatalog();
  CHECK_EQ(catalog.abilities().size(), gymToolCatalog().size());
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

// The catalog file is the catalog of record: every ability the C++ table holds carries its class, agent and seats.
TEST(gym_ability_catalog_class_agent_and_seats_are_the_catalog_file_s) {
  const Json::Value catalog = sync::parseJson(catalog3Text());
  std::map<std::string, Json::Value> pinned;
  for (const Json::Value& ability : catalog["abilities"]) pinned.emplace(ability["name"].asString(), ability);
  for (const Ability& ability : gymAbilityCatalog().abilities()) {
    const auto found = pinned.find(ability.name());
    if (found == pinned.end()) {
      ::testing::fail(("catalog/3 holds no " + ability.name()).c_str(), __FILE__, __LINE__);
      continue;
    }
    Json::Value table(Json::objectValue);
    table["class"] = std::string(nameOf(ability.cls));
    table["agent"] = std::string(nameOf(ability.agent));
    table["seats"] = ability.seats == AbilitySeats::bound ? "bound" : "any";
    Json::Value json(Json::objectValue);
    for (const char* field : {"class", "agent", "seats"}) json[field] = found->second[field];
    if (table != json)
      ::testing::fail((ability.name() + " drifts from catalog/3: the table says " + dump(table) + ", the file " +
                       dump(json)).c_str(),
                      __FILE__, __LINE__);
  }
}
