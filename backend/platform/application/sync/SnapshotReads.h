#pragma once

#include "platform/application/sync/SyncCatalog.h"
#include "platform/ports/ScopeReads.h"
#include "platform/ports/SyncStore.h"

#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace wm::sync {

// The reads of one snapshot of the store, which takes no lock and is one moment whole (§6.7).
class SnapshotReads final : public ScopeReads {
public:
  SnapshotReads(const SyncCatalog& catalog, SyncStore& store) : catalog_(catalog), store_(store), txn_(store.begin(TxnMode::snapshot)) {}

  std::optional<ScopeRow> head(const ScopeKey& key) override { return store_.scope(*txn_, key); }
  std::vector<Row> rows(const ScopeKey& key, const std::string& type) override { return catalog_.store(type).feed(*txn_, key, FeedQuery{}); }

private:
  const SyncCatalog& catalog_;
  SyncStore& store_;
  std::unique_ptr<SyncTxn> txn_;
};

}
