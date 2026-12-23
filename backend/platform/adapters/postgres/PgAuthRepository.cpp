#include "platform/adapters/postgres/PgAuthRepository.h"

#include "platform/adapters/json/JsonText.h"
#include "platform/adapters/postgres/PgPool.h"
#include "platform/application/WriteObservation.h"
#include "platform/domain/Overloaded.h"

#include <pqxx/pqxx>

#include <stdexcept>
#include <utility>
#include <vector>

namespace wm {

PgAuthRepository::PgAuthRepository(std::shared_ptr<PgPool> pool, std::shared_ptr<PgAccountFootprint> footprint,
                                   std::vector<AccountErasure> productErasures, std::shared_ptr<PgOAuthRepository> oauth,
                                   std::shared_ptr<PgMcpKeyRepository> keys, std::shared_ptr<ServiceOwing> owing)
    : pool_(std::move(pool)), footprint_(std::move(footprint)), productErasures_(std::move(productErasures)),
      owing_(owing ? std::move(owing) : std::make_shared<OwingNothing>()),
      oauth_(oauth ? std::move(oauth) : std::make_shared<PgOAuthRepository>(pool_, owing_)),
      keys_(keys ? std::move(keys) : std::make_shared<PgMcpKeyRepository>(pool_, owing_)) {}

namespace {
// A users row → User, carrying the close and the instant it turns final (null deleted_at → a live account).
// `const auto&` for the row: pqxx names the row type differently across versions (row vs row_ref),
// and deducing it keeps the build portable macOS↔Linux.
std::optional<UnixMs> msOf(const auto& field) {
  if (field.is_null()) return std::nullopt;
  return static_cast<UnixMs>(field.template as<long long>());
}
User userFrom(const auto& row) {
  return User{UserId{row["id"].template as<std::string>()}, Email{row["email"].template as<std::string>()},
              row["name"].template as<std::string>(), msOf(row["deleted_ms"]), msOf(row["closes_ms"])};
}
const char* kUserColumns =
    "id::text, email::text, name, (extract(epoch from deleted_at) * 1000)::bigint AS deleted_ms, "
    "(extract(epoch from closes_at) * 1000)::bigint AS closes_ms";
// The column of a session's row each service's replica is recorded in: gym's is the one the platform's own sync writes.
std::string replicaColumn(ProductService service) {
  switch (service) {
    case ProductService::roadmap: return "roadmap_replica";
    case ProductService::gym: return "sync_replica";
    case ProductService::journal: return "journal_replica";
  }
  throw std::logic_error("a session keeps no replica of an unknown service");
}
// The token_hash of every row a statement answered.
std::vector<std::string> digestsOf(const pqxx::result& rows) {
  std::vector<std::string> digests;
  for (const auto& row : rows) digests.push_back(row["token_hash"].template as<std::string>());
  return digests;
}
// Binds the Apple door ($1 subject) to the account ($2) unless another account holds it, answering the account when it
// did. A sealed refresh token ($5 key, $6 box) replaces the one the door kept; a sign-in that brought none keeps it.
const char* kBindAppleDoor =
    "INSERT INTO user_identities(provider,subject,user_id,email_at_link,relay,seal_key,refresh_token_sealed) "
    "VALUES('apple',$1,$2::uuid,$3,$4,$5,$6) "
    "ON CONFLICT(provider,subject) DO UPDATE SET user_id=excluded.user_id, "
    "seal_key=coalesce(excluded.seal_key,user_identities.seal_key), "
    "refresh_token_sealed=coalesce(excluded.refresh_token_sealed,user_identities.refresh_token_sealed) "
    "WHERE user_identities.user_id=excluded.user_id RETURNING user_id";
// The subject's ($1) mutex, taken before any of its tickets is read for a spend.
const char* kLockSubjectTickets = "SELECT pg_advisory_xact_lock(hashtext('apple-ticket'),hashtext($1))";
// Every door's new session: its digest ($1), account ($2), expiry ($3), its request's user agent ($4) and seen time ($5).
const char* kInsertSession =
    "INSERT INTO sessions(token_hash,user_id,expires_ms,user_agent,last_seen_ms) VALUES($1,$2::uuid,$3,$4,$5)";
// Spends every ticket of the subject ($1) not yet spent at $2, and the tokens they held.
const char* kSpendSubjectTickets =
    "UPDATE apple_tickets SET consumed_ms=$2,seal_key=NULL,refresh_token_sealed=NULL WHERE subject=$1 AND consumed_ms IS NULL";
std::optional<std::string> sealKeyOf(const std::optional<SealedSecret>& token) {
  return token ? std::optional{token->key} : std::nullopt;
}
std::optional<std::string> sealedBoxOf(const std::optional<SealedSecret>& token) {
  return token ? std::optional{token->box} : std::nullopt;
}
std::optional<SealedSecret> sealedTokenFrom(const auto& row) {
  if (row["refresh_token_sealed"].is_null()) return std::nullopt;
  return SealedSecret{row["seal_key"].template as<std::string>(), row["refresh_token_sealed"].template as<std::string>()};
}
}

std::optional<User> PgAuthRepository::findUserByEmail(const Email& email) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "SELECT " + std::string(kUserColumns) + " FROM users WHERE email = $1", email.value);
  if (rows.empty()) return std::nullopt;
  return userFrom(rows[0]);
}

std::optional<User> PgAuthRepository::findUserById(const UserId& id) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "SELECT " + std::string(kUserColumns) + " FROM users WHERE id = $1::uuid", id.str());
  if (rows.empty()) return std::nullopt;
  return userFrom(rows[0]);
}

