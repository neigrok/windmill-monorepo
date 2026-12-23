#pragma once

#include "platform/ports/AccountFootprint.h"
#include "platform/ports/AuthRepository.h"
#include "platform/ports/Clock.h"
#include "platform/ports/EmailSender.h"
#include "platform/ports/McpKeyRepository.h"
#include "platform/ports/OAuthRepository.h"
#include "platform/ports/SessionRevocations.h"
#include "platform/ports/TokenGenerator.h"
#include "platform/subscriptions/EntitlementCopy.h"

#include <algorithm>
#include <cstdint>
#include <functional>
#include <map>
#include <optional>
#include <set>
#include <string>
#include <utility>
#include <variant>
#include <vector>

namespace wm::fake {

// What a sign-in came to where the account it met waits on no erasure, as a test's sign-ins meet none; a variant holding
// AuthService::AccountErasing throws, failing the case.
template <class Result, class Erasing>
Result completed(std::variant<Result, Erasing> cameTo) {
  return std::get<Result>(std::move(cameTo));
}

// Starts at a fixed, comfortably-past-epoch instant so the 90-day window arithmetic never underflows.
struct FakeClock : Clock {
  UnixMs now = 1'700'000'000'000;
  std::uint64_t nowMs() override { return now; }
};

// The n-th mint is secret "s{n}" with digest "d{n}", and digestOf maps any "s{n}" back to "d{n}".
struct FakeTokens : TokenGenerator {
  int counter = 0;
  // Codes count from 100001 so they are always six digits, and digestOf maps them into their own namespace ("100001" → "d00001").
  int codeCounter = 100000;
  MintedToken mint() override {
    ++counter;
    return {"s" + std::to_string(counter), "d" + std::to_string(counter)};
  }
  std::string mintCode() override { return std::to_string(++codeCounter); }
  std::string digestOf(const std::string& secret) override {
    return secret.empty() ? "" : "d" + secret.substr(1);
  }
  std::string s256Challenge(const std::string& verifier) override {
    return "c:" + verifier;  // deterministic, invertible for the PKCE assertions
  }
};

struct FakeEmail : EmailSender {
  struct Sent {
    Email to;
    std::string url;
    std::string templateId;
    std::string sourceTitle;
    std::string sourceMeta;
    std::string code;  // the app door's mail carries the code and never a url
  };
  std::vector<Sent> sent;
  bool failNext = false;

  void sendMagicLink(const Email& to, const std::string& url,
                     std::function<void(bool)> done) override {
    deliver({to, url, "magic-link", "", "", ""}, std::move(done));
  }
  void sendForkLink(const Email& to, const std::string& url, const std::string& sourceTitle,
                    const std::string& sourceMeta, std::function<void(bool)> done) override {
    deliver({to, url, "magic-link-fork", sourceTitle, sourceMeta, ""}, std::move(done));
  }
  void sendSignInCode(const Email& to, const std::string& code,
                      std::function<void(bool)> done) override {
    deliver({to, "", "magic-code", "", "", code}, std::move(done));
  }
  // Async like the real sender but resolves inline: a failed send records nothing and reports false.
  void deliver(Sent mail, std::function<void(bool)> done) {
    if (failNext) {
      failNext = false;
      done(false);
      return;
    }
    sent.push_back(std::move(mail));
    done(true);
  }
};

// findActiveKey models the digest→(user, scope, id, name, expiry) read and its expiry gate; the real deleted_at JOIN is
// SQL-only.
struct FakeMcpKeyRepository : McpKeyRepository {
  struct KeyRow {
    std::string id;
    UserId user;
    std::string name;
    long long createdMs = 0;
    std::optional<long long> lastUsedMs;
    std::optional<long long> expiresMs;
    std::string scope;  // '' — the mint endpoint asks for none, so every key is account-wide
  };
  std::map<std::string, KeyRow> keys;  // digest -> row
  int nextKeyId = 0;
  // The account closed, or the minting session ended, before the insert read them; the real one reads both under lock.
  bool sessionEnded = false;

