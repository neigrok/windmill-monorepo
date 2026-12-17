#include "platform/application/sync/KnownRows.h"

namespace wm::sync {

KnownRows::KnownRows(const SyncCatalog& catalog, SyncStore& store, SyncTxn& txn, KnownScopes& scopes)
    : catalog_(catalog), store_(store), txn_(txn), scopes_(scopes) {}

std::optional<ScopeRow> KnownRows::head(const ScopeKey& key) {
  if (const ScopeRow* held = scopes_.held(key)) return *held;
  if (scopes_.hides(key)) return std::nullopt;
  if (const auto read = beside_.find(key); read != beside_.end()) return read->second;

  if (scopes_.knows(key)) {
    scopes_.see({key}, store_.scopes(txn_, {key}));
    if (scopes_.hides(key)) return std::nullopt;
    const ScopeRow* known = scopes_.find(key);
    return beside_.emplace(key, known ? std::optional(*known) : std::nullopt).first->second;
  }
  return beside_.emplace(key, store_.scope(txn_, key)).first->second;
}

std::vector<Row> KnownRows::rows(const ScopeKey& key, const std::string& type) {
  return rows(key, type, FeedQuery{});
}

std::vector<Row> KnownRows::rows(const ScopeKey& key, const std::string& type, const FeedQuery& query) {
  if (!head(key)) return {};
  return catalog_.store(type).feed(txn_, key, query);
}

std::map<std::string, Row> KnownRows::find(const ScopeKey& key, const TypeDef& type, const std::vector<RecordId>& ids) {
  if (!head(key)) return {};

  std::map<std::string, Row> rows = catalog_.store(type.name).rows(txn_, key, ids, RowLock::none);
  if (type.deadRows == DeadRows::spent) rows.merge(store_.spentIn(txn_, key, type, ids));
  return rows;
}

std::set<ScopeKey> KnownRows::moved() {
  std::set<ScopeKey> beside;
  for (const auto& [key, head] : beside_) beside.insert(key);
  if (beside.empty()) return {};

  const std::map<ScopeKey, ScopeRow> again = store_.scopes(txn_, beside);
  std::set<ScopeKey> moved;
  for (const auto& [key, before] : beside_) {
    const auto now = again.find(key);
    const std::optional<ScopeRow> after = now == again.end() ? std::nullopt : std::optional(now->second);
    const bool stands = before.has_value() == after.has_value() && (!before || (before->seq == after->seq && before->dead == after->dead));
    if (!stands) moved.insert(key);
  }

  std::set<ScopeKey> known;
  for (const ScopeKey& key : moved) {
    if (scopes_.knows(key)) known.insert(key);
  }
  scopes_.see(known, again);
  return moved;
}

}