User PgAuthRepository::createUser(const Email& email, const std::string& name) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  // Two first sign-ins at one address race here; the loser answers the account the winner made, and only the winner owes
  // the product services the new account's name.
  pqxx::result rows = txn.exec_params(
      "INSERT INTO users (id, email, name) VALUES (gen_random_uuid(), $1, $2) "
      "ON CONFLICT (email) DO UPDATE SET email = users.email "
      "RETURNING " + std::string(kUserColumns) + ", xmax = 0 AS inserted",
      email.value, name);
  const User user = userFrom(rows[0]);
  if (rows[0]["inserted"].as<bool>()) owing_->accountNamed(txn, user.id, user.name);
  txn.commit();
  return user;
}

void PgAuthRepository::updateName(const UserId& userId, const std::string& name) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const pqxx::result renamed = txn.exec_params("UPDATE users SET name = $2 WHERE id = $1::uuid", userId.str(), name);
  if (renamed.affected_rows() != 0) owing_->accountNamed(txn, userId, name);
  txn.commit();
}

RevokedCredentials PgAuthRepository::revokeCredentials(pqxx::work& txn, const UserId& userId) {
  const pqxx::result sessions = txn.exec_params(
      "SELECT id::text, token_hash FROM sessions WHERE user_id = $1::uuid AND revoked_ms IS NULL ORDER BY id FOR UPDATE",
      userId.str());
  std::vector<std::string> digests = endSessions(txn, sessions);
  oauth_->revokeAllGrants(txn, userId);
  const std::size_t keys = keys_->revokeAll(txn, userId);
  return {std::move(digests), keys};
}

std::vector<std::string> PgAuthRepository::endSessions(pqxx::work& txn, const pqxx::result& selected) {
  std::vector<std::string> ids;
  for (const auto& row : selected) ids.push_back(row["id"].template as<std::string>());

  switch (owing_->credentialsEnded(txn, ids)) {
    case ServiceOwing::Ending::now:
      for (const std::string& id : ids) txn.exec_params("DELETE FROM sessions WHERE id = $1::uuid", id);
      break;
    case ServiceOwing::Ending::marked:
      for (const std::string& id : ids)
        txn.exec_params("UPDATE sessions SET revoked_ms = (extract(epoch from clock_timestamp()) * 1000)::bigint "
                        "WHERE id = $1::uuid",
                        id);
      break;
  }
  return digestsOf(selected);
}

LegacyCloseResult PgAuthRepository::closeAccount(const UserId& userId, UnixMs now, UnixMs closesAt) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  // Locked first, as the receipted close locks it, so the two closes queue at the row and never at each other's
  // sessions.
  if (txn.exec_params("SELECT 1 FROM users WHERE id = $1::uuid FOR UPDATE", userId.str()).empty())
    throw std::runtime_error("Account closure unavailable");
  RevokedCredentials revoked = revokeCredentials(txn, userId);
  const auto rows = txn.exec_params("UPDATE users SET deleted_at = coalesce(deleted_at, to_timestamp($2::double precision / 1000.0)), "
                  "closes_at = coalesce(closes_at, to_timestamp($3::double precision / 1000.0)), "
                  "oauth_generation = oauth_generation + CASE WHEN deleted_at IS NULL THEN 1 ELSE 0 END WHERE id = $1::uuid "
                  "RETURNING (extract(epoch from closes_at) * 1000)::bigint",
                  userId.str(), static_cast<long long>(now), static_cast<long long>(closesAt));
  txn.commit();
  return {rows[0][0].as<UnixMs>(), std::move(revoked)};
}

AccountCloseResult PgAuthRepository::closeWithReceipt(const UserId& userId, const AccountClosure& operation,
    const std::string& sessionDigest, Clock& clock) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const auto account = txn.exec_params("SELECT deleted_at IS NULL AS live FROM users WHERE id = $1::uuid FOR UPDATE", userId.str());
  const UnixMs now = clock.nowMs();
  const auto previous = txn.exec_params(
      "SELECT proof_hash, requested_ms, closes_ms, expires_ms FROM account_closures WHERE account_id = $1::uuid AND operation_id = $2::uuid",
      userId.str(), operation.operationId);
  if (!previous.empty()) {
    const auto& row = previous[0];
    if (row["proof_hash"].as<std::string>() != operation.proofDigest ||
        row["requested_ms"].as<UnixMs>() != operation.requestedAt || row["expires_ms"].as<UnixMs>() <= now) return {};
    return {{ClosureOutcome::closed, row["closes_ms"].as<UnixMs>(), row["expires_ms"].as<UnixMs>()}, {}};
  }
  if (!operation.freshAt(now))
    return {{operation.requestedAt > now ? ClosureOutcome::clockAhead : ClosureOutcome::unavailable}, {}};
  if (account.empty() || !account[0]["live"].as<bool>()) return {{ClosureOutcome::unauthorized}, {}};
  const auto session = txn.exec_params(
      "SELECT 1 FROM sessions WHERE token_hash = $1 AND user_id = $2::uuid AND expires_ms > $3 AND revoked_ms IS NULL "
      "FOR UPDATE",
      sessionDigest, userId.str(), now);
  if (session.empty()) return {{ClosureOutcome::unauthorized}, {}};
  const UnixMs deadline = closesAt(now);
  const UnixMs expires = now + AuthPolicy::closeReceiptLifetimeMs;
  const auto inserted = txn.exec_params(
      "INSERT INTO account_closures (operation_id, account_id, proof_hash, requested_ms, closes_ms, expires_ms) "
      "VALUES ($1::uuid, $2::uuid, $3, $4, $5, $6) ON CONFLICT (operation_id) DO NOTHING",
      operation.operationId, userId.str(), operation.proofDigest, operation.requestedAt, deadline, expires);
  if (inserted.affected_rows() == 0) return {};
  RevokedCredentials revoked = revokeCredentials(txn, userId);
  txn.exec_params("UPDATE users SET deleted_at = to_timestamp($2::double precision / 1000.0), "
                 "closes_at = to_timestamp($3::double precision / 1000.0), oauth_generation = oauth_generation + 1 WHERE id = $1::uuid", userId.str(), now, deadline);
  txn.commit();
  markCurrentWrite();
  return {{ClosureOutcome::closed, deadline, expires}, std::move(revoked)};
}

