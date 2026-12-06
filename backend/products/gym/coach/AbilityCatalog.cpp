#include "products/gym/coach/AbilityCatalog.h"

#include "products/gym/adapters/mcp/GymToolCatalog.h"

#include <utility>

namespace wm::gym::coach {

namespace {

struct AppendixRow {
  const char* name;
  AbilityClass cls;
  AgentRule agent;
  AbilitySeats seats;
  AbilityHost host = AbilityHost::phone;
  ProposalTarget target = ProposalTarget::routine;
};

// Appendix C with the build's rulings applied: R1 keeps every log ability withheld, R2 runs the
// shares on the server, R3 makes save_note a bound seat's ability.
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
    {"propose_workout_change", AbilityClass::change, AgentRule::proposes, AbilitySeats::any, AbilityHost::phone,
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

AbilityCatalog AbilityCatalog::of(const std::vector<ToolDeclaration>& declarations) {
  AbilityCatalog catalog;
  for (const ToolDeclaration& declaration : declarations) {
    Ability ability{declaration};
    if (const AppendixRow* row = appendixRow(declaration.name())) {
      ability.cls = row->cls;
      ability.agent = row->agent;
      ability.seats = row->seats;
      ability.host = row->host;
      ability.target = row->target;
    }
    catalog.abilities_.push_back(std::move(ability));
  }
  return catalog;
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

const AbilityCatalog& gymAbilityCatalog() {
  static const AbilityCatalog catalog = AbilityCatalog::of(gymToolCatalog());
  return catalog;
}

}