  std::optional<std::string> insert(const std::string& tokenDigest, const UserId& user, const std::string& name,
                                    long long createdMs, const std::string&) override {
    if (sessionEnded) return std::nullopt;
    std::string id = "key" + std::to_string(++nextKeyId);
    keys[tokenDigest] = KeyRow{id, user, name, createdMs, std::nullopt, std::nullopt, ""};
    return id;
  }
  std::vector<McpKeyRow> list(const UserId& user) override {
    std::vector<McpKeyRow> out;
    for (const auto& [digest, row] : keys)
      if (row.user == user) out.push_back(McpKeyRow{row.id, row.name, row.createdMs, row.lastUsedMs});
    std::sort(out.begin(), out.end(),
              [](const McpKeyRow& a, const McpKeyRow& b) { return a.createdMs > b.createdMs; });
    return out;
  }
  bool revoke(const UserId& user, const std::string& id) override {
    for (auto it = keys.begin(); it != keys.end(); ++it) {
      if (it->second.id == id && it->second.user == user) {
        keys.erase(it);
        return true;
      }
    }
    return false;
  }
  std::optional<ActiveKey> findActiveKey(const std::string& tokenDigest, long long nowMs) override {
    auto it = keys.find(tokenDigest);
    if (it == keys.end()) return std::nullopt;
    if (it->second.expiresMs && *it->second.expiresMs <= nowMs) return std::nullopt;
    return ActiveKey{it->second.user, it->second.scope, it->second.id, it->second.name, it->second.expiresMs};
  }
  // What an account close takes, as PgMcpKeyRepository::revokeAll does.
  std::size_t revokeAll(const UserId& user) {
    return std::erase_if(keys, [&](const auto& key) { return key.second.user == user; });
  }
  void touchUsed(const std::string& tokenDigest, long long nowMs, long long throttleMs) override {
    auto it = keys.find(tokenDigest);
    if (it == keys.end()) return;
    if (!it->second.lastUsedMs || *it->second.lastUsedMs < nowMs - throttleMs)
      it->second.lastUsedMs = nowMs;
  }
};

struct FakeAuthRepository : AuthRepository {
  struct LinkRow {
    Email email;
    UnixMs createdAt;
    UnixMs expiresAt;
    std::optional<UnixMs> consumedAt;
    std::string forkSource;
    std::string codeDigest;  // the 6-digit twin's digest; empty models code_hash NULL
    int attempts = 0;
  };
  struct SessionRecord {
    std::string id;
    UserId user;
    UnixMs expiresAt = 0;
    std::string userAgent;
    UnixMs lastSeenMs = 0;
    UnixMs createdAtMs = 0;
    std::optional<std::string> syncReplica;
    std::optional<std::string> roadmapReplica;
    std::optional<std::string> journalReplica;
  };
  std::map<std::string, LinkRow> links;             // digest -> row
  std::map<std::string, SessionRecord> sessions;    // digest -> record
  std::map<std::string, User> usersByEmail;         // email  -> user
  std::map<std::string, User> usersById;            // id     -> user
  // (provider, subject) -> user, exactly the real table's primary key.
  std::map<std::pair<std::string, std::string>, UserId> identities;
  std::map<std::pair<std::string, std::string>, SignInMethod> identityMethods;
  std::map<std::string, StoredAppleTicket> appleTickets;
  std::set<std::string> spentAppleTickets;
  std::map<std::string, SealedSecret> appleRefreshTokens;  // subject -> the sealed token its Apple door keeps
  struct CloseRow { UserId account; AccountClosure operation; ClosureReceipt receipt; };
  std::map<std::string, CloseRow> closures;
  bool failClosure = false;
  bool failLinks = false;
  std::vector<std::string> erased;                  // ids, in the order eraseAccount took them
  std::vector<std::string> followedForks;           // "<account> <source>", each as a sign-in's session owed its plant
  bool refuseTakeOver = false;
  bool refuseFold = false;
  bool foldedFirst = false;
  std::optional<ReleaseMoved> releaseMoved;  // how the fence's release of every drop moves before it commits
  bool erasureOwed = false;
  std::set<std::string> owedErasures;        // ids endAccount answered owed, each until the account is erased
  int nextUserId = 0;
  int nextSessionId = 0;
  // The keys a close revokes with the account's sessions; none without it. The fake models no connected tool.
  FakeMcpKeyRepository* keys = nullptr;