ClosureReceipt PgAuthRepository::closureReceipt(const UserId& userId, const AccountClosure& operation, UnixMs now) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const auto rows = txn.exec_params(
      "SELECT closes_ms, expires_ms FROM account_closures WHERE account_id = $1::uuid AND operation_id = $2::uuid "
      "AND proof_hash = $3 AND requested_ms = $4 AND expires_ms > $5",
      userId.str(), operation.operationId, operation.proofDigest, operation.requestedAt, now);
  if (rows.empty()) return {};
  return {ClosureOutcome::closed, rows[0]["closes_ms"].as<UnixMs>(), rows[0]["expires_ms"].as<UnixMs>()};
}

AuthRepository::Revival PgAuthRepository::reviveUser(const UserId& userId, UnixMs now) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  // The update waits out a final close that holds the row, and holds it from then on, so the statement after it reads
  // every erasure owed before this revive and none can be owed until it commits.
  const pqxx::result revived = txn.exec_params(
      "UPDATE users SET deleted_at = NULL, closes_at = NULL WHERE id = $1::uuid AND deleted_at IS NOT NULL "
      "AND (closes_at IS NULL OR closes_at > to_timestamp($2::double precision / 1000.0))",
      userId.str(), static_cast<long long>(now));
  if (revived.affected_rows() == 0) return Revival::refused;
  if (owing_->erasureOwed(txn, userId)) return Revival::erasureOwed;

  txn.commit();
  return Revival::revived;
}

std::vector<UserId> PgAuthRepository::finalClosedAccounts(UnixMs now, int limit) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  // An account whose erasure is owed is the product services' to answer: left out, so it never fills the limit.
  Json::Value owed(Json::arrayValue);
  for (const UserId& account : owing_->erasuresOwed(txn)) owed.append(account.str());

  const pqxx::result rows = txn.exec_params(
      "SELECT id::text FROM users WHERE deleted_at IS NOT NULL "
      "AND closes_at <= to_timestamp($1::double precision / 1000.0) "
      "AND id::text NOT IN (SELECT jsonb_array_elements_text($3::jsonb)) "
      "ORDER BY closes_at, id LIMIT $2",
      static_cast<long long>(now), limit, dump(owed));
  std::vector<UserId> accounts;
  for (const auto& row : rows) accounts.push_back(UserId{row[0].template as<std::string>()});
  return accounts;
}

bool PgAuthRepository::eraseAccount(const UserId& userId, UnixMs now) {
  OwingNothing erasedHere;
  return endFinalClose(userId, now, erasedHere) == AccountEnd::erased;
}

AuthRepository::AccountEnd PgAuthRepository::endAccount(const UserId& userId, UnixMs now) {
  return endFinalClose(userId, now, *owing_);
}

AuthRepository::AccountEnd PgAuthRepository::endFinalClose(const UserId& userId, UnixMs now, ServiceOwing& owing) {
  std::vector<std::vector<std::string>> erasedKeys(productErasures_.size());
  {
    PgLease conn{*pool_};
    pqxx::work txn{*conn};
    // A push holds its replica's row from its first statement, and shares the account's row again when it sets last_n,
    // so the account's replicas are held before its row is.
    txn.exec_params("SELECT 1 FROM sync_replicas WHERE account = $1::uuid ORDER BY replica COLLATE \"C\" FOR UPDATE", userId.str());

    // The lock re-reads the row once it is held, so a revive that committed first leaves nothing to erase. Held, it keeps
    // every scope, replica and request of the account from being inserted: their foreign keys share it.
    const pqxx::result locked = txn.exec_params(
        "SELECT email::text FROM users WHERE id = $1::uuid AND deleted_at IS NOT NULL "
        "AND closes_at <= to_timestamp($2::double precision / 1000.0) FOR UPDATE",
        userId.str(), static_cast<long long>(now));
    if (locked.empty()) return AccountEnd::notFinal;
    const std::string email = locked[0][0].as<std::string>();

    switch (owing.accountEnded(txn, userId)) {
      case ServiceOwing::Erasure::owed:
        txn.commit();
        return AccountEnd::owed;
      case ServiceOwing::Erasure::now:
        break;
    }

    // Every scope the erasure ends is locked before any of it goes, in a death's order: its product scopes and then its
    // trees in one ascending pass, then every overlay it ends, whoever's, in another. The second pass reads once the trees
    // are held, and an overlay's write holds its tree, so it finds every overlay of them and none is made after.
    const std::string ownTrees = "SELECT key FROM sync_scopes WHERE owner = $1::uuid AND kind = 'tree'";
    const std::string ended = "SELECT key FROM sync_scopes WHERE owner = $1::uuid OR governed_by IN (" + ownTrees + ")";
    txn.exec_params("SELECT key FROM sync_scopes WHERE owner = $1::uuid AND kind <> 'overlay' ORDER BY key COLLATE \"C\" FOR UPDATE",
                    userId.str());
    txn.exec_params("SELECT key FROM sync_scopes WHERE kind = 'overlay' AND key IN (" + ended + ") ORDER BY key COLLATE \"C\" FOR UPDATE",
                    userId.str());

    for (std::size_t product = 0; product < productErasures_.size(); ++product)
      for (const std::string& statement : productErasures_[product].statements) {
        const pqxx::result erased = txn.exec_params(statement, userId.str());
        if (erased.columns() == 0) continue;
        for (const auto& row : erased) erasedKeys[product].push_back(row[0].template as<std::string>());
      }
    // The engine's rows reference the account without a cascade; spent records hang off their scopes, and a scope's own
    // rows cascade with it.
    txn.exec_params("DELETE FROM sync_spent WHERE scope_key IN (" + ended + ")", userId.str());
    txn.exec_params("DELETE FROM sync_scopes WHERE key IN (" + ended + ")", userId.str());
    txn.exec_params("DELETE FROM sync_replicas WHERE account = $1::uuid", userId.str());
    txn.exec_params("DELETE FROM sync_requests WHERE account = $1::uuid", userId.str());
    txn.exec_params("DELETE FROM org_members WHERE user_id = $1::uuid", userId.str());
    // What the person did and said, and the errors they met. Feedback left signed out is theirs by the
    // address typed into it; an open account's own feedback stays, whatever address it typed.
    txn.exec_params("DELETE FROM events WHERE user_id = $1::uuid", userId.str());
    txn.exec_params("DELETE FROM feedback WHERE user_id = $1::uuid OR (user_id IS NULL AND lower(email) = lower($2))",
                    userId.str(), email);
    txn.exec_params("DELETE FROM server_errors WHERE actor = $1::uuid", userId.str());
    // Everything else references the row and cascades with it: sessions, doors, keys, grants, reminders, journal, gym.
    txn.exec_params("DELETE FROM users WHERE id = $1::uuid", userId.str());
    txn.commit();
  }
  for (std::size_t product = 0; product < productErasures_.size(); ++product)
    if (productErasures_[product].committed) productErasures_[product].committed(erasedKeys[product]);
  return AccountEnd::erased;
}

