#pragma once

#include "platform/domain/Auth.h"
#include "platform/ports/AccountFootprint.h"
#include "platform/ports/AuthRepository.h"
#include "platform/ports/Clock.h"
#include "platform/ports/EmailSender.h"
#include "platform/ports/SessionRevocations.h"
#include "platform/ports/SignupFork.h"  // ForkDescription
#include "platform/ports/TokenGenerator.h"

#include <functional>
#include <optional>
#include <string>
#include <variant>
#include <vector>

namespace wm {

// What a request tells of the device it came from. An empty user agent leaves the stored one untouched.
struct SessionContext {
  std::string userAgent;
};

// The API shape: no digest; lastSeenMs already coalesced.
struct SessionView {
  std::string id;
  std::string userAgent;
  UnixMs lastSeenMs = 0;
  UnixMs createdMs = 0;
  bool current = false;
};

// A session live at the instant it was read, with the open account it holds.
struct LiveSession {
  std::string id;
  User user;
  UnixMs expiresAt = 0;
};

// The replicas a session last pushed for (SessionReplicas): the platform's sync, which gym's service takes over, and
// roadmap's and journal's as their services report them. Each nullopt before its first.
struct PushedReplicas {
  std::optional<std::string> sync;
  std::optional<std::string> roadmap;
  std::optional<std::string> journal;
};

// Holds no policy of its own: lifetimes, limits, the name cap and the close grace live in
// domain/Auth. Every session it revokes is told to `revocations` once its row is gone. A close is
// revived by a sign-in within its grace, without the credentials the close revoked; past it, the
// account is erased, by the sign-in that meets it first or by eraseFinalCloses.
// Where that erasure is owed to a product service, the account holds its address until every service erased it: a
// sign-in that meets it answers AccountErasing in place of its result, before it spends the credential it came with, so
// its retry signs in.
class AuthService {
public:
  AuthService(AuthRepository& repo, EmailSender& email, TokenGenerator& tokens, Clock& clock,
              AccountFootprint& footprint, SessionRevocations& revocations, std::string appBaseUrl);

  enum class RequestResult { sent, invalidEmail, rateLimited, unreachable };

  // `forkDescription` arrives already rendered. Only the send is deferred; `done` fires exactly
  // once and may fire on the sender's loop thread. An unreachable send still leaves the row
  // inserted, so both credentials stay usable. `door` == "app" mails the code, anything else the
  // link.
  void requestLink(const std::string& rawEmail, const std::string& forkSource,
                   const std::optional<ForkDescription>& forkDescription, const std::string& door,
                   std::function<void(RequestResult)> done);

  // The account is created here on first sign-in; any verdict but valid carries no session.
  struct SignedIn {
    User user;
    std::string sessionSecret;
  };
  // A sign-in met an account whose erasure is owed to a product service: refused until every service erased it, with
  // nothing it came with spent.
  struct AccountErasing {};
  // What a sign-in came to, or AccountErasing in its place.
  template <class Result>
  using UnlessErasing = std::variant<Result, AccountErasing>;

  struct Completion {
    LinkVerdict verdict;
    std::optional<SignedIn> signedIn;
    std::string forkSource;  // the pending fork the link carried; empty for a plain sign-in
  };
  // A within-grace sign-in clears the close before the session is minted; past the grace the old
  // account is erased and the sign-in starts a new one.
  UnlessErasing<Completion> completeLink(const std::string& linkSecret, const SessionContext& ctx = {});

  // Resolves the newest live code row for the address; spends an attempt on a wrong guess, burns
  // the row on a right one.
  struct CodeCompletion {
    CodeVerdict verdict;
    std::optional<SignedIn> signedIn;
    std::string forkSource;  // a pending fork rides the row whichever credential spends it
    AppleTicketOutcome appleOutcome = AppleTicketOutcome::completed;
    bool appleAttached = false;
  };
  UnlessErasing<CodeCompletion> completeCode(const std::string& rawEmail, const std::string& code,
                              const SessionContext& ctx = {},
                              const std::optional<std::string>& appleTicket = std::nullopt);

  // `privateEmail`: the address behind the identity is a provider relay.
  struct ProviderSignIn {
    SignedIn signedIn;
    bool created = false;
    bool privateEmail = false;
  };
  // Caller must have proven the identity with the provider first. The subject resolves the account
  // outright; only when no door is bound may the verified address find one. nullopt is a refused identity, never a
  // storage failure.
  UnlessErasing<std::optional<ProviderSignIn>> completeProvider(const ProviderIdentity& identity,
                                                                const SessionContext& ctx = {});

  struct AppleStart {
    std::optional<ProviderSignIn> signIn;
    std::string ticket;
    UnixMs expiresAt = 0;
  };
  UnlessErasing<AppleStart> beginApple(const ProviderIdentity& identity, const SessionContext& ctx = {});
  struct AppleCreation {
    AppleTicketOutcome outcome;
    std::optional<ProviderSignIn> signIn;
  };
  UnlessErasing<AppleCreation> createApple(const std::string& ticket, const SessionContext& ctx = {});
  std::vector<SignInMethod> signInMethods(const UserId& userId);
  bool removeApple(const UserId& userId);

  // Apple can leave another account only when its footprint is empty. `busy`: the release of that account's fence the
  // takeover owed moved before the takeover held the account's row, its fence stood or it committed, `releaseMoved`
  // naming how; the takeover rolled back, so the same sign-in may go through in a moment.
  enum class AttachOutcome { attached, alreadyMine, takenByAnother, refused, busy };
  struct AttachResult {
    AttachOutcome outcome;
    std::optional<AuthRepository::ReleaseMoved> releaseMoved;
  };
  AttachResult attachIdentity(const UserId& userId, const ProviderIdentity& identity);