  std::optional<User> findUserByEmail(const Email& email) override {
    auto it = usersByEmail.find(email.value);
    if (it == usersByEmail.end()) return std::nullopt;
    return it->second;
  }
  std::optional<User> findUserById(const UserId& id) override {
    auto it = usersById.find(id.str());
    if (it == usersById.end()) return std::nullopt;
    return it->second;
  }
  User createUser(const Email& email, const std::string& name) override {
    User user{UserId{"u" + std::to_string(++nextUserId)}, email, name, std::nullopt, std::nullopt};
    usersByEmail[email.value] = user;
    usersById[user.id.str()] = user;
    return user;
  }
  void updateName(const UserId& userId, const std::string& name) override {
    auto it = usersById.find(userId.str());
    if (it == usersById.end()) return;
    it->second.name = name;
    usersByEmail[it->second.email.value].name = name;
  }
  LegacyCloseResult closeAccount(const UserId& userId, UnixMs now, UnixMs deadline) override {
    RevokedCredentials revoked{revokeAllSessions(userId), keys ? keys->revokeAll(userId) : 0};
    const auto user = findUserById(userId);
    if (user && user->closesAt) return {*user->closesAt, std::move(revoked)};
    setDeleted(userId, now, deadline);
    return {deadline, std::move(revoked)};
  }
  ClosureReceipt closureReceipt(const UserId& userId, const AccountClosure& operation, UnixMs now) override {
    if (failClosure) throw std::runtime_error("private closure storage failure");
    const auto found = closures.find(operation.operationId);
    if (found == closures.end()) return {};
    const auto& row = found->second;
    if (row.account != userId || row.operation.proofDigest != operation.proofDigest ||
        row.operation.requestedAt != operation.requestedAt || now >= row.receipt.expiresAt) return {};
    return row.receipt;
  }
  AccountCloseResult closeWithReceipt(const UserId& userId, const AccountClosure& operation,
      const std::string& sessionDigest, Clock& clock) override {
    if (failClosure) throw std::runtime_error("private closure storage failure");
    const UnixMs now = clock.nowMs();
    if (closures.contains(operation.operationId)) return {closureReceipt(userId, operation, now), {}};
    if (!operation.freshAt(now))
      return {{operation.requestedAt > now ? ClosureOutcome::clockAhead : ClosureOutcome::unavailable}, {}};
    const auto user = findUserById(userId);
    const auto session = findSession(sessionDigest);
    if (!user || user->deletedAt || !session || session->user != userId || now >= session->expiresAt)
      return {{ClosureOutcome::unauthorized}, {}};
    ClosureReceipt receipt{ClosureOutcome::closed, closesAt(now), now + AuthPolicy::closeReceiptLifetimeMs};
    LegacyCloseResult closed = closeAccount(userId, now, receipt.closesAt);
    closures.emplace(operation.operationId, CloseRow{userId, operation, receipt});
    return {receipt, std::move(closed.revoked)};
  }
  Revival reviveUser(const UserId& userId, UnixMs now) override {
    auto it = usersById.find(userId.str());
    if (it == usersById.end() || !it->second.deletedAt || closeIsFinal(it->second, now)) return Revival::refused;
    if (owedErasures.contains(userId.str())) return Revival::erasureOwed;
    setDeleted(userId, std::nullopt);
    return Revival::revived;
  }
  std::vector<std::string> deleteUser(const UserId& userId) {
    auto it = usersById.find(userId.str());
    if (it == usersById.end()) return {};
    usersByEmail.erase(it->second.email.value);
    usersById.erase(it);
    for (auto row = identities.begin(); row != identities.end();) {
      if (row->second == userId) row = identities.erase(row);
      else ++row;
    }
    return revokeSessionsWhere([&](const auto& session) { return session.second.user == userId; });
  }
  // The earliest final first, as the real one orders them; ties fall to the id.
  std::vector<UserId> finalClosedAccounts(UnixMs now, int limit) override {
    std::vector<User> closed;
    for (const auto& [id, user] : usersById)
      if (closeIsFinal(user, now)) closed.push_back(user);
    std::sort(closed.begin(), closed.end(), [](const User& a, const User& b) {
      return std::pair(*a.closesAt, a.id.str()) < std::pair(*b.closesAt, b.id.str());
    });
    std::vector<UserId> ids;
    for (const User& user : closed)
      if (static_cast<int>(ids.size()) < limit) ids.push_back(user.id);
    return ids;
  }
  // The account's row, its doors and its sessions are all this fake holds of it.
  bool eraseAccount(const UserId& userId, UnixMs now) override {
    auto it = usersById.find(userId.str());
    if (it == usersById.end() || !closeIsFinal(it->second, now)) return false;
    deleteUser(userId);
    owedErasures.erase(userId.str());
    erased.push_back(userId.str());
    return true;
  }
  // `erasureOwed` plays a roadmap service yet to erase: the final account stays, holding its address, and no sign-in
  // revives it, whatever its clock reads.
  AccountEnd endAccount(const UserId& userId, UnixMs now) override {
    const auto it = usersById.find(userId.str());
    if (erasureOwed && it != usersById.end() && closeIsFinal(it->second, now)) {
      owedErasures.insert(userId.str());
      return AccountEnd::owed;
    }
    return eraseAccount(userId, now) ? AccountEnd::erased : AccountEnd::notFinal;
  }