void PgAuthRepository::accountErased(const UserId& account, UnixMs now) { eraseAccount(account, now); }

void PgAuthRepository::credentialRevoked(const std::string& id) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  txn.exec_params("DELETE FROM sessions WHERE id = $1::uuid AND revoked_ms IS NOT NULL", id);
  keys_->dropRevoked(txn, id);
  oauth_->dropRevoked(txn, id);
  txn.commit();
}

std::optional<UserId> PgAuthRepository::findIdentity(Provider provider, const std::string& subject) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "SELECT user_id::text FROM user_identities WHERE provider = $1 AND subject = $2",
      toString(provider), subject);
  if (rows.empty()) return std::nullopt;
  return UserId{rows[0][0].as<std::string>()};
}

void PgAuthRepository::bindIdentity(Provider provider, const std::string& subject, const UserId& userId,
                                    const std::string& emailAtLink) {
  // DO UPDATE, not DO NOTHING: re-binding is the door following its account rather than overwriting one.
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  txn.exec_params(
      "INSERT INTO user_identities (provider, subject, user_id, email_at_link) "
      "VALUES ($1, $2, $3::uuid, $4) "
      "ON CONFLICT (provider, subject) DO UPDATE SET user_id = excluded.user_id, "
      "email_at_link = excluded.email_at_link",
      toString(provider), subject, userId.str(), emailAtLink);
  txn.commit();
}

bool PgAuthRepository::tryBindIdentity(const ProviderIdentity& identity, const UserId& userId) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const auto rows = txn.exec_params(kBindAppleDoor, identity.subject, userId.str(), identity.email.value,
      trustOf(identity) == AddressTrust::appOnly, sealKeyOf(identity.appleRefreshToken),
      sealedBoxOf(identity.appleRefreshToken));
  txn.commit();
  return !rows.empty();
}

std::variant<std::optional<User>, AuthRepository::ErasureOwed> PgAuthRepository::signInApple(
    const ProviderIdentity& identity, const UserId& userId, const std::string& sessionDigest, UnixMs expiresAt,
    const std::string& userAgent, UnixMs now) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  if (txn.exec_params("SELECT id FROM users WHERE id=$1::uuid FOR UPDATE", userId.str()).empty()) return std::nullopt;
  if (owing_->erasureOwed(txn, userId)) return ErasureOwed{};

  const auto bound = txn.exec_params(kBindAppleDoor, identity.subject, userId.str(), identity.email.value,
      trustOf(identity) == AddressTrust::appOnly, sealKeyOf(identity.appleRefreshToken),
      sealedBoxOf(identity.appleRefreshToken));
  if (bound.empty()) return std::nullopt;
  const auto users = txn.exec_params("UPDATE users SET deleted_at=NULL, closes_at=NULL WHERE id=$1::uuid RETURNING " + std::string(kUserColumns), userId.str());
  txn.exec_params(kInsertSession, sessionDigest, userId.str(), static_cast<long long>(expiresAt), userAgent,
      static_cast<long long>(now));
  txn.commit();
  return userFrom(users[0]);
}

std::vector<SignInMethod> PgAuthRepository::signInMethods(const UserId& userId) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const auto rows = txn.exec_params(
      "SELECT provider,email_at_link,relay FROM user_identities WHERE user_id=$1::uuid ORDER BY provider,created_at,subject",
      userId.str());
  std::vector<SignInMethod> methods;
  for (const auto& row : rows) {
    const Email email{row["email_at_link"].as<std::string>()};
    methods.push_back({*parseProvider(row["provider"].as<std::string>()), email.value,
                       row["relay"].as<bool>() || isPrivateRelay(email)});
  }
  return methods;
}

