#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/ports/McpKeyRepository.h"
#include "platform/adapters/postgres/ServiceOwing.h"

#include <cstddef>
#include <memory>
#include <string>

namespace wm {

// Postgres-backed personal MCP API keys. Times the domain owns are stored as epoch-millisecond
// bigints and passed through untouched; the token digest is the row's primary key. A revoked key ends as `owing` answers:
// its row gone at once, or marked, gone to every reader here, and dropped once every product service acknowledged it.
class PgMcpKeyRepository : public McpKeyRepository {
public:
  explicit PgMcpKeyRepository(std::shared_ptr<PgPool> pool,
                              std::shared_ptr<ServiceOwing> owing = nullptr);

  std::optional<std::string> insert(const std::string& tokenDigest, const UserId& user, const std::string& name,
                                    const std::string& scope, long long createdMs,
                                    const std::string& sessionDigest) override;
  std::vector<McpKeyRow> list(const UserId& user) override;
  bool revoke(const UserId& user, const std::string& id) override;
  // Every key of the account, ended as revoke ends one, in the caller's transaction: an account close's. Answers how
  // many ended.
  std::size_t revokeAll(pqxx::work& transaction, const UserId& user);
  // The marked key `id` names dropped in `transaction`, its revocation acknowledged; nothing where no marked key has it.
  void dropRevoked(pqxx::work& transaction, const std::string& id);
  std::optional<ActiveKey> findActiveKey(const std::string& tokenDigest, long long nowMs) override;
  void touchUsed(const std::string& tokenDigest, long long nowMs, long long throttleMs) override;

private:
  // The keys `selected` holds, ended in `txn` as `owing` answers.
  void endKeys(pqxx::work& txn, const pqxx::result& selected);

  std::shared_ptr<PgPool> pool_;
  std::shared_ptr<ServiceOwing> owing_;
};

}