  std::optional<UserId> findIdentity(Provider provider, const std::string& subject) override {
    auto it = identities.find({toString(provider), subject});
    if (it == identities.end()) return std::nullopt;
    return it->second;
  }
  void bindIdentity(Provider provider, const std::string& subject, const UserId& userId,
                    const std::string& email) override {
    identities.insert_or_assign({toString(provider), subject}, userId);
    identityMethods.insert_or_assign({toString(provider), subject}, SignInMethod{provider, email, isPrivateRelay(Email{email})});
  }
  bool tryBindIdentity(const ProviderIdentity& identity, const UserId& userId) override {
    const auto owner = findIdentity(identity.provider, identity.subject);
    if (owner && *owner != userId) return false;
    if (!owner) {
      bindIdentity(identity.provider, identity.subject, userId, identity.email.value);
      identityMethods.at({toString(identity.provider), identity.subject}).relay = trustOf(identity) == AddressTrust::appOnly;
    }
    if (identity.appleRefreshToken) appleRefreshTokens.insert_or_assign(identity.subject, *identity.appleRefreshToken);
    return true;
  }
  std::variant<std::optional<User>, ErasureOwed> signInApple(const ProviderIdentity& identity, const UserId& userId,
      const std::string& sessionDigest, UnixMs expiresAt, const std::string& userAgent, UnixMs now) override {
    auto user = findUserById(userId);
    if (user && owedErasures.contains(userId.str())) return ErasureOwed{};
    const auto owner = findIdentity(Provider::apple, identity.subject);
    if (!user || (owner && *owner != userId)) return std::nullopt;
    insertSession(sessionDigest, userId, expiresAt, userAgent, now);
    tryBindIdentity(identity, userId);
    if (user->deletedAt) { setDeleted(userId, std::nullopt); user->deletedAt = user->closesAt = std::nullopt; }
    return user;
  }
  std::vector<SignInMethod> signInMethods(const UserId& userId) override {
    std::vector<SignInMethod> out;
    for (const auto& [key, owner] : identities)
      if (owner == userId && identityMethods.count(key)) out.push_back(identityMethods.at(key));
    return out;
  }
  bool unbindIdentity(Provider provider, const UserId& userId) override {
    bool removed = false;
    for (auto row = identities.begin(); row != identities.end();) {
      if (row->second == userId && row->first.first == toString(provider)) {
        identityMethods.erase(row->first);
        appleRefreshTokens.erase(row->first.second);
        row = identities.erase(row);
        removed = true;
      } else ++row;
    }
    return removed;
  }
  TakeOverOutcome takeOverIdentity(const ProviderIdentity& identity, const UserId& from, const UserId& to,
                                   UnixMs) override {
    if (refuseTakeOver || findIdentity(identity.provider, identity.subject) != std::optional<UserId>{from})
      return FoldRefused{};
    if (releaseMoved) return *releaseMoved;
    identities.at({toString(identity.provider), identity.subject}) = to;
    if (identity.appleRefreshToken) appleRefreshTokens.insert_or_assign(identity.subject, *identity.appleRefreshToken);
    return Folded{deleteUser(from)};
  }
  void insertAppleTicket(const std::string& digest, const StoredAppleTicket& ticket) override {
    appleTickets.insert_or_assign(digest, ticket);
  }
  std::optional<StoredAppleTicket> findAppleTicket(const std::string& digest, UnixMs now) override {
    const auto row = appleTickets.find(digest);
    if (row == appleTickets.end() || spentAppleTickets.count(digest) || now >= row->second.expiresAt) return std::nullopt;
    return row->second;
  }
  void spendAppleTicketsOnDoor(const std::string& subject, UnixMs now) override {
    std::optional<StoredAppleTicket> newest;
    for (const auto& [digest, ticket] : appleTickets) {
      if (ticket.identity.subject != subject || !findAppleTicket(digest, now)) continue;
      spentAppleTickets.insert(digest);
      if (ticket.identity.appleRefreshToken && (!newest || ticket.expiresAt > newest->expiresAt)) newest = ticket;
    }
    const bool doorHoldsNone = findIdentity(Provider::apple, subject) && !appleRefreshTokens.count(subject);
    if (newest && doorHoldsNone) appleRefreshTokens.insert_or_assign(subject, *newest->identity.appleRefreshToken);
  }
  AppleTicketResult redeemAppleTicket(const std::string& digest, UnixMs now,
      const std::optional<UserId>& target, const std::string& name, const std::string& sessionDigest,
      UnixMs expiresAt, const std::string& userAgent, const std::string& codeLinkDigest = "") override {
    const auto ticket = findAppleTicket(digest, now);
    if (!ticket) return {AppleTicketOutcome::expired, std::nullopt};
    if (target && owedErasures.contains(target->str())) return {AppleTicketOutcome::erasureOwed, std::nullopt};
    if (!codeLinkDigest.empty()) {
      if (!consumeLink(codeLinkDigest, now)) return {AppleTicketOutcome::codeRefused, std::nullopt};
      if (!target) return {AppleTicketOutcome::noAccount, std::nullopt};
    }
    auto user = target ? findUserById(*target) : findUserByEmail(ticket->identity.email);
    if (const auto bound = findIdentity(Provider::apple, ticket->identity.subject))
      if (!user || *bound != user->id) return {AppleTicketOutcome::identityTaken, std::nullopt};
    if (target && !user) return {AppleTicketOutcome::noAccount, std::nullopt};
    if (!target && user) {
      spentAppleTickets.insert(digest);
      return {AppleTicketOutcome::expired, std::nullopt};
    }
    const bool created = !user;
    if (!user) user = createUser(ticket->identity.email, name);
    if (user->deletedAt) { setDeleted(user->id, std::nullopt); user->deletedAt = user->closesAt = std::nullopt; }
    tryBindIdentity(ticket->identity, user->id);
    insertSession(sessionDigest, user->id, expiresAt, userAgent, now);
    const auto code = links.find(codeLinkDigest);
    if (code != links.end() && !code->second.forkSource.empty())
      followedForks.push_back(user->id.str() + " " + code->second.forkSource);
    spentAppleTickets.insert(digest);
    if (created) for (const auto& [key, stored] : appleTickets)
      if (stored.identity.subject == ticket->identity.subject) spentAppleTickets.insert(key);
    return {AppleTicketOutcome::completed, user, created};
  }
  // `refuseFold` plays data written to `from` after the service asked its footprint; `foldedFirst`, a link of `from`
  // from another tab folding it after this one's session was read.
  FoldOutcome foldAccount(const UserId& from, const UserId& to, const std::string& linkDigest, UnixMs now) override {
    const auto link = links.find(linkDigest);
    if (link == links.end() || link->second.consumedAt) return FoldLinkSpent{};
    if (refuseFold) return FoldRefused{};
    if (foldedFirst || !usersById.count(from.str())) return FoldedAccountGone{};
    if (releaseMoved) return *releaseMoved;
    link->second.consumedAt = now;
    for (auto& [key, owner] : identities)
      if (owner == from) owner = to;
    return Folded{deleteUser(from)};
  }

