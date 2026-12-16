#include "platform/domain/sync/Scope.h"
#include "test/testing.h"

#include <optional>
#include <string>
#include <vector>

// D-4: what each caller may do with a product, a tree and an overlay of it.

using namespace wm;
using namespace wm::sync;

namespace {

// What an access lets its caller do: read, write, learn of a death; and what refuses his write.
std::string answerOf(const Access& access, const ScopeKey& target) {
  std::string answer = access.read ? "read" : access.gone ? "gone" : "hidden";
  if (access.tree && access.tree->tree() != target.governingTree()) answer += " through another tree";
  if (!access.write) return answer + ", " + access.refusal;
  return answer + (access.write->scope() == target ? ", written" : ", another scope written");
}

}

TEST(a_product_and_an_overlay_are_their_accounts_and_a_tree_reads_to_its_owner_and_to_everyone_while_open) {
  const UserId john{"00000000-0000-4000-8000-000000000001"};
  const UserId jane{"00000000-0000-4000-8000-000000000002"};
  const ScopeKey tree = ScopeKey::tree("b_00000001");
  const std::vector<ScopeKey> scopes = {ScopeKey::product(john, "probe"), tree, ScopeKey::overlay(john, "b_00000001"), ScopeKey::overlay(jane, "b_00000001")};
  const auto answers = [&](const std::optional<ScopeFacts>& facts, const std::optional<UserId>& caller) {
    std::vector<std::string> told;
    for (const ScopeKey& scope : scopes) told.push_back(answerOf(accessOf(scope, facts, caller), scope));
    return told;
  };
  using Told = std::vector<std::string>;

  const ScopeFacts closed{.owner = john, .dead = false, .open = false};
  CHECK_EQ(answers(closed, john), (Told{"read, written", "read, written", "read, written", "hidden, forbidden"}));
  CHECK_EQ(answers(closed, jane), (Told{"hidden, forbidden", "hidden, not-found", "hidden, forbidden", "hidden, not-found"}));

  const ScopeFacts open{.owner = john, .dead = false, .open = true};
  CHECK_EQ(answers(open, john), (Told{"read, written", "read, written", "read, written", "hidden, forbidden"}));
  CHECK_EQ(answers(open, jane), (Told{"hidden, forbidden", "read, forbidden", "hidden, forbidden", "read, written"}));
  CHECK_EQ(answers(open, std::nullopt), (Told{"hidden, forbidden", "read, forbidden", "hidden, forbidden", "hidden, forbidden"}));

  const ScopeFacts dead{.owner = john, .dead = true, .open = true};
  CHECK_EQ(answers(dead, john), (Told{"read, written", "gone, scope-dead", "gone, scope-dead", "hidden, forbidden"}));
  CHECK_EQ(answers(dead, jane), (Told{"hidden, forbidden", "hidden, not-found", "hidden, forbidden", "hidden, not-found"}));

  CHECK_EQ(answers(std::nullopt, john), (Told{"read, written", "hidden, not-found", "hidden, not-found", "hidden, forbidden"}));
}
