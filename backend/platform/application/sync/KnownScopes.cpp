#include "platform/application/sync/KnownScopes.h"

#include <utility>

namespace wm::sync {

void KnownScopes::see(const std::set<ScopeKey>& asked, std::map<ScopeKey, ScopeRow> found) {
  for (const ScopeKey& key : asked) {
    if (held_.contains(key) || hides(key)) continue;
    const auto row = found.find(key);
    if (row == found.end()) {
      seen_.insert_or_assign(key, std::nullopt);
    } else if (mayKnow(row->second)) {
      seen_.insert_or_assign(key, std::move(row->second));
    } else {
      seen_.erase(key);
      hidden_.insert(key);
    }
  }
}

void KnownScopes::hold(const ScopeLock& lock, std::optional<ScopeRow> found) {
  const ScopeKey& key = lock.scope();
  std::map<ScopeKey, ScopeRow> row;
  if (found) row.emplace(key, std::move(*found));
  see({key}, std::move(row));
  if (lock.mode() == RowLock::keyShare) return;
  const auto seen = seen_.find(key);
  if (seen == seen_.end() || !seen->second) return;
  held_.emplace(key, std::move(*seen->second));
  seen_.erase(seen);
}

void KnownScopes::create(ScopeRow tree) {
  const ScopeKey key = tree.key;
  seen_.erase(key);
  held_.insert_or_assign(key, std::move(tree));
}

const ScopeRow* KnownScopes::find(const ScopeKey& key) const {
  if (const ScopeRow* row = held(key)) return row;
  const auto seen = seen_.find(key);
  return seen == seen_.end() || !seen->second ? nullptr : &*seen->second;
}

const ScopeRow* KnownScopes::held(const ScopeKey& key) const {
  const auto row = held_.find(key);
  return row == held_.end() ? nullptr : &row->second;
}

Access KnownScopes::accessTo(const ScopeKey& target) const {
  const ScopeRow* tree = target.kind() == ScopeKind::product ? nullptr : find(target.governingTree());
  return accessOf(target, tree ? std::optional(tree->facts()) : std::nullopt, caller_);
}

bool KnownScopes::mayKnow(const ScopeRow& row) const {
  if (row.key.kind() != ScopeKind::tree) return true;
  const Access access = accessOf(row.key, row.facts(), caller_);
  return access.read || access.gone;
}

}
