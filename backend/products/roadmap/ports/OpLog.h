#pragma once

#include "products/roadmap/domain/Command.h"
#include "products/roadmap/domain/Ids.h"

#include <string>
#include <vector>

namespace wm {

// One deed as the log holds it. `createdAtMs` is the log's wall-clock stamp (epoch ms).
struct AppliedOp {
  Seq seq = 0;
  std::string opId;
  Command command;
  Hlc hlc;
  UserId actor;
  std::uint64_t createdAtMs = 0;
};

// The deeds roadmap's binding records in `tree_ops` (products/roadmap/sync/README.md): what the activity feed reads.
struct OpLog {
  virtual ~OpLog() = default;
  virtual std::vector<AppliedOp> since(const TreeId& tree, Seq afterSeq) const = 0;
};

}
