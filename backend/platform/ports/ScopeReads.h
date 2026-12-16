#pragma once

#include "platform/domain/sync/Record.h"
#include "platform/domain/sync/Scope.h"
#include "platform/ports/SyncStore.h"

#include <optional>
#include <string>
#include <vector>

namespace wm::sync {

// What a reader of the engine's scopes is told: a scope's head and its rows, all of one moment (engine.md §6.1 step 8).
// A snapshot is one moment whole (SnapshotReads); an admission tells what no lock of its holds still as of the moment
// its heads agree on (KnownRows).
class ScopeReads {
public:
  virtual ~ScopeReads() = default;

  // The scope's head, none where no scope stands.
  virtual std::optional<ScopeRow> head(const ScopeKey& key) = 0;
  // Every row of a type the scope stores.
  virtual std::vector<Row> rows(const ScopeKey& key, const std::string& type) = 0;
};

}
