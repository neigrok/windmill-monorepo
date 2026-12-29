#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/adapters/postgres/PgMcpKeyRepository.h"
#include "platform/adapters/postgres/PgOAuthRepository.h"
#include "platform/adapters/postgres/ServiceOwing.h"
#include "platform/ports/AuthRepository.h"
#include "platform/ports/ServiceAcknowledgements.h"

#include <functional>
#include <memory>
#include <string>
#include <variant>
#include <vector>

namespace wm {

// Postgres-backed accounts, magic links, and sessions. Times the domain owns (expiry, the
// rate window) are stored as epoch-millisecond bigints, so the adapter passes UnixMs
// through untouched; created_at timestamptz columns stay only for human inspection.
// Every change a product service must hear of goes through `owing` in the change's own transaction: a new account's name
// and each rename, an account's end, and each session, key and grant that ends, each repository acting on its own rows by
// the answer. With a service configured, it finishes here what every service acknowledged, a key's and a grant's through
// `keys` and `oauth`.
class PgAuthRepository : public AuthRepository, public ServiceAcknowledgements {
public:
  // `erased` runs once an erasure's transaction commits, so what it owes elsewhere is tried at once. A close revokes the
  // account's connected tools through `oauth` and its API keys through `keys`, either built over the same pool when left
  // out, so every close revokes both. Neither stores another for the account once its close commits: a code, token or
  // key insert reads the account open under a lock its close's lock excludes.
  // Every credential ends by `owing`, the one `oauth` and `keys` end theirs by; left out, by OwingNothing.
  explicit PgAuthRepository(std::shared_ptr<PgPool> pool, std::function<void()> erased = {},
                            std::shared_ptr<PgOAuthRepository> oauth = nullptr,
                            std::shared_ptr<PgMcpKeyRepository> keys = nullptr,
                            std::shared_ptr<ServiceOwing> owing = nullptr);

  std::optional<User> findUserByEmail(const Email& email) override;
  std::optional<User> findUserById(const UserId& id) override;
  User createUser(const Email& email, const std::string& name) override;
  void updateName(const UserId& userId, const std::string& name) override;
  LegacyCloseResult closeAccount(const UserId& userId, UnixMs now, UnixMs closesAt) override;
  AccountCloseResult closeWithReceipt(const UserId& userId, const AccountClosure& operation,
      const std::string& sessionDigest, Clock& clock) override;
  ClosureReceipt closureReceipt(const UserId& userId, const AccountClosure& operation, UnixMs now) override;
  Revival reviveUser(const UserId& userId, UnixMs now) override;
  std::vector<UserId> finalClosedAccounts(UnixMs now, int limit) override;
  bool eraseAccount(const UserId& userId, UnixMs now) override;
  AccountEnd endAccount(const UserId& userId, UnixMs now) override;

  void accountErased(const UserId& account, UnixMs now) override;
  void credentialRevoked(const std::string& id) override;

  std::optional<UserId> findIdentity(Provider provider, const std::string& subject) override;
  void bindIdentity(Provider provider, const std::string& subject, const UserId& userId,
                    const std::string& emailAtLink) override;
  bool tryBindIdentity(const ProviderIdentity& identity, const UserId& userId) override;
  std::variant<std::optional<User>, ErasureOwed> signInApple(const ProviderIdentity& identity, const UserId& userId,
      const std::string& sessionDigest, UnixMs expiresAt, const std::string& userAgent, UnixMs now) override;
  std::vector<SignInMethod> signInMethods(const UserId& userId) override;
  bool unbindIdentity(Provider provider, const UserId& userId) override;
  void insertAppleTicket(const std::string& digest, const StoredAppleTicket& ticket) override;
  std::optional<StoredAppleTicket> findAppleTicket(const std::string& digest, UnixMs now) override;
  void spendAppleTicketsOnDoor(const std::string& subject, UnixMs now) override;
  AppleTicketResult redeemAppleTicket(const std::string& digest, UnixMs now,
      const std::optional<UserId>& target, const std::string& name, const std::string& sessionDigest,
      UnixMs expiresAt, const std::string& userAgent, const std::string& codeLinkDigest = "") override;

  void insertLink(const std::string& digest, const std::string& codeDigest, const Email& email,
                  UnixMs createdAt, UnixMs expiresAt, const std::string& forkSource) override;
  int countRecentLinks(const Email& email, UnixMs since) override;
  std::optional<StoredLink> findLink(const std::string& digest) override;
  std::optional<StoredSignInCode> findLiveCode(const Email& email, UnixMs now,
                                               int maxAttempts) override;
  int spendCodeAttempt(const std::string& digest, int maxAttempts) override;
  bool consumeLink(const std::string& digest, UnixMs at) override;

  void insertSession(const std::string& digest, const UserId& user, UnixMs expiresAt,
                     const std::string& userAgent, UnixMs seenAt) override;
  void insertForkedSession(const std::string& digest, const UserId& user, UnixMs expiresAt,
                           const std::string& userAgent, UnixMs seenAt, const std::string& forkSource) override;
  std::optional<StoredSession> findSession(const std::string& digest) override;
  std::optional<StoredSession> findSessionById(const std::string& sessionId) override;
  bool refreshSession(const std::string& digest, UnixMs expiresAt, UnixMs seenAt,
                      const std::string& userAgent) override;
  void deleteSession(const std::string& digest) override;
  bool recordServiceReplica(ProductService service, const std::string& sessionId, const std::string& replica,
                            UnixMs now) override;

  std::vector<SessionRow> listSessions(const UserId& userId) override;
  void revokeSession(const UserId& userId, const std::string& sessionId) override;
  void revokeSessionsExcept(const UserId& userId, const std::string& keepDigest) override;

private:
  // The session not revoked that `condition` holds for, with `value` as its $1.
  std::optional<StoredSession> sessionWhere(const std::string& condition, const std::string& value);
  // Every credential of the account, ended in `txn` with the account's row locked: the one list both closes take,
  // so neither can leave a credential the other revokes.
  RevokedCredentials revokeCredentials(pqxx::work& txn, const UserId& userId);
  // The sessions `selected` holds, ended in `txn` as `owing` answers.
  void endSessions(pqxx::work& txn, const pqxx::result& selected);
  // The account `userId` names ended as `owing` answers, in one transaction under its row's lock, once its close is final
  // at `now`: erased, or its erasure owed and nothing erased.
  AccountEnd endFinalClose(const UserId& userId, UnixMs now, ServiceOwing& owing);

  std::shared_ptr<PgPool> pool_;
  std::function<void()> erased_;
  std::shared_ptr<ServiceOwing> owing_;
  std::shared_ptr<PgOAuthRepository> oauth_;
  std::shared_ptr<PgMcpKeyRepository> keys_;
};

}