  void insertLink(const std::string& digest, const std::string& codeDigest, const Email& email,
                  UnixMs createdAt, UnixMs expiresAt, const std::string& forkSource) override {
    if (failLinks) throw std::runtime_error("private link storage failure");
    links[digest] = LinkRow{email, createdAt, expiresAt, std::nullopt, forkSource, codeDigest, 0};
  }
  int countRecentLinks(const Email& email, UnixMs since) override {
    int count = 0;
    for (const auto& [digest, row] : links) {
      if (row.email == email && !row.consumedAt && row.createdAt >= since) ++count;
    }
    return count;
  }
  std::optional<StoredLink> findLink(const std::string& digest) override {
    auto it = links.find(digest);
    if (it == links.end()) return std::nullopt;
    return StoredLink{it->second.email, it->second.consumedAt.has_value(), it->second.expiresAt,
                      it->second.forkSource};
  }
  std::optional<StoredSignInCode> findLiveCode(const Email& email, UnixMs now,
                                               int maxAttempts) override {
    const std::string* bestDigest = nullptr;
    const LinkRow* best = nullptr;
    for (const auto& [digest, row] : links) {
      if (!(row.email == email) || row.codeDigest.empty() || row.consumedAt) continue;
      if (now >= row.expiresAt || row.attempts >= maxAttempts) continue;
      if (best && best->createdAt >= row.createdAt) continue;
      best = &row;
      bestDigest = &digest;
    }
    if (!best) return std::nullopt;
    return StoredSignInCode{*bestDigest, best->codeDigest, best->forkSource};
  }
  int spendCodeAttempt(const std::string& digest, int maxAttempts) override {
    auto it = links.find(digest);
    if (it == links.end() || it->second.consumedAt) return 0;
    if (it->second.attempts >= maxAttempts) return 0;  // the WHERE gate: the cap is spent
    return ++it->second.attempts;
  }
  bool consumeLink(const std::string& digest, UnixMs at) override {
    auto it = links.find(digest);
    if (it == links.end() || it->second.consumedAt) return false;  // already spent, or unknown
    it->second.consumedAt = at;
    return true;
  }