bool PgAuthRepository::unbindIdentity(Provider provider, const UserId& userId) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const auto rows = txn.exec_params("DELETE FROM user_identities WHERE provider=$1 AND user_id=$2::uuid",
                                    toString(provider), userId.str());
  txn.commit();
  return rows.affected_rows() != 0;
}

template <typename Outcome, typename Drop>
Outcome PgAuthRepository::fenced(const UserId& dropped, UnixMs now, const Drop& drop) {
  const ServiceOwing::HeldReleases held = owing_->fencesAsked(dropped, now);

  std::optional<Outcome> outcome;
  try {
    outcome = drop(held);
  } catch (...) {
    // A throw, a fence that gave no answer among them, keeps the account and whatever fences it raised.
    owing_->accountKept(dropped, held);
    throw;
  }

  const auto releaseAtOnce = [&] { owing_->accountKept(dropped, held); };
  std::visit(overloaded{
                 // The drop's commit owed the account's erasure in place of its releases.
                 [](const Folded&) {},
                 // Every other end keeps the account: the releases come due at once rather than after their hold.
                 [&](const FoldRefused&) { releaseAtOnce(); },
                 [&](const FoldedAccountGone&) { releaseAtOnce(); },
                 [&](const FoldLinkSpent&) { releaseAtOnce(); },
                 [&](const ReleaseMoved&) { releaseAtOnce(); },
             },
             *outcome);
  return *outcome;
}

AuthRepository::TakeOverOutcome PgAuthRepository::takeOverIdentity(const ProviderIdentity& identity, const UserId& from,
                                                                   const UserId& to, UnixMs now) {
  if (!footprint_ || from == to) return FoldRefused{};

  return fenced<TakeOverOutcome>(from, now, [&](const ServiceOwing::HeldReleases& held) -> TakeOverOutcome {
    PgLease conn{*pool_};
    pqxx::work txn{*conn};
    if (lockFold(txn, from, to)) return FoldRefused{};
    if (const std::optional<ReleaseMoved> releaseMoved = owing_->releaseMoved(txn, from, held)) return *releaseMoved;
    const LockedFootprint footprint = footprint_->lockAndCheck(txn, from, held);
    if (std::holds_alternative<AccountHolds>(footprint)) return FoldRefused{};
    if (const auto* superseded = std::get_if<FenceSuperseded>(&footprint))
      return owing_->fenceSuperseded(txn, from, held, superseded->service);

    const auto moved = txn.exec_params(
        "UPDATE user_identities SET user_id=$3::uuid, seal_key=coalesce($4,seal_key), "
        "refresh_token_sealed=coalesce($5,refresh_token_sealed) "
        "WHERE provider='apple' AND subject=$1 AND user_id=$2::uuid RETURNING user_id",
        identity.subject, from.str(), to.str(), sealKeyOf(identity.appleRefreshToken),
        sealedBoxOf(identity.appleRefreshToken));
    if (moved.empty()) return FoldRefused{};
    RevokedCredentials revoked = revokeCredentials(txn, from);
    if (const std::optional<ReleaseMoved> releaseMoved = owing_->accountDropped(txn, from, held)) return *releaseMoved;
    txn.exec_params("DELETE FROM users WHERE id=$1::uuid", from.str());
    txn.commit();
    return Folded{std::move(revoked.sessions)};
  });
}

AuthRepository::FoldOutcome PgAuthRepository::foldAccount(const UserId& from, const UserId& to,
                                                          const std::string& linkDigest, UnixMs now) {
  if (!footprint_ || from == to) return FoldRefused{};

  return fenced<FoldOutcome>(from, now, [&](const ServiceOwing::HeldReleases& held) -> FoldOutcome {
    PgLease conn{*pool_};
    pqxx::work txn{*conn};
    // The link first, as every spend of a link is taken before the accounts it reaches.
    const pqxx::result spent = txn.exec_params(
        "UPDATE magic_links SET consumed_ms = $2 WHERE token_hash = $1 AND consumed_ms IS NULL", linkDigest,
        static_cast<long long>(now));
    if (spent.affected_rows() == 0) return FoldLinkSpent{};

    const std::optional<UserId> gone = lockFold(txn, from, to);
    if (gone == from) return FoldedAccountGone{};
    if (gone) throw std::runtime_error("the account a link folds into is gone: " + gone->str());
    // A link whose releases moved before it held the rows ends here, asking no service.
    if (const std::optional<ReleaseMoved> releaseMoved = owing_->releaseMoved(txn, from, held)) return *releaseMoved;
    const LockedFootprint footprint = footprint_->lockAndCheck(txn, from, held);
    if (std::holds_alternative<AccountHolds>(footprint)) return FoldRefused{};
    if (const auto* superseded = std::get_if<FenceSuperseded>(&footprint))
      return owing_->fenceSuperseded(txn, from, held, superseded->service);

    // The destination may already hold a door for the same provider; the (provider, subject) pair is the key and only
    // the folded account's own doors move, so a collision is impossible.
    txn.exec_params("UPDATE user_identities SET user_id = $2::uuid WHERE user_id = $1::uuid", from.str(), to.str());
    RevokedCredentials revoked = revokeCredentials(txn, from);
    if (const std::optional<ReleaseMoved> releaseMoved = owing_->accountDropped(txn, from, held)) return *releaseMoved;
    txn.exec_params("DELETE FROM users WHERE id = $1::uuid", from.str());
    txn.commit();
    return Folded{std::move(revoked.sessions)};
  });
}

