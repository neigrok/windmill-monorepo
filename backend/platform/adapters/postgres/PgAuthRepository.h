#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/adapters/postgres/PgAccountFootprint.h"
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

// One product's share of erasing an account. `statements` are the DELETEs for its rows that no foreign key to users
// cascades from, each taking the account's id as text in $1, run in order inside the erasing transaction once it holds
// every scope it ends.
// `committed` is told, once that transaction commits, the first column of every row the statements' RETURNING clauses
// answered, so the product can drop what it holds of them in memory.
struct AccountErasure {
  std::vector<std::string> statements;
  std::function<void(const std::vector<std::string>& erased)> committed;
};

// Postgres-backed accounts, magic links, and sessions. Times the domain owns (expiry, the
// rate window) are stored as epoch-millisecond bigints, so the adapter passes UnixMs
// through untouched; created_at timestamptz columns stay only for human inspection.
// Every change a product service must hear of goes through `owing` in the change's own transaction: a new account's name
// and each rename, an account's end, and each session, key and grant that ends, each repository acting on its own rows by
// the answer. With a service configured, it finishes here what every service acknowledged, a key's and a grant's through
// `keys` and `oauth`.
class PgAuthRepository : public AuthRepository, public ServiceAcknowledgements {
public:
  // `productErasures` name every product's rows the users row's own cascade does not reach; the platform's own are
  // erased here. A close revokes the account's connected tools through `oauth` and its API keys through `keys`, either
  // built over the same pool when left out, so every close revokes both. Neither stores another for the account once
  // its close commits: a code, token or key insert reads the account open under a lock its close's lock excludes.
  // Every credential ends by `owing`, the one `oauth` and `keys` end theirs by; left out, by OwingNothing.
  explicit PgAuthRepository(std::shared_ptr<PgPool> pool, std::shared_ptr<PgAccountFootprint> footprint = nullptr,
                            std::vector<AccountErasure> productErasures = {},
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
  TakeOverOutcome takeOverIdentity(const ProviderIdentity& identity, const UserId& from, const UserId& to,
                                   UnixMs now) override;
  void insertAppleTicket(const std::string& digest, const StoredAppleTicket& ticket) override;
  std::optional<StoredAppleTicket> findAppleTicket(const std::string& digest, UnixMs now) override;
  void spendAppleTicketsOnDoor(const std::string& subject, UnixMs now) override;
  AppleTicketResult redeemAppleTicket(const std::string& digest, UnixMs now,
      const std::optional<UserId>& target, const std::string& name, const std::string& sessionDigest,
      UnixMs expiresAt, const std::string& userAgent, const std::string& codeLinkDigest = "") override;
  FoldOutcome foldAccount(const UserId& from, const UserId& to, const std::string& linkDigest, UnixMs now) override;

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
  bool refreshSession(const std::string& digest, UnixMs expiresAt, UnixMs seenAt,
                      const std::string& userAgent) override;
  void deleteSession(const std::string& digest) override;
  Recorded recordSyncReplica(const std::string& sessionDigest, const UserId& account, const std::string& replica) override;
  bool recordServiceReplica(ProductService service, const std::string& sessionId, const std::string& replica,
                            UnixMs now) override;

  std::vector<SessionRow> listSessions(const UserId& userId) override;
  std::optional<std::string> revokeSession(const UserId& userId, const std::string& sessionId) override;
  std::vector<std::string> revokeSessionsExcept(const UserId& userId, const std::string& keepDigest) override;
  std::vector<std::string> revokeAllSessions(const UserId& userId) override;

private:
  // Every credential of the account, ended in `txn` with the account's row locked: the one list both closes, a link and
  // an Apple takeover take, so none can leave a credential another revokes.
  RevokedCredentials revokeCredentials(pqxx::work& txn, const UserId& userId);
  // The sessions `selected` holds, ended in `txn` as `owing` answers; the digests of those it ended.
  std::vector<std::string> endSessions(pqxx::work& txn, const pqxx::result& selected);
  // Both accounts of a fold or a takeover locked in `txn`: the first found gone, nullopt where both stand.
  std::optional<UserId> lockFold(pqxx::work& txn, const UserId& from, const UserId& to);
  // `drop`, the transaction of a door that drops the account `dropped` at `now`, run between the two halves of its
  // fence's release: owed under this link's order before `drop` asks the fence, and owed again due at once by every end
  // of `drop` but Folded, a throw included, once its transaction has ended.
  template <typename Outcome, typename Drop>
  Outcome fenced(const UserId& dropped, UnixMs now, const Drop& drop);
  // The account `userId` names ended as `owing` answers, in one transaction under its row's lock, once its close is final
  // at `now`: erased, or its erasure owed and nothing erased.
  AccountEnd endFinalClose(const UserId& userId, UnixMs now, ServiceOwing& owing);

  std::shared_ptr<PgPool> pool_;
  std::shared_ptr<PgAccountFootprint> footprint_;
  std::vector<AccountErasure> productErasures_;
  std::shared_ptr<ServiceOwing> owing_;
  std::shared_ptr<PgOAuthRepository> oauth_;
  std::shared_ptr<PgMcpKeyRepository> keys_;
};

}