  void insertSession(const std::string& digest, const UserId& user, UnixMs expiresAt,
                     const std::string& userAgent, UnixMs seenAt) override {
    sessions[digest] = SessionRecord{"sess" + std::to_string(++nextSessionId), user, expiresAt,
                                     userAgent, seenAt, seenAt};
  }
  void insertForkedSession(const std::string& digest, const UserId& user, UnixMs expiresAt,
                           const std::string& userAgent, UnixMs seenAt, const std::string& forkSource) override {
    insertSession(digest, user, expiresAt, userAgent, seenAt);
    followedForks.push_back(user.str() + " " + forkSource);
  }
  std::optional<StoredSession> findSession(const std::string& digest) override {
    auto it = sessions.find(digest);
    if (it == sessions.end()) return std::nullopt;
    return StoredSession{it->second.id, it->second.user, it->second.expiresAt, it->second.syncReplica,
                         it->second.roadmapReplica, it->second.journalReplica};
  }
  bool refreshSession(const std::string& digest, UnixMs expiresAt, UnixMs seenAt,
                      const std::string& userAgent) override {
    auto it = sessions.find(digest);
    if (it == sessions.end()) return false;
    it->second.expiresAt = expiresAt;
    it->second.lastSeenMs = seenAt;
    if (!userAgent.empty()) it->second.userAgent = userAgent;  // heal only when the request carries it
    return true;
  }
  void deleteSession(const std::string& digest) override { sessions.erase(digest); }
  Recorded recordSyncReplica(const std::string& sessionDigest, const UserId& account, const std::string& replica) override {
    auto it = sessions.find(sessionDigest);
    if (it == sessions.end() || it->second.user != account) return Recorded::absent;
    if (it->second.syncReplica == replica) return Recorded::unchanged;
    it->second.syncReplica = replica;
    return Recorded::changed;
  }
  bool recordServiceReplica(ProductService service, const std::string& sessionId, const std::string& replica,
                            UnixMs now) override {
    for (auto& [digest, record] : sessions) {
      if (record.id != sessionId || sessionExpired(record.expiresAt, now)) continue;
      switch (service) {
        case ProductService::roadmap: record.roadmapReplica = replica; break;
        case ProductService::gym: record.syncReplica = replica; break;
        case ProductService::journal: record.journalReplica = replica; break;
      }
      return true;
    }
    return false;
  }

  std::vector<SessionRow> listSessions(const UserId& userId) override {
    std::vector<SessionRow> out;
    for (const auto& [digest, record] : sessions) {
      if (!(record.user == userId)) continue;
      out.push_back(SessionRow{record.id, digest, record.userAgent, record.lastSeenMs, record.createdAtMs});
    }
    return out;
  }
  std::optional<std::string> revokeSession(const UserId& userId, const std::string& sessionId) override {
    for (auto it = sessions.begin(); it != sessions.end(); ++it) {
      if (it->second.id == sessionId && it->second.user == userId) {
        std::string digest = it->first;
        sessions.erase(it);
        return digest;
      }
    }
    return std::nullopt;
  }
  std::vector<std::string> revokeSessionsExcept(const UserId& userId, const std::string& keepDigest) override {
    return revokeSessionsWhere([&](const auto& session) { return session.second.user == userId && session.first != keepDigest; });
  }
  std::vector<std::string> revokeAllSessions(const UserId& userId) override {
    return revokeSessionsWhere([&](const auto& session) { return session.second.user == userId; });
  }
  std::vector<std::string> revokeSessionsWhere(const std::function<bool(const std::pair<const std::string, SessionRecord>&)>& revokes) {
    std::vector<std::string> revoked;
    for (auto it = sessions.begin(); it != sessions.end();) {
      if (!revokes(*it)) {
        ++it;
        continue;
      }
      revoked.push_back(it->first);
      it = sessions.erase(it);
    }
    return revoked;
  }