std::optional<UserId> PgAuthRepository::lockFold(pqxx::work& txn, const UserId& from, const UserId& to) {
  // Both accounts, in id order as every lock of two accounts is taken: the folded one against any change, the surviving
  // one only against a change of its own row, so its sign-ins and writes go on while the fold asks the footprint.
  std::vector<std::pair<UserId, std::string>> locks{{from, "FOR UPDATE"}, {to, "FOR NO KEY UPDATE"}};
  if (to.str() < from.str()) std::swap(locks[0], locks[1]);

  for (const auto& [account, mode] : locks)
    if (txn.exec_params("SELECT 1 FROM users WHERE id = $1::uuid " + mode, account.str()).empty()) return account;
  return std::nullopt;
}

void PgAuthRepository::insertAppleTicket(const std::string& digest, const StoredAppleTicket& ticket) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  txn.exec_params("INSERT INTO apple_tickets(token_hash,subject,email,relay,name,expires_ms,seal_key,refresh_token_sealed) "
      "VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
      digest, ticket.identity.subject, ticket.identity.email.value, ticket.identity.relayEmail,
      ticket.identity.name, static_cast<long long>(ticket.expiresAt), sealKeyOf(ticket.identity.appleRefreshToken),
      sealedBoxOf(ticket.identity.appleRefreshToken));
  txn.commit();
}

std::optional<StoredAppleTicket> PgAuthRepository::findAppleTicket(const std::string& digest, UnixMs now) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const auto rows = txn.exec_params(
      "SELECT subject,email,relay,name,expires_ms,seal_key,refresh_token_sealed FROM apple_tickets "
      "WHERE token_hash=$1 AND consumed_ms IS NULL AND expires_ms>$2",
      digest, static_cast<long long>(now));
  if (rows.empty()) return std::nullopt;
  const auto& row = rows[0];
  return StoredAppleTicket{{Provider::apple, row["subject"].as<std::string>(), Email{row["email"].as<std::string>()},
      row["name"].as<std::string>(), true, row["relay"].as<bool>(), sealedTokenFrom(row)},
      static_cast<UnixMs>(row["expires_ms"].as<long long>())};
}

void PgAuthRepository::spendAppleTicketsOnDoor(const std::string& subject, UnixMs now) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  txn.exec(kLockSubjectTickets, pqxx::params{subject});
  const pqxx::result newest = txn.exec(
      "SELECT seal_key,refresh_token_sealed FROM apple_tickets WHERE subject=$1 AND consumed_ms IS NULL AND expires_ms>$2 "
      "AND refresh_token_sealed IS NOT NULL ORDER BY expires_ms DESC LIMIT 1",
      pqxx::params{subject, static_cast<long long>(now)});
  if (!newest.empty())
    txn.exec("UPDATE user_identities SET seal_key=$2,refresh_token_sealed=$3 "
             "WHERE provider='apple' AND subject=$1 AND refresh_token_sealed IS NULL",
             pqxx::params{subject, newest[0]["seal_key"].as<std::string>(),
                          newest[0]["refresh_token_sealed"].as<std::string>()});
  txn.exec(kSpendSubjectTickets, pqxx::params{subject, static_cast<long long>(now)});
  txn.commit();
}

AppleTicketResult PgAuthRepository::redeemAppleTicket(const std::string& digest, UnixMs now,
    const std::optional<UserId>& target, const std::string& name, const std::string& sessionDigest,
    UnixMs expiresAt, const std::string& userAgent, const std::string& codeLinkDigest) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const auto subjects = txn.exec_params("SELECT subject FROM apple_tickets WHERE token_hash=$1", digest);
  if (subjects.empty()) return {AppleTicketOutcome::expired, std::nullopt};
  txn.exec_params(kLockSubjectTickets, subjects[0][0].as<std::string>());
  const auto tickets = txn.exec_params(
      "SELECT subject,email,relay,seal_key,refresh_token_sealed FROM apple_tickets "
      "WHERE token_hash=$1 AND consumed_ms IS NULL AND expires_ms>$2 FOR UPDATE",
      digest, static_cast<long long>(now));
  if (tickets.empty()) return {AppleTicketOutcome::expired, std::nullopt};
  const auto& ticket = tickets[0];
  const bool linking = !codeLinkDigest.empty();
  std::string forkSource;
  if (linking) {
    const auto code = txn.exec_params(
        "UPDATE magic_links SET consumed_ms=$2 WHERE token_hash=$1 AND consumed_ms IS NULL "
        "AND expires_ms>$2 AND attempts<$3 RETURNING coalesce(fork_source, '') AS fork_source",
        codeLinkDigest, static_cast<long long>(now), AuthPolicy::maxCodeAttempts);
    if (code.empty()) return {AppleTicketOutcome::codeRefused, std::nullopt};
    forkSource = code[0]["fork_source"].as<std::string>();
    if (!target) {
      txn.commit();
      return {AppleTicketOutcome::noAccount, std::nullopt};
    }
  }
  bool created = false;
  std::string account;
  if (target) {
    account = target->str();
    const auto users = txn.exec_params("SELECT id FROM users WHERE id=$1::uuid FOR UPDATE", account);
    if (users.empty()) {
      if (linking) txn.commit();
      return {AppleTicketOutcome::noAccount, std::nullopt};
    }
    if (owing_->erasureOwed(txn, *target)) return {AppleTicketOutcome::erasureOwed, std::nullopt};
  } else {
    const auto added = txn.exec_params(
        "INSERT INTO users(id,email,name) VALUES(gen_random_uuid(),$1,$2) ON CONFLICT(email) DO NOTHING RETURNING id::text",
        ticket["email"].as<std::string>(), name);
    if (added.empty()) {
      txn.exec_params("UPDATE apple_tickets SET consumed_ms=$2,seal_key=NULL,refresh_token_sealed=NULL WHERE token_hash=$1", digest, static_cast<long long>(now));
      txn.commit();
      return {AppleTicketOutcome::expired, std::nullopt};
    }
    created = true;
    account = added[0][0].as<std::string>();
    owing_->accountNamed(txn, UserId{account}, name);
  }
  const std::optional<SealedSecret> token = sealedTokenFrom(ticket);
  const auto bound = txn.exec_params(kBindAppleDoor, ticket["subject"].as<std::string>(), account,
      ticket["email"].as<std::string>(), ticket["relay"].as<bool>(), sealKeyOf(token), sealedBoxOf(token));
  if (bound.empty()) {
    if (linking) txn.commit();
    return {AppleTicketOutcome::identityTaken, std::nullopt};
  }
  const auto users = txn.exec_params("UPDATE users SET deleted_at=NULL, closes_at=NULL WHERE id=$1::uuid RETURNING " + std::string(kUserColumns), account);
  if (users.empty()) return {AppleTicketOutcome::noAccount, std::nullopt};
  txn.exec_params(kInsertSession, sessionDigest, account, static_cast<long long>(expiresAt), userAgent,
      static_cast<long long>(now));
  if (!forkSource.empty()) owing_->forkFollowed(txn, UserId{account}, forkSource, now);
  if (created)
    txn.exec_params(kSpendSubjectTickets, ticket["subject"].as<std::string>(), static_cast<long long>(now));
  else
    txn.exec_params("UPDATE apple_tickets SET consumed_ms=$2,seal_key=NULL,refresh_token_sealed=NULL WHERE token_hash=$1", digest, static_cast<long long>(now));
  txn.commit();
  return {AppleTicketOutcome::completed, userFrom(users[0]), created};
}

