#include "platform/application/sync/KnownScopes.h"
#include "test/testing.h"

#include <optional>
#include <string>
#include <vector>

// INV-7(e) over a whole admission: what its caller may not read is absent to every step of it.

using namespace wm;
using namespace wm::sync;

TEST(a_tree_once_hidden_from_its_caller_stays_hidden_and_one_only_guarded_is_no_held_one) {
  const UserId john{"00000000-0000-4000-8000-000000000001"};
  const UserId jane{"00000000-0000-4000-8000-000000000002"};
  const ScopeKey key = ScopeKey::tree("b_00000001");
  const ScopeRow closed{.key = key, .owner = jane};
  ScopeRow open = closed;
  open.open = true;
  const ScopeLock read = ScopeLock::read(*accessOf(key, open.facts(), john).tree);
  const ScopeLock guard = ScopeLock::guard(*accessOf(key, open.facts(), john).tree);

  // Each step reads the tree, or holds it by a lock; none of them is nothing known yet.
  struct Step {
    std::optional<ScopeLock> lock;
    std::optional<ScopeRow> found;
  };
  const auto known = [&](const std::vector<Step>& steps) {
    KnownScopes scopes(john);
    for (const Step& step : steps) {
      if (step.lock) {
        scopes.hold(*step.lock, step.found);
      } else {
        scopes.see({key}, step.found ? std::map<ScopeKey, ScopeRow>{{key, *step.found}} : std::map<ScopeKey, ScopeRow>{});
      }
    }
    if (scopes.held(key)) return "held";
    if (scopes.find(key)) return "seen";
    if (scopes.hides(key)) return "hidden";
    return scopes.knows(key) ? "absent" : "unknown";
  };
  const Step seenOpen{std::nullopt, open};
  const Step seenClosed{std::nullopt, closed};
  const Step seenAbsent{std::nullopt, std::nullopt};

  const std::vector<std::string> told = {
      known({}),
      known({seenAbsent}),
      known({seenOpen}),
      known({seenOpen, seenAbsent}),
      known({seenOpen, {guard, open}}),
      known({seenOpen, {read, open}}),
      known({seenOpen, {read, std::nullopt}}),
      known({seenClosed}),
      known({seenClosed, seenOpen}),
      known({seenClosed, {read, open}}),
      known({seenOpen, {read, closed}}),
      known({seenOpen, {guard, closed}}),
  };
  CHECK_EQ(told, (std::vector<std::string>{"unknown", "absent", "seen", "absent", "seen", "held", "absent", "hidden", "hidden", "hidden", "hidden", "hidden"}));
}
