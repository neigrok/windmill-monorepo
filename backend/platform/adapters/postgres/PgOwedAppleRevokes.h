#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/ports/AppleRevocations.h"

#include <memory>

namespace wm {

// owed_apple_revokes (db/schema.sql): one row per deleted Apple door whose token Apple has not yet revoked, written by
// the trigger on every delete of an Apple user_identities row that holds a token, in the deleting transaction.
class PgOwedAppleRevokes final : public OwedAppleRevokes {
public:
  explicit PgOwedAppleRevokes(std::shared_ptr<PgPool> pool);

  std::vector<OwedAppleRevoke> due(std::int64_t nowMs, int limit) override;
  void keep(const OwedAppleRevoke& owed) override;
  void settle(std::int64_t id) override;

private:
  std::shared_ptr<PgPool> pool_;
};

}
