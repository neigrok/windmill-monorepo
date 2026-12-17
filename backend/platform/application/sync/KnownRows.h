#pragma once

#include "platform/application/sync/KnownScopes.h"
#include "platform/application/sync/SyncCatalog.h"
#include "platform/domain/sync/Record.h"
#include "platform/domain/sync/Registry.h"
#include "platform/domain/sync/Scope.h"
#include "platform/ports/ScopeReads.h"
#include "platform/ports/SyncStore.h"

#include <map>
#include <optional>
#include <set>
#include <string>
#include <vector>

namespace wm::sync {

// The rows an admission reads, and those the builder it runs reads, all of one moment (§6.1 step 8). A scope a lock holds
// still is read as it stands. Any other is read beside its head, read again before any of its rows and judged as the
// admission judges what it sees; moved() reads those heads again, and the rows stand only while none has moved. A scope
// hidden from the caller holds nothing.
class KnownRows final : public ScopeReads {
public:
  // How many times one read is made before a scope that moves under every one makes the intent transient.
  static constexpr int kReads = 3;

  KnownRows(const SyncCatalog& catalog, SyncStore& store, SyncTxn& txn, KnownScopes& scopes);

  std::optional<ScopeRow> head(const ScopeKey& key) override;
  std::vector<Row> rows(const ScopeKey& key, const std::string& type) override;
  // The rows of a type `query` asks for, as `rows` reads them.
  std::vector<Row> rows(const ScopeKey& key, const std::string& type, const FeedQuery& query);
  // The rows at these ids, locking none, a spent id where no typed row holds it: what an inverse's evidence names.
  std::map<std::string, Row> find(const ScopeKey& key, const TypeDef& type, const std::vector<RecordId>& ids);
  // The scopes whose heads moved since the rows were read beside them, all read again in one statement. The admission
  // sees each again, so a read made again starts from where it stands now.
  std::set<ScopeKey> moved();

private:
  const SyncCatalog& catalog_;
  SyncStore& store_;
  SyncTxn& txn_;
  KnownScopes& scopes_;
  std::map<ScopeKey, std::optional<ScopeRow>> beside_;
};

}
