#pragma once

#include "platform/domain/Ids.h"
#include "platform/domain/sync/Scope.h"
#include "platform/ports/SyncStore.h"

#include <map>
#include <optional>
#include <set>

namespace wm::sync {

// What an admission knows of the scopes it asked the store for, as its caller may know it: the one thing his access to
// them is judged by. A tree he may not read is hidden: it answers as an absent one, and stays so for the whole admission,
// so no later step tells the two apart (INV-7(e)).
class KnownScopes {
public:
  explicit KnownScopes(UserId caller) : caller_(std::move(caller)) {}

  // The scopes a read that waits for no lock asked for, and those it found.
  void see(const std::set<ScopeKey>& asked, std::map<ScopeKey, ScopeRow> found);
  // A scope as its lock found it. A guard keeps a tree from dying and no more, so what it found is only seen.
  void hold(const ScopeLock& lock, std::optional<ScopeRow> found);
  // Step 14: a governing create's tree, which no other admission sees before this one commits.
  void create(ScopeRow tree);

  bool knows(const ScopeKey& key) const { return held_.contains(key) || seen_.contains(key) || hides(key); }
  bool hides(const ScopeKey& tree) const { return hidden_.contains(tree); }
  // A scope read and not held, whose owner may write, close or kill it meanwhile: an argument tree, an overlay's tree.
  bool sees(const ScopeKey& key) const { return seen_.contains(key); }
  // A scope as its lock holds it, or as it was last read where none does; null for an absent and for a hidden one.
  const ScopeRow* find(const ScopeKey& key) const;
  // A scope whose rows a lock holds still to the admission's end.
  const ScopeRow* held(const ScopeKey& key) const;
  // The scopes held, each as this admission has written it so far.
  std::map<ScopeKey, ScopeRow>& held() { return held_; }
  const std::map<ScopeKey, ScopeRow>& held() const { return held_; }

  Access accessTo(const ScopeKey& target) const;

private:
  bool mayKnow(const ScopeRow& row) const;

  UserId caller_;
  std::map<ScopeKey, std::optional<ScopeRow>> seen_;
  std::map<ScopeKey, ScopeRow> held_;
  std::set<ScopeKey> hidden_;
};

}
