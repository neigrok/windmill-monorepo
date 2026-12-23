#include "platform/application/WriteObservation.h"
#include "platform/application/AuthService.h"
#include "platform/domain/Overloaded.h"

#include <trantor/utils/Logger.h>

namespace wm {

AuthService::AuthService(AuthRepository& repo, EmailSender& email, TokenGenerator& tokens, Clock& clock,
                         AccountFootprint& footprint, SessionRevocations& revocations, std::string appBaseUrl)
    : repo_(repo), email_(email), tokens_(tokens), clock_(clock), footprint_(footprint), revocations_(revocations),
      appBaseUrl_(std::move(appBaseUrl)) {}

void AuthService::requestLink(const std::string& rawEmail, const std::string& forkSource,
                              const std::optional<ForkDescription>& forkDescription,
                              const std::string& door, std::function<void(RequestResult)> done) {
  std::optional<Email> email = parseEmail(rawEmail);
  if (!email) {
    done(RequestResult::invalidEmail);
    return;
  }

  const UnixMs now = clock_.nowMs();
  if (!withinRateLimit(repo_.countRecentLinks(*email, now - AuthPolicy::rateWindowMs))) {
    done(RequestResult::rateLimited);
    return;
  }

  // Mint and persist both credentials before deferring the send.
  const MintedToken link = tokens_.mint();
  const std::string code = tokens_.mintCode();
  repo_.insertLink(link.digest, tokens_.digestOf(code), *email, now, linkExpiry(now), forkSource);

  auto resolve = [done = std::move(done)](bool ok) {
    done(ok ? RequestResult::sent : RequestResult::unreachable);
  };
  // The app door's mail carries the code and never the link.
  if (door == "app") {
    email_.sendSignInCode(*email, code, std::move(resolve));
    return;
  }
  const std::string url = appBaseUrl_ + "/#/auth?token=" + link.secret;
  if (!forkDescription) {
    email_.sendMagicLink(*email, url, std::move(resolve));
    return;
  }
  email_.sendForkLink(*email, url, forkDescription->title, forkDescription->meta, std::move(resolve));
}

AuthService::UnlessErasing<AuthService::Completion> AuthService::completeLink(const std::string& linkSecret,
                                                                            const SessionContext& ctx) {
  const std::string digest = tokens_.digestOf(linkSecret);
  const UnixMs now = clock_.nowMs();

  const std::optional<StoredLink> link = repo_.findLink(digest);
  const LinkVerdict verdict = verifyLink(link.has_value(), link && link->consumed,
                                         link ? link->expiresAt : 0, now);
  if (verdict != LinkVerdict::valid) return Completion{verdict, std::nullopt, ""};

  const Met met = standing(repo_.findUserByEmail(link->email), now);
  const std::optional<User>* found = std::get_if<std::optional<User>>(&met);
  if (!found) return AccountErasing{};

  // Spend it atomically before minting anything: losing the race is an already-used link.
  if (!repo_.consumeLink(digest, now)) return Completion{LinkVerdict::alreadyUsed, std::nullopt, ""};

  return Completion{verdict,
                    mintSessionFor(*found, link->email, nameFromEmail(link->email), ctx, now, link->forkSource),
                    link->forkSource};
}

AuthService::UnlessErasing<AuthService::CodeCompletion> AuthService::completeCode(const std::string& rawEmail,
                                                      const std::string& code,
                                                      const SessionContext& ctx,
                                                      const std::optional<std::string>& appleTicket) {
  const UnixMs now = clock_.nowMs();
  const std::string ticketDigest = appleTicket ? tokens_.digestOf(*appleTicket) : "";
  if (appleTicket && !repo_.findAppleTicket(ticketDigest, now))
    return CodeCompletion{CodeVerdict::noLiveCode, std::nullopt, "", AppleTicketOutcome::expired};
  const std::optional<Email> email = parseEmail(rawEmail);
  if (!email) return CodeCompletion{CodeVerdict::noLiveCode, std::nullopt, ""};

  // The newest live row is the code for this address: a resend supersedes the one before it.
  const std::optional<StoredSignInCode> stored =
      repo_.findLiveCode(*email, now, AuthPolicy::maxCodeAttempts);
  const CodeVerdict verdict =
      verifyCode(stored.has_value(), stored && tokens_.digestOf(code) == stored->codeDigest);
  if (verdict == CodeVerdict::wrongCode) {
    // At maxCodeAttempts the lookup above stops finding the row.
    repo_.spendCodeAttempt(stored->linkDigest, AuthPolicy::maxCodeAttempts);
    return CodeCompletion{verdict, std::nullopt, ""};
  }
  if (verdict != CodeVerdict::valid) return CodeCompletion{verdict, std::nullopt, ""};

  // Either credential burns the one row.
  if (appleTicket) {
    // The redemption revives the account it meets, in the transaction that spends the ticket and the code.
    const Met met = unlessFinal(repo_.findUserByEmail(*email), now);
    const std::optional<User>* found = std::get_if<std::optional<User>>(&met);
    if (!found) return AccountErasing{};

    const auto session = tokens_.mint();
    const auto result = repo_.redeemAppleTicket(ticketDigest, now, *found ? std::optional<UserId>{(*found)->id} : std::nullopt,
                                               "", session.digest, sessionExpiry(now), ctx.userAgent, stored->linkDigest);
    if (result.outcome == AppleTicketOutcome::erasureOwed) return AccountErasing{};
    if (result.outcome == AppleTicketOutcome::codeRefused)
      return CodeCompletion{CodeVerdict::noLiveCode, std::nullopt, ""};
    if (result.outcome != AppleTicketOutcome::completed)
      return CodeCompletion{verdict, std::nullopt, "", result.outcome};
    return CodeCompletion{verdict, SignedIn{*result.user, session.secret}, stored->forkSource, result.outcome, true};
  }

  const Met met = standing(repo_.findUserByEmail(*email), now);
  const std::optional<User>* found = std::get_if<std::optional<User>>(&met);
  if (!found) return AccountErasing{};
  if (!repo_.consumeLink(stored->linkDigest, now)) return CodeCompletion{CodeVerdict::noLiveCode, std::nullopt, ""};
  return CodeCompletion{verdict, mintSessionFor(*found, *email, nameFromEmail(*email), ctx, now, stored->forkSource),
                        stored->forkSource};
}

AuthService::UnlessErasing<std::optional<AuthService::ProviderSignIn>> AuthService::completeProvider(
    const ProviderIdentity& identity, const SessionContext& ctx) {
  const AddressTrust trust = trustOf(identity);
  const bool subjectOnlyApple = identity.provider == Provider::apple && identity.email.value.empty();
  if (identity.subject.empty() || (trust == AddressTrust::unusable && !subjectOnlyApple))
    return std::optional<ProviderSignIn>{};

  const UnixMs now = clock_.nowMs();
  const bool privateEmail = trust == AddressTrust::appOnly;

  // The subject is the identity, not the address: a bound door opens the account it was bound to.
  if (const std::optional<UserId> bound = repo_.findIdentity(identity.provider, identity.subject)) {
    const Met met = standing(repo_.findUserById(*bound), now);
    const std::optional<User>* found = std::get_if<std::optional<User>>(&met);
    if (!found) return AccountErasing{};
    if (const std::optional<User>& user = *found) {
      LOG_INFO << "auth: provider sign-in by bound door provider=" << toString(identity.provider)
               << " user=" << user->id.str();
      return std::optional<ProviderSignIn>{ProviderSignIn{mintSession(*user, ctx, now), false,
                                                          subjectOnlyApple ? isPrivateRelay(user->email) : privateEmail}};
    }
  }

  if (trust == AddressTrust::unusable) return std::optional<ProviderSignIn>{};

  // No door bound: the verified address finds an account as a magic link would, and the door is
  // bound here. A provider's name is unvetted text and only seeds a NEW account, through the gate
  // the settings rename uses.
  const Met met = standing(repo_.findUserByEmail(identity.email), now);
  const std::optional<User>* found = std::get_if<std::optional<User>>(&met);
  if (!found) return AccountErasing{};
  const bool created = !found->has_value();
  const std::optional<std::string> offered = parseName(identity.name);
  const SignedIn signedIn =
      mintSessionFor(*found, identity.email, offered ? *offered : nameFromEmail(identity.email), ctx, now);
  repo_.bindIdentity(identity.provider, identity.subject, signedIn.user.id, identity.email.value);
  // Never log the subject.
  LOG_INFO << "auth: provider sign-in bound a door provider=" << toString(identity.provider)
           << " user=" << signedIn.user.id.str() << " created=" << (created ? "yes" : "no")
           << " relay=" << (privateEmail ? "yes" : "no");
  return std::optional<ProviderSignIn>{ProviderSignIn{signedIn, created, privateEmail}};
}

AuthService::UnlessErasing<AuthService::AppleStart> AuthService::beginApple(const ProviderIdentity& identity,
                                                                          const SessionContext& ctx) {
  if (identity.provider != Provider::apple || identity.subject.empty()) return AppleStart{};
  const bool subjectOnly = identity.email.value.empty();
  const AddressTrust trust = trustOf(identity);
  if (trust == AddressTrust::unusable && !subjectOnly) return AppleStart{};
  const UnixMs now = clock_.nowMs();

  // The door's account first; with none, or none left to meet, the address's.
  const std::optional<UserId> account = repo_.findIdentity(Provider::apple, identity.subject);
  Met met = account ? unlessFinal(repo_.findUserById(*account), now) : Met{std::optional<User>{}};
  const std::optional<User>* byDoor = std::get_if<std::optional<User>>(&met);
  if (byDoor && !*byDoor && trust != AddressTrust::unusable) met = unlessFinal(repo_.findUserByEmail(identity.email), now);
  const std::optional<User>* found = std::get_if<std::optional<User>>(&met);
  if (!found) return AccountErasing{};

  if (const std::optional<User>& user = *found) {
    const auto session = tokens_.mint();
    const auto result = repo_.signInApple(identity, user->id, session.digest, sessionExpiry(now), ctx.userAgent, now);
    const std::optional<User>* signedIn = std::get_if<std::optional<User>>(&result);
    if (!signedIn) return AccountErasing{};
    if (!*signedIn) return AppleStart{};
    return AppleStart{ProviderSignIn{SignedIn{**signedIn, session.secret}, false,
                                     subjectOnly ? isPrivateRelay(user->email) : trust == AddressTrust::appOnly}};
  }
  if (trust == AddressTrust::unusable) return AppleStart{};
  const auto ticket = tokens_.mint();
  ProviderIdentity stored = identity;
  stored.name = parseName(identity.name).value_or("");
  stored.relayEmail = trust == AddressTrust::appOnly;
  const UnixMs expiresAt = appleTicketExpiry(now);
  repo_.insertAppleTicket(ticket.digest, {stored, expiresAt});
  return AppleStart{std::nullopt, ticket.secret, expiresAt};
}

AuthService::UnlessErasing<AuthService::AppleCreation> AuthService::createApple(const std::string& ticket,
                                                                              const SessionContext& ctx) {
  const UnixMs now = clock_.nowMs();
  const std::string digest = tokens_.digestOf(ticket);
  const auto stored = repo_.findAppleTicket(digest, now);
  if (!stored) return AppleCreation{AppleTicketOutcome::expired, std::nullopt};
  // Frees the address for the account made here.
  const Met met = unlessFinal(repo_.findUserByEmail(stored->identity.email), now);
  if (std::holds_alternative<AccountErasing>(met)) return AccountErasing{};

  const auto session = tokens_.mint();
  const auto result = repo_.redeemAppleTicket(digest, now, std::nullopt,
      stored->identity.name.empty() ? nameFromEmail(stored->identity.email) : stored->identity.name,
      session.digest, sessionExpiry(now), ctx.userAgent);
  if (result.outcome != AppleTicketOutcome::completed) return AppleCreation{result.outcome, std::nullopt};
  return AppleCreation{result.outcome,
                       ProviderSignIn{SignedIn{*result.user, session.secret}, result.created, stored->identity.relayEmail}};
}

std::vector<SignInMethod> AuthService::signInMethods(const UserId& userId) { return repo_.signInMethods(userId); }
bool AuthService::removeApple(const UserId& userId) { return repo_.unbindIdentity(Provider::apple, userId); }

AuthService::AttachResult AuthService::attachIdentity(const UserId& userId, const ProviderIdentity& identity) {
  const bool subjectOnlyApple = identity.provider == Provider::apple && identity.email.value.empty();
  if (identity.subject.empty() || (trustOf(identity) == AddressTrust::unusable && !subjectOnlyApple))
    return {AttachOutcome::refused};

  const std::optional<UserId> bound = repo_.findIdentity(identity.provider, identity.subject);
  const bool mine = bound && *bound == userId;
  if (bound && !mine && (identity.provider != Provider::apple || footprint_.anyData(*bound)))
    return {AttachOutcome::takenByAnother};
  if (!bound && trustOf(identity) == AddressTrust::unusable) return {AttachOutcome::refused};

  if (mine) {
    // The door is the caller's already: a refresh token this sign-in brought replaces the one it keeps.
    if (identity.appleRefreshToken) repo_.tryBindIdentity(identity, userId);
  } else if (bound) {
    const AuthRepository::TakeOverOutcome takeover = repo_.takeOverIdentity(identity, *bound, userId, clock_.nowMs());
    const std::optional<AttachResult> unmoved = std::visit(
        overloaded{
            [&](const AuthRepository::Folded& folded) -> std::optional<AttachResult> {
              revocations_.revoked(folded.revokedSessions);
              return std::nullopt;
            },
            [](const AuthRepository::FoldRefused&) -> std::optional<AttachResult> {
              return AttachResult{AttachOutcome::takenByAnother};
            },
            [](const AuthRepository::ReleaseMoved& releaseMoved) -> std::optional<AttachResult> {
              return AttachResult{AttachOutcome::busy, releaseMoved};
            },
        },
        takeover);
    if (unmoved) return *unmoved;
  } else if (identity.provider == Provider::apple) {
    if (!repo_.tryBindIdentity(identity, userId)) return {AttachOutcome::takenByAnother};
  } else {
    repo_.bindIdentity(identity.provider, identity.subject, userId, identity.email.value);
  }

  // A sign-in a ticket of this subject held ended on this door instead, and the code it redeemed is never sent again:
  // the token that ticket sealed fills the door, unless the door holds one.
  if (identity.provider == Provider::apple) repo_.spendAppleTicketsOnDoor(identity.subject, clock_.nowMs());

  if (mine) return {AttachOutcome::alreadyMine};
  LOG_INFO << "auth: provider door attached provider=" << toString(identity.provider)
           << " user=" << userId.str();
  return {AttachOutcome::attached};
}

AuthService::LinkResult AuthService::linkAccount(const UserId& caller, const std::string& linkSecret,
                                                 const SessionContext& ctx) {
  const std::string digest = tokens_.digestOf(linkSecret);
  const UnixMs now = clock_.nowMs();

  const std::optional<StoredLink> link = repo_.findLink(digest);
  if (verifyLink(link.has_value(), link && link->consumed, link ? link->expiresAt : 0, now) !=
      LinkVerdict::valid)
    return {LinkOutcome::badLink, std::nullopt};

  // The link names the account that survives. Resolved before it is spent, so the refusals below
  // do not burn a single-use credential.
  const std::optional<User> target = repo_.findUserByEmail(link->email);
  if (target && target->id == caller) {
    if (!repo_.consumeLink(digest, now)) return {LinkOutcome::badLink, std::nullopt};
    return {LinkOutcome::sameAccount, std::nullopt};
  }

  // The caller's row must hold nothing. Asked before anything is written, and asked again by the fold under its locks,
  // so data written since refuses it as well; only a fold that commits spends the link.
  if (footprint_.anyData(caller)) return {LinkOutcome::notEmpty, std::nullopt};
  const Met met = standing(target, now);
  const std::optional<User>* found = std::get_if<std::optional<User>>(&met);
  if (!found) return {LinkOutcome::erasing, std::nullopt};

  const User surviving = *found ? **found : repo_.createUser(link->email, nameFromEmail(link->email));
  const AuthRepository::FoldOutcome fold = repo_.foldAccount(caller, surviving.id, digest, now);
  return std::visit(overloaded{
                        [&](const AuthRepository::Folded& folded) -> LinkResult {
                          revocations_.revoked(folded.revokedSessions);
                          LOG_INFO << "auth: empty account folded into another folded=" << caller.str()
                                   << " surviving=" << surviving.id.str();
                          return {LinkOutcome::linked, mintSession(surviving, ctx, now)};
                        },
                        [](const AuthRepository::FoldRefused&) -> LinkResult { return {LinkOutcome::notEmpty}; },
                        [](const AuthRepository::FoldedAccountGone&) -> LinkResult {
                          return {LinkOutcome::callerGone};
                        },
                        [](const AuthRepository::FoldLinkSpent&) -> LinkResult { return {LinkOutcome::badLink}; },
                        [](const AuthRepository::ReleaseMoved& releaseMoved) -> LinkResult {
                          return {LinkOutcome::busy, std::nullopt, releaseMoved};
                        },
                    },
                    fold);
}

AuthService::SignedIn AuthService::mintSessionFor(const std::optional<User>& opened, const Email& email,
                                                  const std::string& name, const SessionContext& ctx, UnixMs now,
                                                  const std::string& forkSource) {
  if (opened) return mintSession(*opened, ctx, now, forkSource);
  return mintSession(repo_.createUser(email, name), ctx, now, forkSource);
}

AuthService::Met AuthService::standing(std::optional<User> found, UnixMs now) {
  Met met = unlessFinal(std::move(found), now);
  std::optional<User>* user = std::get_if<std::optional<User>>(&met);
  if (!user || !*user || !(*user)->deletedAt) return met;

  switch (repo_.reviveUser((*user)->id, now)) {
    case AuthRepository::Revival::erasureOwed:
      return AccountErasing{};
    case AuthRepository::Revival::refused:
      return repo_.findUserById((*user)->id);
    case AuthRepository::Revival::revived:
      (*user)->deletedAt = std::nullopt;
      (*user)->closesAt = std::nullopt;
      return met;
  }
  return met;
}

AuthService::Met AuthService::unlessFinal(std::optional<User> found, UnixMs now) {
  if (!found || !closeIsFinal(*found, now)) return std::move(found);

  switch (erase(found->id, now, "server-origin")) {
    case AuthRepository::AccountEnd::owed:
      return AccountErasing{};
    case AuthRepository::AccountEnd::erased:
    case AuthRepository::AccountEnd::notFinal:
      return std::optional<User>{};
  }
  return std::optional<User>{};
}

AuthRepository::AccountEnd AuthService::erase(const UserId& userId, UnixMs now, const std::string& door) {
  WriteObservation observation{"auth.account.erase", "platform", door};
  WriteContext context{observation};
  try {
    const AuthRepository::AccountEnd end = repo_.endAccount(userId, now);
    switch (end) {
      case AuthRepository::AccountEnd::notFinal:
        observation.skip();
        return end;
      case AuthRepository::AccountEnd::owed:
        observation.wrote();
        LOG_INFO << "auth: closed account's erasure owed to each product service, its grace over door=" << door
                 << " user=" << userId.str() << " request_id=" << observation.requestId();
        observation.finish();
        return end;
      case AuthRepository::AccountEnd::erased:
        observation.wrote();
        // INFO for every erased account; nested in a sign-in or pass, the completion is DEBUG and request_id joins them.
        LOG_INFO << "auth: closed account erased, its grace over door=" << door << " user=" << userId.str()
                 << " request_id=" << observation.requestId();
        observation.finish();
        return end;
    }
    return end;
  } catch (const std::exception& error) {
    observation.fail(error);
    throw;
  } catch (...) {
    observation.failUnknown();
    throw;
  }
}

AuthService::SignedIn AuthService::mintSession(const User& user, const SessionContext& ctx, UnixMs now,
                                               const std::string& forkSource) {
  const MintedToken session = tokens_.mint();
  if (forkSource.empty()) {
    repo_.insertSession(session.digest, user.id, sessionExpiry(now), ctx.userAgent, now);
    return SignedIn{user, session.secret};
  }

  repo_.insertForkedSession(session.digest, user.id, sessionExpiry(now), ctx.userAgent, now, forkSource);
  return SignedIn{user, session.secret};
}

std::string AuthService::digestOf(const std::string& sessionSecret) {
  return tokens_.digestOf(sessionSecret);
}

std::optional<LiveSession> AuthService::liveSession(const std::string& digest) {
  if (digest.empty()) return std::nullopt;
  const std::optional<StoredSession> session = repo_.findSession(digest);
  if (!session || sessionExpired(session->expiresAt, clock_.nowMs())) return std::nullopt;
  const std::optional<User> user = repo_.findUserById(session->user);
  if (!user || user->deletedAt) return std::nullopt;  // unknown or closed account cannot act
  return LiveSession{session->id, *user, session->expiresAt};
}

std::optional<User> AuthService::holderOf(const std::string& digest) {
  const std::optional<LiveSession> session = liveSession(digest);
  if (!session) return std::nullopt;
  return session->user;
}

std::optional<LiveSession> AuthService::revalidate(const std::string& digest, const SessionContext& ctx) {
  std::optional<LiveSession> session = liveSession(digest);
  if (!session) return std::nullopt;

  const std::optional<UnixMs> rolledTo = touch(digest, ctx);
  if (!rolledTo) return std::nullopt;
  session->expiresAt = *rolledTo;
  return session;
}

std::optional<UnixMs> AuthService::touch(const std::string& digest, const SessionContext& ctx) {
  const UnixMs now = clock_.nowMs();
  const UnixMs expiresAt = sessionExpiry(now);
  WriteObservation observation{"auth.session.refresh", "platform", "server-origin"};
  WriteContext context{observation};
  try {
    if (!repo_.refreshSession(digest, expiresAt, now, ctx.userAgent)) {
      observation.skip();
      return std::nullopt;
    }
    observation.wrote();
    observation.finish();
    return expiresAt;
  } catch (const std::exception& error) {
    observation.fail(error);
    throw;
  } catch (...) {
    observation.failUnknown();
    throw;
  }
}

PushedReplicas AuthService::replicasOf(const std::string& sessionDigest) {
  if (sessionDigest.empty()) return {};
  const std::optional<StoredSession> session = repo_.findSession(sessionDigest);
  if (!session) return {};
  return PushedReplicas{session->syncReplica, session->roadmapReplica, session->journalReplica};
}

bool AuthService::recordServiceReplica(ProductService service, const std::string& sessionId,
                                       const std::string& replica) {
  return repo_.recordServiceReplica(service, sessionId, replica, clock_.nowMs());
}

void AuthService::signOut(const std::string& sessionDigest) {
  if (sessionDigest.empty()) return;
  repo_.deleteSession(sessionDigest);
  revocations_.revoked({sessionDigest});
}

std::optional<User> AuthService::updateName(const UserId& userId, const std::string& rawName) {
  const std::optional<std::string> name = parseName(rawName);
  if (!name) return std::nullopt;
  repo_.updateName(userId, *name);
  return repo_.findUserById(userId);
}

std::vector<SessionView> AuthService::listSessions(const UserId& userId, const std::string& currentDigest) {
  std::vector<SessionView> views;
  for (const SessionRow& row : repo_.listSessions(userId))
    views.push_back(SessionView{row.id, row.userAgent, effectiveLastSeen(row.lastSeenMs, row.createdAtMs),
                                row.createdAtMs, row.tokenHash == currentDigest});
  return views;
}

AuthService::RevokeOutcome AuthService::revokeSession(const UserId& userId, const std::string& sessionId,
                                                      const std::string& currentDigest) {
  const std::optional<std::string> revokedDigest = repo_.revokeSession(userId, sessionId);
  if (!revokedDigest) return RevokeOutcome::notFound;
  revocations_.revoked({*revokedDigest});
  if (*revokedDigest == currentDigest) return RevokeOutcome::revokedCurrent;
  return RevokeOutcome::revoked;
}

void AuthService::signOutEverywhere(const UserId& userId, const std::string& currentDigest) {
  revocations_.revoked(repo_.revokeSessionsExcept(userId, currentDigest));
  LOG_INFO << "auth: signed out everywhere user=" << userId.str();
}

LegacyCloseResult AuthService::closeAccount(const UserId& userId) {
  const UnixMs now = clock_.nowMs();
  LegacyCloseResult result = repo_.closeAccount(userId, now, closesAt(now));
  if (!result.revoked.sessions.empty()) revocations_.revoked(result.revoked.sessions);
  return result;
}

AccountCloseResult AuthService::closeAccount(const UserId& userId, const std::string& operationId,
    const std::string& proof, UnixMs requestedAt, const std::string& sessionDigest) {
  const AccountClosure operation{operationId, tokens_.digestOf("account-closure:" + proof), requestedAt};
  auto result = repo_.closeWithReceipt(userId, operation, sessionDigest, clock_);
  if (!result.revoked.sessions.empty()) revocations_.revoked(result.revoked.sessions);
  return result;
}

ClosureReceipt AuthService::closureReceipt(const UserId& userId, const std::string& operationId,
    const std::string& proof, UnixMs requestedAt) {
  return repo_.closureReceipt(userId,
      AccountClosure{operationId, tokens_.digestOf("account-closure:" + proof), requestedAt}, clock_.nowMs());
}

int AuthService::eraseFinalCloses(int limit) {
  const UnixMs now = clock_.nowMs();
  int erased = 0;
  for (const UserId& userId : repo_.finalClosedAccounts(now, limit)) {
    try {
      if (erase(userId, now, "background") == AuthRepository::AccountEnd::erased) ++erased;
    } catch (...) {
      // erase reported it; one account that will not go must not hold the others back.
    }
  }
  return erased;
}

}
