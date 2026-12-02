#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/ports/McpKeyRepository.h"

#include <cstddef>
#include <memory>
#include <string>

namespace wm {

// Postgres-backed personal MCP API keys. Times the domain owns are stored as epoch-millisecond
// bigints and passed through untouched; the token digest is the row's primary key.
class PgMcpKeyRepository : public McpKeyRepository {
public:
  explicit PgMcpKeyRepository(std::shared_ptr<PgPool> pool);

  std::optional<std::string> insert(const std::string& tokenDigest, const UserId& user, const std::string& name,
                                    long long createdMs, const std::string& sessionDigest) override;
  std::vector<McpKeyRow> list(const UserId& user) override;
  bool revoke(const UserId& user, const std::string& id) override;
  // Every key of the account, dropped as revoke drops one, in the caller's transaction: an account close's. Answers how
  // many went.
  std::size_t revokeAll(pqxx::work& transaction, const UserId& user);
  std::optional<ActiveKey> findActiveKey(const std::string& tokenDigest, long long nowMs) override;
  void touchUsed(const std::string& tokenDigest, long long nowMs, long long throttleMs) override;

private:
  std::shared_ptr<PgPool> pool_;
};

}