  // Refused unless the caller's account holds nothing. `linked` carries a session for the surviving
  // account. `callerGone`: a concurrent link folded the caller's account first, and its session went with it. `busy`:
  // the release of the caller's fence the fold owed moved before the fold held the caller's row, its fence stood or it
  // committed, `releaseMoved` naming how; the fold rolled back and left the link unspent, though the account the link
  // names was made or revived before it, as by a refusal of the fold.
  enum class LinkOutcome { linked, sameAccount, notEmpty, badLink, erasing, callerGone, busy };
  struct LinkResult {
    LinkOutcome outcome;
    std::optional<SignedIn> signedIn;
    std::optional<AuthRepository::ReleaseMoved> releaseMoved;
  };
  LinkResult linkAccount(const UserId& caller, const std::string& linkSecret,
                         const SessionContext& ctx = {});

  // A session is keyed by its token's digest; a request's token is digested as it is read (SentCredentials).
  std::string digestOf(const std::string& sessionSecret);
  // The session `digest` keys while it is live and its account open, read with nothing written. A closed account is
  // refused even if a stale session row survives.
  std::optional<LiveSession> liveSession(const std::string& digest);
  // The account of liveSession.
  std::optional<User> holderOf(const std::string& digest);
  // Rolls the session `digest` keys forward and heals its metadata from ctx: the expiry it rolled to, or nullopt when no
  // session has that digest.
  std::optional<UnixMs> touch(const std::string& digest, const SessionContext& ctx = {});
  // liveSession, touched: what a session is once the platform has been asked as it. nullopt as well when the session is
  // gone by the time it is touched, as one signed out between the read and the write.
  std::optional<LiveSession> revalidate(const std::string& digest, const SessionContext& ctx = {});
  // The replicas the session whose token's digest is `sessionDigest` last pushed for (web-device-parity.md §7, Cleared;
  // roadmap-service.md §8.2); none when there is no such session.
  PushedReplicas replicasOf(const std::string& sessionDigest);
  // The session whose id is `sessionId` last pushed `service`'s product for `replica`, as the service reports it. False,
  // with nothing written, when no live session has that id.
  bool recordServiceReplica(ProductService service, const std::string& sessionId, const std::string& replica);
  void signOut(const std::string& sessionDigest);

  // nullopt is a blank or over-cap name; the updated user otherwise.
  std::optional<User> updateName(const UserId& userId, const std::string& rawName);

  std::vector<SessionView> listSessions(const UserId& userId, const std::string& currentDigest);

  // `revokedCurrent` tells the edge to also clear the cookie; `notFound` is a foreign or unknown id.
  enum class RevokeOutcome { revoked, revokedCurrent, notFound };
  RevokeOutcome revokeSession(const UserId& userId, const std::string& sessionId,
                              const std::string& currentDigest);

  // Every session but the caller's own current one.
  void signOutEverywhere(const UserId& userId, const std::string& currentDigest);

  // Both closes revoke every session, connected tool and API key with the close (RevokedCredentials).
  // A legacy close answers the instant the account finally closes.
  LegacyCloseResult closeAccount(const UserId& userId);
  AccountCloseResult closeAccount(const UserId& userId, const std::string& operationId,
      const std::string& proof, UnixMs requestedAt, const std::string& sessionDigest);
  ClosureReceipt closureReceipt(const UserId& userId, const std::string& operationId,
      const std::string& proof, UnixMs requestedAt);

  // Erases accounts whose close is final, the earliest first and at most `limit`, each with every
  // database row any product keys to it, or owes the product services their erasure first. Answers how many went here;
  // one that fails is reported and the rest still go.
  int eraseFinalCloses(int limit);

private:
  // The account a sign-in meets: the one found unless its close is final, and then erased here and none is met; or
  // AccountErasing where that erasure is owed to a product service instead.
  using Met = UnlessErasing<std::optional<User>>;
  Met unlessFinal(std::optional<User> found, UnixMs now);
  // The account a sign-in opens: the one unlessFinal meets, its within-grace close cleared, before the sign-in spends
  // anything it came with. Where it was no longer closed, the account as another sign-in revived it, or none where it
  // was erased; and AccountErasing where its erasure was owed since, by a sweep whose clock was ahead of this sign-in's.
  Met standing(std::optional<User> found, UnixMs now);
  // A session for `opened`, the account standing met, or for one made here at `email` named `name`.
  SignedIn mintSessionFor(const std::optional<User>& opened, const Email& email, const std::string& name,
                          const SessionContext& ctx, UnixMs now, const std::string& forkSource = "");
  // `door` is who met the final close: a sign-in ("server-origin") or the sweep ("background").
  AuthRepository::AccountEnd erase(const UserId& userId, UnixMs now, const std::string& door);
  // A session whose credential carried a fork of `forkSource` owes the fork's plant in its own transaction.
  SignedIn mintSession(const User& user, const SessionContext& ctx, UnixMs now, const std::string& forkSource = "");

  AuthRepository& repo_;
  EmailSender& email_;
  TokenGenerator& tokens_;
  Clock& clock_;
  AccountFootprint& footprint_;
  SessionRevocations& revocations_;
  std::string appBaseUrl_;
};

}
