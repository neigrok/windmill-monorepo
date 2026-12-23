#pragma once

#include "platform/domain/Auth.h"
#include "platform/domain/Ids.h"
#include "platform/ports/AccountFootprint.h"
#include "platform/ports/Clock.h"
#include "platform/ports/SessionReplicas.h"

#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <variant>
#include <vector>

namespace wm {

// Addressed by its digest; the raw token is never at rest.
struct StoredLink {
  Email email;
  bool consumed = false;
  UnixMs expiresAt = 0;
  std::string forkSource;  // tree to fork into the account this link signs in; empty = plain link
};

// The link row seen through its code credential; linkDigest is the row's primary key.
struct StoredSignInCode {
  std::string linkDigest;
  std::string codeDigest;
  std::string forkSource;
};

// `id` is the session's public handle, which the revoke endpoint and credential resolution name it by.
struct StoredSession {
  std::string id;
  UserId user;
  UnixMs expiresAt = 0;
  // The replicas the session last pushed for (SessionReplicas): the platform's sync, roadmap's and journal's. Each nullopt
  // before its first.
  std::optional<std::string> syncReplica;
  std::optional<std::string> roadmapReplica;
  std::optional<std::string> journalReplica;
};

// `id` is the public handle the revoke endpoint addresses; `tokenHash` never leaves this layer.
// userAgent is raw. lastSeenMs 0 means unset — the service coalesces it to createdAtMs.
struct SessionRow {
  std::string id;
  std::string tokenHash;
  std::string userAgent;
  UnixMs lastSeenMs = 0;
  UnixMs createdAtMs = 0;
};

struct StoredAppleTicket {
  ProviderIdentity identity;
  UnixMs expiresAt = 0;
};

enum class AppleTicketOutcome { completed, expired, identityTaken, noAccount, codeRefused, erasureOwed };
struct AppleTicketResult {
  AppleTicketOutcome outcome;
  std::optional<User> user;
  bool created = false;
};
struct SignInMethod {
  Provider provider;
  std::string email;
  bool relay = false;
};

// Every credential a close takes from the account, in the transaction that closes it: the digests of its sessions and
// how many API keys went. The grants, codes and tokens of its connected tools go with them, uncounted. None comes back
// with the account.
struct RevokedCredentials {
  std::vector<std::string> sessions;
  std::size_t keys = 0;
};

struct AccountCloseResult {
  ClosureReceipt receipt;
  RevokedCredentials revoked;
};

// A close sent without an operation keeps no receipt: it answers the deadline the account stands under.
struct LegacyCloseResult {
  UnixMs closesAt = 0;
  RevokedCredentials revoked;
};

// Digests, not secrets, are the keys throughout. It keeps sessions, and so each one's replica.
struct AuthRepository : SessionReplicas {
  virtual ~AuthRepository() = default;

  virtual std::optional<User> findUserByEmail(const Email& email) = 0;
  virtual std::optional<User> findUserById(const UserId& id) = 0;
  virtual User createUser(const Email& email, const std::string& name) = 0;
  virtual void updateName(const UserId& userId, const std::string& name) = 0;
  // Both closes stamp the close and revoke every credential the account holds in one transaction.
  // A legacy close stamps a new close; an active one keeps and returns its original deadline.
  virtual LegacyCloseResult closeAccount(const UserId& userId, UnixMs now, UnixMs closesAt) = 0;
  // Reads `clock` only once the account is locked, so a request judged after a stale one is never fresher. A replayed
  // operation answers its receipt and revokes nothing.
  virtual AccountCloseResult closeWithReceipt(const UserId& userId, const AccountClosure& operation,
      const std::string& sessionDigest, Clock& clock) = 0;
  virtual ClosureReceipt closureReceipt(const UserId& userId, const AccountClosure& operation, UnixMs now) = 0;
  // How a revive ended. Refused: no close not final at `now` was there to clear, the account standing, gone or finally
  // closed. ErasureOwed: the account's final close owed its erasure to the product services first, whatever this revive's
  // clock read; nothing was cleared.
  enum class Revival { revived, refused, erasureOwed };
  // Clears a close that is not final at `now`, and only such a close, unless the account's erasure is owed: read under
  // the account's row lock, which every owing of an erasure holds, so whichever commits first decides.
  virtual Revival reviveUser(const UserId& userId, UnixMs now) = 0;

