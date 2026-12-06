#pragma once

#include "platform/ports/ToolHost.h"

#include <string>
#include <string_view>
#include <vector>

// The ability catalog of every door (gym Coach on the AI service §3): each tool catalog-3.json declares, with the class,
// agent rule and seats Appendix C gives it. AbilityCatalogTest pins the class, agent and seats to the file.

namespace wm::gym::coach {

enum class AbilityClass { read, add, change, remove };
enum class AgentRule { runs, proposes, withheld };
enum class AbilitySeats { any, bound };
// Whose store a device's Coach turn runs against: an account's, or a signed-out installation's.
enum class Seat { anon, bound };
// Where a device's turn runs the ability: on its replica, or — ruling R-9, shares being server records — through the
// share door.
enum class AbilityHost { phone, server };
// What a `proposes` ability proposes a change to: a turn holds one proposal for each.
enum class ProposalTarget { routine, workout };

std::string_view nameOf(AbilityClass cls);
std::string_view nameOf(AgentRule rule);

struct Ability {
  ToolDeclaration declaration;
  AbilityClass cls = AbilityClass::read;
  AgentRule agent = AgentRule::withheld;
  AbilitySeats seats = AbilitySeats::any;
  AbilityHost host = AbilityHost::phone;
  ProposalTarget target = ProposalTarget::routine;

  std::string name() const { return declaration.name(); }
};

class AbilityCatalog {
public:
  // Appendix C over the catalog file's declarations; a declared name the appendix does not list is withheld.
  static AbilityCatalog of(const std::vector<ToolDeclaration>& declarations);

  const std::vector<Ability>& abilities() const { return abilities_; }
  const Ability* find(std::string_view name) const;
  // The tool list a seat's turn offers the model: declared, not withheld, and admitting the seat.
  std::vector<ToolDeclaration> offered(Seat seat) const;

private:
  std::vector<Ability> abilities_;
};

// Appendix C over catalog/3, the catalog MCP declares.
const AbilityCatalog& gymAbilityCatalog();

}