  void setDeleted(const UserId& userId, std::optional<UnixMs> at, std::optional<UnixMs> closesAt = std::nullopt) {
    auto it = usersById.find(userId.str());
    if (it == usersById.end()) return;
    it->second.deletedAt = at;
    it->second.closesAt = closesAt;
    usersByEmail[it->second.email.value].deletedAt = at;
    usersByEmail[it->second.email.value].closesAt = closesAt;
  }
};

// Every account named here holds something a merge would destroy. The real one is a UNION of per-product existence probes.
struct FakeAccountFootprint : AccountFootprint {
  std::set<std::string> withData;
  std::optional<std::string> unanswered;  // the footprint kept elsewhere gives no answer, worded so
  bool anyData(const UserId& userId) override {
    if (unanswered) throw FootprintUnanswered(*unanswered);
    return withData.count(userId.str()) > 0;
  }
};

// Every digest the account service reported revoked, in order.
struct FakeSessionRevocations : SessionRevocations {
  std::vector<std::string> digests;
  void revoked(const std::vector<std::string>& revoked) override { digests.insert(digests.end(), revoked.begin(), revoked.end()); }
};

struct FakeOAuthRepository : OAuthRepository {
  std::map<std::string, OAuthClient> clients;
  std::map<std::string, StoredCode> codes;
  std::map<std::string, StoredToken> access;
  struct Refresh { StoredToken grant; UnixMs expiresAt; std::string accessDigest; UnixMs spentMs = 0; bool spent = false; };
  std::map<std::string, Refresh> refreshes;
  struct GrantRow { UnixMs grantedMs = 0; UnixMs lastUsedMs = 0; std::string scope; std::string id; };
  std::map<std::pair<std::string, std::string>, GrantRow> grants;  // (userId, clientId) -> row
  int nextGrantId = 0;

  UnixMs registeredAt = 0;  // the instant the next registerClient is stamped with, for the window
  std::map<std::string, UnixMs> registeredMs;

  void registerClient(const OAuthClient& client) override {
    clients[client.clientId] = client;
    registeredMs[client.clientId] = registeredAt;
  }
  std::optional<OAuthClient> findClient(const std::string& id) override {
    auto it = clients.find(id);
    if (it == clients.end()) return std::nullopt;
    return it->second;
  }
  int unattachedClientsSince(UnixMs sinceMs) override {
    int count = 0;
    for (const auto& [id, client] : clients) {
      if (registeredMs.count(id) && registeredMs.at(id) <= sinceMs) continue;
      bool attached = false;
      for (const auto& [key, row] : grants)
        if (key.second == id) attached = true;
      if (!attached) ++count;
    }
    return count;
  }
  bool rejectCode = false;
  bool insertCode(const std::string& digest, const StoredCode& code, const std::string&, UnixMs) override {
    if (rejectCode) return false;
    codes[digest] = code;
    return true;
  }
  // Every session reads as live: whether a code's session is, the Postgres store decides (PgOAuthRepositoryTest).
  std::optional<StoredCode> takeCode(const std::string& digest, UnixMs) override {
    auto it = codes.find(digest);
    if (it == codes.end()) return std::nullopt;
    StoredCode code = it->second;
    codes.erase(it);
    return code;
  }
  bool rejectToken = false;
  bool insertToken(const std::string& accessDigest, const std::string& refreshDigest,
                   const StoredToken& token, UnixMs refreshExpiresAt, UnixMs grantAt) override {
    if (rejectToken) return false;
    access[accessDigest] = token;
    refreshes[refreshDigest] = Refresh{token, refreshExpiresAt, accessDigest, 0, false};
    recordGrant(token.user, token.clientId, grantAt, token.scope);
    return true;
  }
  // The account's close and OAuth generation are the Postgres store's to fence (PgOAuthRepositoryTest).
  std::optional<AccessToken> findAccessToken(const std::string& digest) override {
    auto token = access.find(digest);
    if (token == access.end()) return std::nullopt;
    auto grant = grants.find({token->second.user.str(), token->second.clientId});
    if (grant == grants.end()) return AccessToken{token->second, std::nullopt};
    return AccessToken{token->second, grant->second.id};
  }
  // `rejectToken` plays an account whose generation moved on: nothing rotates. Whether the token's grant is revoked is
  // the Postgres store's to hold against a refresh (PgOwedCallsTest).
  RefreshRotation refresh(const std::string& digest, const std::string& clientId, const RefreshedPair& pair,
                          UnixMs now) override {
    if (rejectToken) return RefreshRotation{RefreshOutcome::unknown, std::nullopt};
    auto it = refreshes.find(digest);
    if (it == refreshes.end()) return RefreshRotation{RefreshOutcome::unknown, std::nullopt};
    if (it->second.spent)
      return RefreshRotation{RefreshOutcome::reused, it->second.grant, it->second.spentMs};
    if (it->second.expiresAt <= now) return RefreshRotation{RefreshOutcome::unknown, std::nullopt};
    it->second.spent = true;
    it->second.spentMs = now;
    access.erase(it->second.accessDigest);  // the pair dies together, as the row does
    const StoredToken spent = it->second.grant;
    if (spent.clientId != clientId) return RefreshRotation{RefreshOutcome::foreignClient, spent, now};

    StoredToken minted = spent;
    minted.expiresAt = pair.accessExpiresAt;
    access[pair.accessDigest] = minted;
    refreshes[pair.refreshDigest] = Refresh{minted, pair.refreshExpiresAt, pair.accessDigest, 0, false};
    return RefreshRotation{RefreshOutcome::rotated, spent, now};
  }

