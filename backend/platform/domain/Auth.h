#pragma once

#include "platform/domain/Ids.h"

#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace wm {

// Wall-clock milliseconds since the Unix epoch, matching Clock::nowMs().
using UnixMs = std::uint64_t;

// Syntactically valid and normalized: trimmed, lowercased. parseEmail is the only constructor.
struct Email {
  std::string value;
  bool operator==(const Email&) const = default;
};
std::optional<Email> parseEmail(const std::string& raw);

// `deletedAt` is the close stamp and `closesAt` the instant that close turns final; a sign-in before
// it clears both, and from it on the account is erased, row and all. A close older than `closesAt`
// itself may carry none until a deploy gives it one, and is never final meanwhile.
struct User {
  UserId id;
  Email email;
  std::string name;
  std::optional<UnixMs> deletedAt;
  std::optional<UnixMs> closesAt;
};
std::string nameFromEmail(const Email& email);

// The name strangers may see; empty when the stored name is only derived from the address.
std::string sharableName(const User& user);

// A trimmed, non-empty display name within the length cap; nullopt when blank or too long.
std::optional<std::string> parseName(const std::string& raw);

struct AuthPolicy {
  static constexpr UnixMs appleTicketLifetimeMs = 15ull * 60 * 1000;
  static constexpr UnixMs linkLifetimeMs = 15ull * 60 * 1000;
  static constexpr UnixMs sessionLifetimeMs = 90ull * 24 * 60 * 60 * 1000;
  static constexpr UnixMs rateWindowMs = 10ull * 60 * 1000;
  static constexpr int maxLinksPerWindow = 9;
  // The typed code shares the link row's lifetime and single use; maxCodeAttempts is its defense,
  // not the digest at rest.
  static constexpr int codeLength = 6;
  static constexpr int maxCodeAttempts = 5;
  static constexpr std::size_t nameMaxBytes = 80;
  static constexpr UnixMs closeGraceMs = 30ull * 24 * 60 * 60 * 1000;
  static constexpr UnixMs closeRequestWindowMs = 5ull * 60 * 1000;
  static constexpr UnixMs closeReceiptLifetimeMs = 35ull * 24 * 60 * 60 * 1000;
};

// The one account a store's reviewer signs in to (AUTH.md, The reviewer's account): every code asked for at `email` is
// `code`, and no mail is sent there. All else about a code stands: its lifetime, its single use, its attempts, its budget.
struct ReviewerSignIn {
  Email email;
  std::string code;

  // nullopt for an unfinished address, or a code that is not codeLength digits.
  static std::optional<ReviewerSignIn> parse(const std::string& email, const std::string& code);
};

struct AccountClosure {
  std::string operationId;
  std::string proofDigest;
  UnixMs requestedAt;

  bool freshAt(UnixMs now) const {
    return requestedAt <= now ? now - requestedAt < AuthPolicy::closeRequestWindowMs
                              : requestedAt - now < AuthPolicy::closeRequestWindowMs;
  }
};

enum class ClosureOutcome { closed, unauthorized, unavailable, clockAhead };
struct ClosureReceipt {
  ClosureOutcome outcome = ClosureOutcome::unavailable;
  UnixMs closesAt = 0;
  UnixMs expiresAt = 0;
  bool operator==(const ClosureReceipt&) const = default;
};

inline bool withinRateLimit(int recentLinks) { return recentLinks < AuthPolicy::maxLinksPerWindow; }

inline bool nameWithinLimit(const std::string& trimmed) {
  return !trimmed.empty() && trimmed.size() <= AuthPolicy::nameMaxBytes;
}

inline UnixMs appleTicketExpiry(UnixMs now) { return now + AuthPolicy::appleTicketLifetimeMs; }
inline UnixMs linkExpiry(UnixMs now) { return now + AuthPolicy::linkLifetimeMs; }
inline UnixMs sessionExpiry(UnixMs now) { return now + AuthPolicy::sessionLifetimeMs; }
inline bool sessionExpired(UnixMs expiresAt, UnixMs now) { return now >= expiresAt; }