  // Accounts whose close is final at `now`, the earliest final first, at most `limit`.
  virtual std::vector<UserId> finalClosedAccounts(UnixMs now, int limit) = 0;
  // Deletes the account and every database row any product keys to it, in one transaction, while its close is still
  // final at `now`: checked under the account's row lock, so a revive that commits first keeps it. True when the
  // account was erased.
  virtual bool eraseAccount(const UserId& userId, UnixMs now) = 0;
  // How an account whose close is final at `now` ends: erased at once, or, with a product service configured, its
  // erasure owed to each in a transaction that read the close final under the account's lock, the account
  // erased once every service acknowledged it (roadmap-service.md §8.5).
  enum class AccountEnd { notFinal, erased, owed };
  virtual AccountEnd endAccount(const UserId& userId, UnixMs now) = 0;

  // Keyed by the provider's subject, never by an address.
  virtual std::optional<UserId> findIdentity(Provider provider, const std::string& subject) = 0;
  virtual void bindIdentity(Provider provider, const std::string& subject, const UserId& userId,
                            const std::string& emailAtLink) = 0;
  virtual bool tryBindIdentity(const ProviderIdentity& identity, const UserId& userId) = 0;
  // The account's erasure is owed to a product service, or was when the act that answers this began: its final close ends
  // whatever fence it has, no link drops it and no sign-in revives it, and its rows go once every service erased it.
  struct ErasureOwed {};
  // The account with its door bound, its close cleared and its session stored, in one transaction; nullopt where the
  // account is gone or the door opens another. ErasureOwed as reviveUser answers it, with nothing written.
  virtual std::variant<std::optional<User>, ErasureOwed> signInApple(const ProviderIdentity& identity,
      const UserId& userId, const std::string& sessionDigest, UnixMs expiresAt, const std::string& userAgent,
      UnixMs now) = 0;
  virtual std::vector<SignInMethod> signInMethods(const UserId& userId) = 0;
  virtual bool unbindIdentity(Provider provider, const UserId& userId) = 0;
  // How a door that drops an account ended. Folded: the digests of the sessions the dropped account held, which went
  // with it. Refused: it holds data by then, or nothing can prove it empty. Gone: a concurrent link dropped it first.
  // Spent: a concurrent use of the link spent it first. ReleaseMoved: the release of the account's fence its link owed
  // moved before the link held the account's row, before its fence stood or before the drop committed, so the same
  // request may go through in a moment. The door's own writes all roll back but by Folded.
  struct Folded {
    std::vector<std::string> revokedSessions;
  };
  struct FoldRefused {};
  struct FoldedAccountGone {};
  struct FoldLinkSpent {};
  // The release still owes this link's order at a later version: the link outlasted its hold, `holdMs`, and a sweep
  // took the release to the service.
  struct HoldOutlasted {
    std::int64_t holdMs = 0;
  };
  // The release owes a later link's `order`, above this link's: that link took it over.
  struct OvertakenByLink {
    FenceOrder order;
  };
  // The release is owed no more, its row gone or made again by an earlier link's ending, with no erasure owed: the
  // `service` answered one at this link's order or a later link's.
  struct ReleaseAnswered {
    ProductService service = ProductService::roadmap;
  };
  using ReleaseMoved = std::variant<HoldOutlasted, OvertakenByLink, ReleaseAnswered, ErasureOwed>;
  using TakeOverOutcome = std::variant<Folded, FoldRefused, ReleaseMoved>;
  using FoldOutcome = std::variant<Folded, FoldRefused, FoldedAccountGone, FoldLinkSpent, ReleaseMoved>;