void PgAuthRepository::insertLink(const std::string& digest, const std::string& codeDigest,
                                  const Email& email, UnixMs createdAt, UnixMs expiresAt,
                                  const std::string& forkSource) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  txn.exec_params(
      "INSERT INTO magic_links (token_hash, code_hash, email, created_ms, expires_ms, fork_source) "
      "VALUES ($1, nullif($2, ''), $3, $4, $5, nullif($6, ''))",
      digest, codeDigest, email.value, static_cast<long long>(createdAt),
      static_cast<long long>(expiresAt), forkSource);
  txn.commit();
}

int PgAuthRepository::countRecentLinks(const Email& email, UnixMs since) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "SELECT count(*) FROM magic_links "
      "WHERE email = $1 AND consumed_ms IS NULL AND created_ms >= $2",
      email.value, static_cast<long long>(since));
  return rows[0][0].as<int>();
}

std::optional<StoredLink> PgAuthRepository::findLink(const std::string& digest) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "SELECT email::text, consumed_ms, expires_ms, coalesce(fork_source, '') AS fork_source "
      "FROM magic_links WHERE token_hash = $1", digest);
  if (rows.empty()) return std::nullopt;

  const auto& row = rows[0];
  return StoredLink{Email{row["email"].as<std::string>()}, !row["consumed_ms"].is_null(),
                    static_cast<UnixMs>(row["expires_ms"].as<long long>()),
                    row["fork_source"].as<std::string>()};
}

std::optional<StoredSignInCode> PgAuthRepository::findLiveCode(const Email& email, UnixMs now,
                                                               int maxAttempts) {
  // Newest live row wins — a resend supersedes the code before it.
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "SELECT token_hash, code_hash, coalesce(fork_source, '') AS fork_source "
      "FROM magic_links "
      "WHERE email = $1 AND code_hash IS NOT NULL AND consumed_ms IS NULL "
      "AND expires_ms > $2 AND attempts < $3 "
      "ORDER BY created_ms DESC LIMIT 1",
      email.value, static_cast<long long>(now), maxAttempts);
  if (rows.empty()) return std::nullopt;

  const auto& row = rows[0];
  return StoredSignInCode{row["token_hash"].as<std::string>(), row["code_hash"].as<std::string>(),
                          row["fork_source"].as<std::string>()};
}

int PgAuthRepository::spendCodeAttempt(const std::string& digest, int maxAttempts) {
  // One statement, gated in the WHERE: racing wrong guesses each pay for themselves, and the count
  // can only climb to the cap, never past it.
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "UPDATE magic_links SET attempts = attempts + 1 "
      "WHERE token_hash = $1 AND consumed_ms IS NULL AND attempts < $2 RETURNING attempts",
      digest, maxAttempts);
  txn.commit();
  if (rows.empty()) return 0;  // spent or guessed out by a concurrent verify — dead either way
  return rows[0][0].as<int>();
}

bool PgAuthRepository::consumeLink(const std::string& digest, UnixMs at) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result result = txn.exec_params(
      "UPDATE magic_links SET consumed_ms = $2 WHERE token_hash = $1 AND consumed_ms IS NULL",
      digest, static_cast<long long>(at));
  txn.commit();
  return result.affected_rows() == 1;  // only the winner of a concurrent race flips the row
}

void PgAuthRepository::insertSession(const std::string& digest, const UserId& user, UnixMs expiresAt,
                                    const std::string& userAgent, UnixMs seenAt) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  txn.exec_params(kInsertSession, digest, user.str(), static_cast<long long>(expiresAt), userAgent,
      static_cast<long long>(seenAt));
  txn.commit();
}

void PgAuthRepository::insertForkedSession(const std::string& digest, const UserId& user, UnixMs expiresAt,
                                          const std::string& userAgent, UnixMs seenAt, const std::string& forkSource) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  txn.exec_params(kInsertSession, digest, user.str(), static_cast<long long>(expiresAt), userAgent,
      static_cast<long long>(seenAt));
  owing_->forkFollowed(txn, user, forkSource, seenAt);
  txn.commit();
}