// The instant a close made at `deletedAt` becomes final.
inline UnixMs closesAt(UnixMs deletedAt) { return deletedAt + AuthPolicy::closeGraceMs; }

// A final close revives no more: the account is erased, and the next sign-in starts a new one.
inline bool closeIsFinal(const User& user, UnixMs now) {
  return user.deletedAt && user.closesAt && now >= *user.closesAt;
}

// A last_seen of 0 means unset; the creation stamp stands in for it.
inline UnixMs effectiveLastSeen(UnixMs lastSeenMs, UnixMs createdMs) {
  return lastSeenMs == 0 ? createdMs : lastSeenMs;
}

enum class LinkVerdict { valid, expired, alreadyUsed, unknown };
LinkVerdict verifyLink(bool found, bool consumed, UnixMs expiresAt, UnixMs now);

// Only wrongCode spends an attempt. At the edge every non-valid verdict must collapse to one
// identical refusal, so nothing leaks about which addresses hold pending codes.
enum class CodeVerdict { valid, wrongCode, noLiveCode };
CodeVerdict verifyCode(bool foundLive, bool matches);

// The stored spelling is the `provider` column's check constraint.
enum class Provider { google, apple };
std::string toString(Provider provider);
std::optional<Provider> parseProvider(std::string_view raw);

// A secret kept at rest under the server's seal key (adapters/crypto/SecretSeal): `key` names the key it was sealed
// under, `box` holds the nonce, the ciphertext and the tag as unpadded base64url. Only the seal opens it.
struct SealedSecret {
  std::string key;
  std::string box;
  bool operator==(const SealedSecret&) const = default;
};

// `subject` is the provider-issued stable key for this app: it never renders, and it is the only
// field that may resolve an account on its own. `name` only seeds a new account, never overwrites
// one. `appleRefreshToken` is the refresh token Apple granted for this subject, sealed, kept beside its door so the
// person's authorization can be revoked when the door goes; none when no authorization code came or none is kept.
struct ProviderIdentity {
  Provider provider = Provider::google;
  std::string subject;
  Email email;
  std::string name;
  bool emailVerified = false;
  bool relayEmail = false;  // the provider said so itself (Apple's is_private_email)
  std::optional<SealedSecret> appleRefreshToken;
};

// Apple's Hide My Email: tested on the published suffix, behind the provider's own claim.
bool isPrivateRelay(const Email& email);

// How far a provider's address can be trusted to name the human:
//   crossDoor — verified and real; resolves an account made through any other door
//   appOnly   — a relay: re-finds the same person here only
//   unusable  — unverified or unparseable; must not touch an account at all
enum class AddressTrust { crossDoor, appOnly, unusable };
AddressTrust trustOf(const ProviderIdentity& identity);

// engine.md §9.1 Session cookie scopes: every scope the deployment has set the session cookie in, the live one first.
// A scope is a Domain, or "" for host-only, which is always one of them.
class SessionCookieScopes {
public:
  // `domain` is the live scope ("" keeps the cookie host-only) and `retiredDomains`, comma-separated, the Domains the
  // deployment set it in before, each read with space and tab trimmed around it; an empty entry names none. A scope
  // named twice, in another case or with a leading dot, is one scope. Throws std::invalid_argument naming the first
  // Domain refusalOf refuses: the server does not start with it.
  SessionCookieScopes(std::string_view domain, std::string_view retiredDomains);

  const std::string& live() const { return scopes_.front(); }
  std::span<const std::string> others() const { return std::span(scopes_).subspan(1); }
  const std::vector<std::string>& all() const { return scopes_; }

  // Why `domain`, with space and tab trimmed around it, is no scope the session cookie may be set in; nullopt when it
  // is one: empty (host-only), or a host name of letters, digits, `-` and `.` with at most one leading dot and no empty
  // label that is not an IP address (an IPv6 literal, or a name whose last label is a decimal or `0x` number), a
  // single label, or a name whose last label is `localhost`. Those have no registrable domain to scope a cookie to.
  static std::optional<std::string> refusalOf(std::string_view domain);

private:
  std::vector<std::string> scopes_;
};

}
