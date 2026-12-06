#include "products/gym/coach/AbilityCatalog.h"

#include "products/gym/adapters/mcp/GymToolCatalog.h"

#include <algorithm>
#include <iterator>
#include <utility>

namespace wm::gym::coach {

namespace {

struct AppendixRow {
  const char* name;
  AbilityClass cls;
  AgentRule agent;
  AbilitySeats seats;
  AbilityHost host = AbilityHost::phone;
  int since = kOldestCatalog;
  ProposalTarget target = ProposalTarget::routine;
};

// Appendix C with the build's rulings applied: R1 keeps every log ability withheld, R2 runs the
// shares on the server, R3 makes save_note a bound seat's ability. catalog/2 adds propose_workout_change.
constexpr AppendixRow kAppendixC[] = {
    {"list_routines", AbilityClass::read, AgentRule::runs, AbilitySeats::any},
    {"list_exercises", AbilityClass::read, AgentRule::runs, AbilitySeats::any},
    {"list_sessions", AbilityClass::read, AgentRule::runs, AbilitySeats::any},
    {"get_session", AbilityClass::read, AgentRule::runs, AbilitySeats::any},
    {"get_sessions", AbilityClass::read, AgentRule::runs, AbilitySeats::any},
    {"last_time", AbilityClass::read, AgentRule::runs, AbilitySeats::any},
    {"get_last_times", AbilityClass::read, AgentRule::runs, AbilitySeats::any},
    {"get_stats", AbilityClass::read, AgentRule::runs, AbilitySeats::any},
    {"get_record", AbilityClass::read, AgentRule::runs, AbilitySeats::any},
    {"list_notes", AbilityClass::read, AgentRule::runs, AbilitySeats::any},
    {"list_bodyweight", AbilityClass::read, AgentRule::runs, AbilitySeats::any},
    {"get_preferences", AbilityClass::read, AgentRule::runs, AbilitySeats::any},
    {"create_routine", AbilityClass::add, AgentRule::runs, AbilitySeats::any},
    {"create_exercise", AbilityClass::add, AgentRule::runs, AbilitySeats::any},
    {"save_note", AbilityClass::add, AgentRule::runs, AbilitySeats::bound},
    {"share_session", AbilityClass::add, AgentRule::runs, AbilitySeats::bound, AbilityHost::server},
    {"share_log", AbilityClass::add, AgentRule::runs, AbilitySeats::bound, AbilityHost::server},
    {"propose_routine_change", AbilityClass::change, AgentRule::proposes, AbilitySeats::any},
    {"propose_routine_removal", AbilityClass::remove, AgentRule::proposes, AbilitySeats::any},
    {"propose_workout_change", AbilityClass::change, AgentRule::proposes, AbilitySeats::any, AbilityHost::phone, 2,
     ProposalTarget::workout},
    {"revoke_share", AbilityClass::remove, AgentRule::runs, AbilitySeats::bound, AbilityHost::server},
    {"start_session", AbilityClass::add, AgentRule::withheld, AbilitySeats::any},
    {"log_set", AbilityClass::add, AgentRule::withheld, AbilitySeats::any},
    {"log_sets", AbilityClass::add, AgentRule::withheld, AbilitySeats::any},
    {"import_session", AbilityClass::add, AgentRule::withheld, AbilitySeats::any},
    {"log_bodyweight", AbilityClass::add, AgentRule::withheld, AbilitySeats::any},
    {"finish_session", AbilityClass::change, AgentRule::withheld, AbilitySeats::any},
    {"fix_set", AbilityClass::change, AgentRule::withheld, AbilitySeats::any},
    {"correct_session", AbilityClass::change, AgentRule::withheld, AbilitySeats::any},
    {"update_exercise", AbilityClass::change, AgentRule::withheld, AbilitySeats::any},
    {"edit_note", AbilityClass::change, AgentRule::withheld, AbilitySeats::any},
    {"reorder_notes", AbilityClass::change, AgentRule::withheld, AbilitySeats::any},
    {"set_preferences", AbilityClass::change, AgentRule::withheld, AbilitySeats::any},
    {"delete_set", AbilityClass::remove, AgentRule::withheld, AbilitySeats::any},
    {"discard_session", AbilityClass::remove, AgentRule::withheld, AbilitySeats::any},
    {"delete_note", AbilityClass::remove, AgentRule::withheld, AbilitySeats::any},
    {"delete_bodyweight", AbilityClass::remove, AgentRule::withheld, AbilitySeats::any},
};

const AppendixRow* appendixRow(const std::string& name) {
  for (const AppendixRow& row : kAppendixC)
    if (name == row.name) return &row;
  return nullptr;
}

}  // namespace

std::string_view nameOf(AbilityClass cls) {
  switch (cls) {
    case AbilityClass::read: return "read";
    case AbilityClass::add: return "add";
    case AbilityClass::change: return "change";
    case AbilityClass::remove: return "remove";
  }
  return "read";
}

std::string_view nameOf(AgentRule rule) {
  switch (rule) {
    case AgentRule::runs: return "runs";
    case AgentRule::proposes: return "proposes";
    case AgentRule::withheld: return "withheld";
  }
  return "withheld";
}

bool Ability::mintsId() const {
  if (host != AbilityHost::phone || agent == AgentRule::withheld) return false;
  if (cls != AbilityClass::add && agent != AgentRule::proposes) return false;
  return declaration.descriptor["inputSchema"]["properties"].isMember("id");
}

AbilityCatalog AbilityCatalog::of(const std::vector<ToolDeclaration>& declarations, int version) {
  AbilityCatalog catalog;
  catalog.version_ = version;
  for (const ToolDeclaration& declaration : declarations) {
    Ability ability{declaration, JsonSchema(declaration.descriptor["inputSchema"])};
    if (const AppendixRow* row = appendixRow(declaration.name())) {
      ability.cls = row->cls;
      ability.agent = row->agent;
      ability.seats = row->seats;
      ability.host = row->host;
      ability.since = row->since;
      ability.target = row->target;
    }
    catalog.abilities_.push_back(std::move(ability));
  }
  return catalog;
}

AbilityCatalog AbilityCatalog::at(int version) const {
  AbilityCatalog older;
  older.version_ = version;
  for (const Ability& ability : abilities_)
    if (ability.since <= version) older.abilities_.push_back(ability);
  return older;
}

const Ability* AbilityCatalog::find(std::string_view name) const {
  for (const Ability& ability : abilities_)
    if (ability.name() == name) return &ability;
  return nullptr;
}

std::vector<ToolDeclaration> AbilityCatalog::offered(Seat seat) const {
  std::vector<ToolDeclaration> out;
  for (const Ability& ability : abilities_) {
    if (ability.agent == AgentRule::withheld) continue;
    if (ability.seats == AbilitySeats::bound && seat != Seat::bound) continue;
    out.push_back(ability.declaration);
  }
  return out;
}

ServedCatalogs::ServedCatalogs(AbilityCatalog second, AbilityCatalog third)
    : first_(second.at(1)), second_(std::move(second)), third_(std::move(third)) {}

const AbilityCatalog& ServedCatalogs::at(int version) const {
  if (version <= first_.version()) return first_;
  if (version == second_.version()) return second_;
  return third_;
}

namespace {

// The order catalog/1 and catalog/2 turns have always offered their tools in, so a released build's model request
// stays byte for byte what it was; catalog/3 follows its file.
constexpr const char* kReleasedOrder[] = {
    "list_exercises", "list_sessions", "get_session", "last_time", "list_routines", "get_stats", "list_notes",
    "list_bodyweight", "get_sessions", "get_last_times", "save_note", "start_session", "log_set", "finish_session",
    "create_routine", "propose_routine_change", "propose_workout_change", "create_exercise", "update_exercise",
    "share_session", "log_sets", "import_session", "discard_session", "propose_routine_removal", "revoke_share"};

std::vector<ToolDeclaration> inReleasedOrder(std::vector<ToolDeclaration> declarations) {
  const auto rank = [](const ToolDeclaration& declaration) {
    return std::ranges::find(kReleasedOrder, declaration.name()) - std::begin(kReleasedOrder);
  };
  std::ranges::stable_sort(declarations, {}, rank);
  return declarations;
}

}  // namespace

const ServedCatalogs& gymCatalogs() {
  static const ServedCatalogs catalogs{AbilityCatalog::of(inReleasedOrder(declarationsOf(catalog2Text())), 2),
                                       AbilityCatalog::of(gymToolCatalog(), 3)};
  return catalogs;
}

const AbilityCatalog& gymAbilityCatalog() { return gymCatalogs().at(kNewestCatalog); }

}