  // Rechecks emptiness and ownership at `now` while moving the door and deleting its old account atomically; refused
  // where either account is gone or the door is no longer `from`'s.
  virtual TakeOverOutcome takeOverIdentity(const ProviderIdentity& identity, const UserId& from, const UserId& to,
                                           UnixMs now) = 0;
  virtual void insertAppleTicket(const std::string& digest, const StoredAppleTicket& ticket) = 0;
  virtual std::optional<StoredAppleTicket> findAppleTicket(const std::string& digest, UnixMs now) = 0;
  // Spends every ticket of `subject` not yet spent, the sign-in a ticket held having ended on the subject's bound door
  // another way, and a door that holds no token takes the newest live ticket's. One transaction.
  virtual void spendAppleTicketsOnDoor(const std::string& subject, UnixMs now) = 0;
  // Ticket spend, account creation/revival, binding, session insertion and the spent code's fork plant commit together.
  // ErasureOwed as reviveUser answers it, the ticket and the code left unspent.
  virtual AppleTicketResult redeemAppleTicket(const std::string& digest, UnixMs now,
      const std::optional<UserId>& target, const std::string& name, const std::string& sessionDigest,
      UnixMs expiresAt, const std::string& userAgent, const std::string& codeLinkDigest = "") = 0;
  // The link's fold at `now`, in one transaction that spends the link `linkDigest` names and holds both accounts: `from`
  // is found holding nothing under its lock, every door of it opens `to` afterwards, its credentials end, its end is told
  // the product services, and its row goes. Anything but Folded leaves the link unspent. `to` gone by then throws.
  virtual FoldOutcome foldAccount(const UserId& from, const UserId& to, const std::string& linkDigest, UnixMs now) = 0;

  // One row carries both credentials: the link digest (the key) and its 6-digit code twin's.
  // Either burns the row through the same consumed_ms flip.
  virtual void insertLink(const std::string& digest, const std::string& codeDigest,
                          const Email& email, UnixMs createdAt, UnixMs expiresAt,
                          const std::string& forkSource) = 0;
  virtual int countRecentLinks(const Email& email, UnixMs since) = 0;
  virtual std::optional<StoredLink> findLink(const std::string& digest) = 0;
  // Newest row by address, and only while live: unspent, unexpired, under maxAttempts.
  virtual std::optional<StoredSignInCode> findLiveCode(const Email& email, UnixMs now,
                                                       int maxAttempts) = 0;
  // Atomic increment gated at the row, so racing verifies cannot lose one or pass the cap.
  // Returns the new count, or 0 when nothing matched: the row is spent or already guessed out.
  virtual int spendCodeAttempt(const std::string& digest, int maxAttempts) = 0;
  // Returns true only for the caller that flipped it unspent→spent, so exactly one mints a session.
  virtual bool consumeLink(const std::string& digest, UnixMs at) = 0;

  virtual void insertSession(const std::string& digest, const UserId& user, UnixMs expiresAt,
                             const std::string& userAgent, UnixMs seenAt) = 0;
  // insertSession for a sign-in that followed a fork of `forkSource`, its plant owed in the session's transaction.
  virtual void insertForkedSession(const std::string& digest, const UserId& user, UnixMs expiresAt,
                                   const std::string& userAgent, UnixMs seenAt, const std::string& forkSource) = 0;
  virtual std::optional<StoredSession> findSession(const std::string& digest) = 0;
  // Rolls the window forward, stamps last_seen, and heals user_agent when non-empty (empty leaves the stored value).
  // True only when a session row was updated.
  virtual bool refreshSession(const std::string& digest, UnixMs expiresAt, UnixMs seenAt,
                              const std::string& userAgent) = 0;
  virtual void deleteSession(const std::string& digest) = 0;

  // Most-recent first.
  virtual std::vector<SessionRow> listSessions(const UserId& userId) = 0;
  // Scoped to the owner, so a foreign id matches nothing. Returns the deleted row's digest,
  // or nullopt when nothing matched.
  virtual std::optional<std::string> revokeSession(const UserId& userId, const std::string& sessionId) = 0;
  // Drops every session but the one whose digest is kept. Returns the dropped rows' digests.
  virtual std::vector<std::string> revokeSessionsExcept(const UserId& userId, const std::string& keepDigest) = 0;
  // Returns the dropped rows' digests.
  virtual std::vector<std::string> revokeAllSessions(const UserId& userId) = 0;
};

}