  void recordGrant(const UserId& user, const std::string& clientId, UnixMs now,
                   const std::string& scope) {
    auto key = std::make_pair(user.str(), clientId);
    auto it = grants.find(key);
    if (it == grants.end()) {
      grants[key] = GrantRow{now, now, scope, "grant" + std::to_string(++nextGrantId)};
      return;
    }
    it->second.grantedMs = std::min(it->second.grantedMs, now);  // set once, kept as the earliest
    it->second.lastUsedMs = now;
    it->second.scope = scope;  // a re-consent that narrows the grant narrows what settings shows
  }
  void touchGrantUsed(const UserId& user, const std::string& clientId, UnixMs now,
                      UnixMs minIntervalMs) override {
    auto it = grants.find({user.str(), clientId});
    if (it != grants.end() && now - it->second.lastUsedMs > minIntervalMs) it->second.lastUsedMs = now;
  }
  std::vector<GrantView> listGrants(const UserId& user) override {
    std::vector<GrantView> out;
    for (const auto& [key, row] : grants) {
      if (key.first != user.str()) continue;
      std::string name;
      auto c = clients.find(key.second);
      if (c != clients.end()) name = c->second.name;
      out.push_back(GrantView{key.second, name, row.grantedMs, row.lastUsedMs, row.scope});
    }
    return out;
  }
  void revokeGrant(const UserId& user, const std::string& clientId) override {
    grants.erase({user.str(), clientId});
    eraseTokens([&](const StoredToken& t) { return t.user == user && t.clientId == clientId; });
    eraseCodes([&](const StoredCode& c) { return c.user == user && c.clientId == clientId; });
  }

  template <typename Pred>
  void eraseTokens(Pred match) {
    for (auto it = access.begin(); it != access.end();) {
      if (match(it->second)) it = access.erase(it);
      else ++it;
    }
    for (auto it = refreshes.begin(); it != refreshes.end();) {
      if (match(it->second.grant)) it = refreshes.erase(it);
      else ++it;
    }
  }
  template <typename Pred>
  void eraseCodes(Pred match) {
    for (auto it = codes.begin(); it != codes.end();) {
      if (match(it->second)) it = codes.erase(it);
      else ++it;
    }
  }
};

// The copy of every entitlement as rows planted whole. `subscribe` plants the row an active production subscription
// leaves: access until 2100, far past any FakeClock.
struct FakeEntitlementCopy : subscriptions::EntitlementReader {
  std::map<std::string, subscriptions::EntitlementResponse> byAccount;

  std::optional<subscriptions::EntitlementResponse> find(const UserId& account) override {
    const auto it = byAccount.find(account.str());
    if (it == byAccount.end()) return std::nullopt;
    return it->second;
  }

  void plant(const UserId& account, std::optional<std::int64_t> productionUntil,
             std::optional<std::int64_t> sandboxUntil = std::nullopt) {
    Json::Value body(Json::objectValue);
    body["accountId"] = account.str();
    for (const auto& [environment, until] : {std::pair{"production", productionUntil}, std::pair{"sandbox", sandboxUntil}}) {
      Json::Value& block = body[environment];
      block["plan"] = until ? Json::Value("windmill_one") : Json::Value(Json::nullValue);
      block["accessUntil"] = until ? Json::Value(Json::Int64{*until}) : Json::Value(Json::nullValue);
      block["governing"] = Json::Value(Json::nullValue);
      block["others"] = Json::Value(Json::arrayValue);
    }
    byAccount.insert_or_assign(account.str(), subscriptions::EntitlementResponse{body});
  }

  void subscribe(const UserId& account) { plant(account, 4'102'444'800'000); }
};

}