std::optional<StoredSession> PgAuthRepository::findSession(const std::string& digest) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "SELECT id::text, user_id::text, expires_ms, sync_replica, roadmap_replica, journal_replica FROM sessions "
      "WHERE token_hash = $1 AND revoked_ms IS NULL",
      digest);
  if (rows.empty()) return std::nullopt;

  const auto& row = rows[0];
  const auto replica = [&row](const char* column) {
    return row[column].is_null() ? std::nullopt : std::optional(row[column].as<std::string>());
  };
  return StoredSession{row["id"].as<std::string>(),
                       UserId{row["user_id"].as<std::string>()},
                       static_cast<UnixMs>(row["expires_ms"].as<long long>()),
                       replica("sync_replica"),
                       replica("roadmap_replica"),
                       replica("journal_replica")};
}

bool PgAuthRepository::refreshSession(const std::string& digest, UnixMs expiresAt, UnixMs seenAt,
                                     const std::string& userAgent) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const pqxx::result updated = txn.exec_params(
      "UPDATE sessions SET expires_ms = $2, last_seen_ms = $3, user_agent = coalesce(nullif($4, ''), user_agent) "
      "WHERE token_hash = $1 AND revoked_ms IS NULL AND expires_ms > $3",
      digest, static_cast<long long>(expiresAt), static_cast<long long>(seenAt), userAgent);
  txn.commit();
  return updated.affected_rows() != 0;
}

void PgAuthRepository::deleteSession(const std::string& digest) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const pqxx::result sessions = txn.exec_params(
      "SELECT id::text, token_hash FROM sessions WHERE token_hash = $1 AND revoked_ms IS NULL FOR UPDATE", digest);
  endSessions(txn, sessions);
  txn.commit();
}

SessionReplicas::Recorded PgAuthRepository::recordSyncReplica(const std::string& sessionDigest, const UserId& account,
                                                              const std::string& replica) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const pqxx::result held = txn.exec_params(
      "SELECT sync_replica FROM sessions WHERE token_hash = $1 AND user_id = $2::uuid AND revoked_ms IS NULL FOR UPDATE",
      sessionDigest, account.str());
  if (held.empty()) return Recorded::absent;
  // A session already holding the replica is left untouched, so a push of the same replica writes no row.
  if (!held[0]["sync_replica"].is_null() && held[0]["sync_replica"].as<std::string>() == replica) return Recorded::unchanged;
  txn.exec_params("UPDATE sessions SET sync_replica = $2 WHERE token_hash = $1", sessionDigest, replica);
  txn.commit();
  return Recorded::changed;
}

bool PgAuthRepository::recordServiceReplica(ProductService service, const std::string& sessionId,
                                            const std::string& replica, UnixMs now) {
  // A session's id is a uuid, so text that is none names no session, and never reaches the cast.
  if (!isUuid(sessionId)) return false;
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const pqxx::result recorded = txn.exec_params(
      "UPDATE sessions SET " + replicaColumn(service) +
          " = $2 WHERE id = $1::uuid AND expires_ms > $3 AND revoked_ms IS NULL",
      sessionId, replica, static_cast<long long>(now));
  txn.commit();
  return recorded.affected_rows() != 0;
}

std::vector<SessionRow> PgAuthRepository::listSessions(const UserId& userId) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "SELECT id::text, token_hash, user_agent, last_seen_ms, "
      "(extract(epoch from created_at) * 1000)::bigint AS created_ms "
      "FROM sessions WHERE user_id = $1::uuid AND revoked_ms IS NULL "
      "ORDER BY greatest(last_seen_ms, (extract(epoch from created_at) * 1000)::bigint) DESC",
      userId.str());

  std::vector<SessionRow> sessions;
  sessions.reserve(rows.size());
  for (const auto& row : rows)
    sessions.push_back(SessionRow{row["id"].as<std::string>(), row["token_hash"].as<std::string>(),
                                  row["user_agent"].as<std::string>(),
                                  static_cast<UnixMs>(row["last_seen_ms"].as<long long>()),
                                  static_cast<UnixMs>(row["created_ms"].as<long long>())});
  return sessions;
}

std::optional<std::string> PgAuthRepository::revokeSession(const UserId& userId,
                                                           const std::string& sessionId) {
  // Compare id::text (not $1::uuid) so a malformed path id matches nothing instead of raising.
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const pqxx::result sessions = txn.exec_params(
      "SELECT id::text, token_hash FROM sessions WHERE id::text = $1 AND user_id = $2::uuid AND revoked_ms IS NULL "
      "FOR UPDATE",
      sessionId, userId.str());
  const std::vector<std::string> digests = endSessions(txn, sessions);
  txn.commit();
  if (digests.empty()) return std::nullopt;
  return digests[0];
}

std::vector<std::string> PgAuthRepository::revokeSessionsExcept(const UserId& userId, const std::string& keepDigest) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const pqxx::result sessions = txn.exec_params(
      "SELECT id::text, token_hash FROM sessions WHERE user_id = $1::uuid AND token_hash <> $2 AND revoked_ms IS NULL "
      "ORDER BY id FOR UPDATE",
      userId.str(), keepDigest);
  std::vector<std::string> digests = endSessions(txn, sessions);
  txn.commit();
  return digests;
}

std::vector<std::string> PgAuthRepository::revokeAllSessions(const UserId& userId) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const pqxx::result sessions = txn.exec_params(
      "SELECT id::text, token_hash FROM sessions WHERE user_id = $1::uuid AND revoked_ms IS NULL ORDER BY id FOR UPDATE",
      userId.str());
  std::vector<std::string> digests = endSessions(txn, sessions);
  txn.commit();
  return digests;
}

}
