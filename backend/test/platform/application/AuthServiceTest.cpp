#include "platform/application/AuthService.h"
#include "platform/application/LiveSessions.h"
#include "platform/application/McpKeyService.h"
#include "platform/application/WriteObservation.h"
#include "test/platform/Fakes.h"
#include "test/testing.h"

#include <stdexcept>
#include <memory>
#include <typeinfo>
#include <string>
#include <vector>

using namespace wm;
using namespace wm::fake;

namespace {
struct Harness {
  FakeAuthRepository repo;
  FakeEmail email;
  FakeTokens tokens;
  FakeClock clock;
  FakeAccountFootprint footprint;
  FakeSessionRevocations revocations;
  AuthService service{repo, email, tokens, clock, footprint, revocations, "https://windmill.works"};

  AuthService::RequestResult requestLink(
      const std::string& email, const std::string& forkSource = "",
      const std::optional<ForkDescription>& forkDescription = std::nullopt,
      const std::string& door = "") {
    std::optional<AuthService::RequestResult> verdict;
    service.requestLink(email, forkSource, forkDescription, door,
                        [&](AuthService::RequestResult result) { verdict = result; });
    CHECK(verdict.has_value());
    return *verdict;
  }

  AuthService::RequestResult requestCode(const std::string& email) {
    return requestLink(email, "", std::nullopt, "app");
  }

  std::string lastLinkSecret() const {
    const std::string& url = email.sent.back().url;
    return url.substr(url.find("token=") + 6);
  }

  std::string lastCode() const { return email.sent.back().code; }
};
}

TEST(request_link_sends_a_link_that_carries_the_minted_secret) {
  Harness h;
  CHECK(h.requestLink("Sam@Example.com") == AuthService::RequestResult::sent);

  REQUIRE_EQ(h.email.sent.size(), 1u);
  CHECK_EQ(h.email.sent[0].to.value, std::string("sam@example.com"));
  CHECK_EQ(h.email.sent[0].url, std::string("https://windmill.works/#/auth?token=s1"));
  CHECK_EQ(h.email.sent[0].templateId, std::string("magic-link"));
  CHECK_EQ(h.email.sent[0].sourceTitle, std::string(""));
  CHECK_EQ(h.email.sent[0].sourceMeta, std::string(""));
  std::optional<StoredLink> link = h.repo.findLink("d1");
  REQUIRE(link.has_value());
  CHECK_FALSE(link->consumed);
  CHECK_EQ(link->expiresAt, h.clock.now + AuthPolicy::linkLifetimeMs);
}

TEST(request_link_with_a_failing_send_is_unreachable_but_still_leaves_a_usable_link) {
  Harness h;
  h.email.failNext = true;
  CHECK(h.requestLink("sam@example.com") == AuthService::RequestResult::unreachable);

  CHECK_EQ(h.email.sent.size(), 0u);
  std::optional<StoredLink> link = h.repo.findLink("d1");
  REQUIRE(link.has_value());
  CHECK_FALSE(link->consumed);
  CHECK_EQ(link->expiresAt, h.clock.now + AuthPolicy::linkLifetimeMs);
}

TEST(request_link_rejects_an_unfinished_address_without_sending) {
  Harness h;
  CHECK(h.requestLink("sam@example") == AuthService::RequestResult::invalidEmail);
  CHECK_EQ(h.email.sent.size(), 0u);
  CHECK_EQ(h.repo.links.size(), 0u);
}

TEST(request_link_rate_limits_after_the_cap_in_the_window) {
  Harness h;
  for (int i = 0; i < AuthPolicy::maxLinksPerWindow; ++i)
    CHECK(h.requestLink("sam@example.com") == AuthService::RequestResult::sent);

  CHECK(h.requestLink("sam@example.com") == AuthService::RequestResult::rateLimited);
  CHECK_EQ(h.email.sent.size(), static_cast<std::size_t>(AuthPolicy::maxLinksPerWindow));

  CHECK(h.requestLink("other@example.com") == AuthService::RequestResult::sent);
}

TEST(request_link_window_slides_so_old_links_stop_counting) {
  Harness h;
  for (int i = 0; i < AuthPolicy::maxLinksPerWindow; ++i) h.requestLink("sam@example.com");
  CHECK(h.requestLink("sam@example.com") == AuthService::RequestResult::rateLimited);

  h.clock.now += AuthPolicy::rateWindowMs + 1;
  CHECK(h.requestLink("sam@example.com") == AuthService::RequestResult::sent);
}

TEST(complete_link_creates_the_account_and_a_session_on_first_sign_in) {
  Harness h;
  h.requestLink("sam@example.com");  // mints secret s1 / digest d1

  AuthService::Completion done = completed(h.service.completeLink("s1"));
  CHECK(done.verdict == LinkVerdict::valid);
  REQUIRE(done.signedIn.has_value());
  CHECK_EQ(done.signedIn->user.email.value, std::string("sam@example.com"));
  CHECK_EQ(done.signedIn->user.name, std::string("sam"));

  CHECK_EQ(done.signedIn->sessionSecret, std::string("s2"));
  std::optional<StoredSession> session = h.repo.findSession("d2");
  REQUIRE(session.has_value());
  CHECK_EQ(session->user.str(), done.signedIn->user.id.str());
  CHECK_EQ(session->expiresAt, h.clock.now + AuthPolicy::sessionLifetimeMs);

  CHECK(h.repo.findLink("d1")->consumed);
}

TEST(complete_link_reuses_the_existing_account_on_a_later_sign_in) {
  Harness h;
  h.requestLink("sam@example.com");
  const UserId first = completed(h.service.completeLink("s1")).signedIn->user.id;

  h.requestLink("sam@example.com");  // mints s3 / d3
  AuthService::Completion again = completed(h.service.completeLink("s3"));
  REQUIRE(again.signedIn.has_value());
  CHECK_EQ(again.signedIn->user.id.str(), first.str());
  CHECK_EQ(h.repo.usersById.size(), 1u);
}

TEST(revalidate_accepts_a_live_session_and_refuses_a_signed_out_one) {
  Harness h;
  h.requestLink("sam@example.com");
  const std::string session = completed(h.service.completeLink("s1")).signedIn->sessionSecret;
  const std::string digest = h.service.digestOf(session);
  CHECK(h.service.revalidate(digest).has_value());

  h.service.signOut(h.service.digestOf(session));
  CHECK_FALSE(h.service.revalidate(digest).has_value());
}

TEST(authenticated_refresh_logs_only_a_committed_update_or_failure) {
  struct RefreshRepo : FakeAuthRepository {
    enum class Result { none, updated, failed } result = Result::none;
    bool refreshSession(const std::string& digest, UnixMs expiresAt, UnixMs seenAt,
                        const std::string& userAgent) override {
      if (result == Result::failed) throw std::runtime_error("PRIVATE_AUTH_TOKEN user@example.com");
      if (result == Result::none) return false;
      return FakeAuthRepository::refreshSession(digest, expiresAt, seenAt, userAgent);
    }
  } repo;
  struct Reporter : FailureReporter {
    std::vector<std::string> requestIds;
    std::vector<std::string> types;
    void report(const std::string&, const std::string&, const std::string&) override {}
    void reportWrite(const std::string& operation, const std::string& product,
                     const std::string& door, const std::string& outcome,
                     const std::string& requestId, const std::string& type) override {
      CHECK_EQ(operation, std::string("auth.session.refresh"));
      CHECK_EQ(product, std::string("platform"));
      CHECK_EQ(door, std::string("server-origin"));
      CHECK_EQ(outcome, std::string("failed"));
      requestIds.push_back(requestId);
      types.push_back(type);
    }
  };
  FakeEmail email;
  FakeTokens tokens;
  FakeClock clock;
  FakeAccountFootprint footprint;
  FakeSessionRevocations revocations;
  AuthService service{repo, email, tokens, clock, footprint, revocations, "https://windmill.works"};
  const User user = repo.createUser(*parseEmail("private@example.com"), "PRIVATE_ACCOUNT_NAME");
  repo.insertSession("d1", user.id, sessionExpiry(clock.now), "", clock.now);

  auto reporter = std::make_shared<Reporter>();
  std::vector<WriteCompletion> completions;
  installWriteReporter(reporter);
  installWriteSink([&](const WriteCompletion& completion) { completions.push_back(completion); });
  // A refresh that finds no row writes nothing and logs nothing, and leaves no session to answer.
  CHECK_FALSE(service.revalidate(service.digestOf("s1")).has_value());
  CHECK(completions.empty());
  repo.result = RefreshRepo::Result::updated;
  CHECK(service.revalidate(service.digestOf("s1")).has_value());
  repo.result = RefreshRepo::Result::failed;
  bool threw = false;
  try { service.revalidate(service.digestOf("s1")); }
  catch (const std::runtime_error&) { threw = true; }
  installWriteSink({});
  installWriteReporter({});

  CHECK(threw);
  REQUIRE_EQ(completions.size(), 2u);
  CHECK_EQ(completions[0].operation, std::string("auth.session.refresh"));
  CHECK_EQ(completions[0].outcome, std::string("ok"));
  CHECK(completions[0].severity == WriteSeverity::debug);
  CHECK_EQ(completions[1].outcome, std::string("failed"));
  CHECK(completions[1].severity == WriteSeverity::error);
  REQUIRE_EQ(reporter->requestIds.size(), 1u);
  CHECK_EQ(reporter->requestIds[0], completions[1].requestId);
  CHECK_EQ(reporter->types[0], std::string(typeid(std::runtime_error).name()));
}

TEST(revalidate_refuses_a_closed_account) {
  Harness h;
  h.requestLink("sam@example.com");
  const AuthService::SignedIn signedIn = *completed(h.service.completeLink("s1")).signedIn;
  const std::string digest = h.service.digestOf(signedIn.sessionSecret);
  CHECK(h.service.revalidate(digest).has_value());

  h.service.closeAccount(signedIn.user.id);
  CHECK_FALSE(h.service.revalidate(digest).has_value());
}

TEST(revalidate_refuses_an_expired_session_and_an_unknown_digest) {
  Harness h;
  h.requestLink("sam@example.com");
  const std::string digest = h.service.digestOf(completed(h.service.completeLink("s1")).signedIn->sessionSecret);

  h.clock.now += AuthPolicy::sessionLifetimeMs + 1;
  CHECK_FALSE(h.service.revalidate(digest).has_value());
  CHECK_FALSE(h.service.revalidate("d-never-issued").has_value());
  CHECK_FALSE(h.service.revalidate("").has_value());
}

namespace {
ProviderIdentity googleId(const std::string& subject, const std::string& email, const std::string& name = "") {
  return ProviderIdentity{Provider::google, subject, *parseEmail(email), name, true, false};
}
ProviderIdentity appleId(const std::string& subject, const std::string& email, const std::string& name = "") {
  return ProviderIdentity{Provider::apple, subject, *parseEmail(email), name, true, false};
}
constexpr const char* kRelay = "abc123@privaterelay.appleid.com";
}

TEST(google_sign_in_creates_the_account_and_a_session_for_a_new_email) {
  Harness h;
  std::optional<AuthService::ProviderSignIn> signIn = completed(h.service.completeProvider(googleId("g-1", "sam@example.com", "Sam Gold")));
  REQUIRE(signIn.has_value());
  CHECK_EQ(signIn->signedIn.user.email.value, std::string("sam@example.com"));
  CHECK_EQ(signIn->signedIn.user.name, std::string("Sam Gold"));
  CHECK(signIn->created);
  CHECK_FALSE(signIn->privateEmail);

  CHECK_EQ(signIn->signedIn.sessionSecret, std::string("s1"));
  std::optional<StoredSession> session = h.repo.findSession("d1");
  REQUIRE(session.has_value());
  CHECK_EQ(session->user.str(), signIn->signedIn.user.id.str());
  CHECK_EQ(session->expiresAt, h.clock.now + AuthPolicy::sessionLifetimeMs);
  CHECK_EQ(h.repo.findIdentity(Provider::google, "g-1")->str(), signIn->signedIn.user.id.str());
}

TEST(google_sign_in_links_to_the_same_account_a_magic_link_created) {
  Harness h;
  h.requestLink("sam@example.com");
  const UserId viaLink = completed(h.service.completeLink("s1")).signedIn->user.id;

  std::optional<AuthService::ProviderSignIn> viaGoogle = completed(h.service.completeProvider(googleId("g-1", "Sam@Example.com", "Sam")));
  REQUIRE(viaGoogle.has_value());
  CHECK_EQ(viaGoogle->signedIn.user.id.str(), viaLink.str());
  CHECK_FALSE(viaGoogle->created);
  CHECK_EQ(h.repo.usersById.size(), 1u);
}

TEST(google_sign_in_revives_a_within_grace_closed_account) {
  Harness h;
  h.requestLink("sam@example.com");
  const UserId account = completed(h.service.completeLink("s1")).signedIn->user.id;
  h.service.closeAccount(account);
  CHECK(h.repo.usersById.at(account.str()).deletedAt.has_value());

  std::optional<AuthService::ProviderSignIn> revived = completed(h.service.completeProvider(googleId("g-1", "sam@example.com", "Sam")));
  REQUIRE(revived.has_value());
  CHECK_EQ(revived->signedIn.user.id.str(), account.str());
  CHECK_FALSE(revived->signedIn.user.deletedAt.has_value());
  CHECK_FALSE(h.repo.usersById.at(account.str()).deletedAt.has_value());
}

TEST(a_bound_door_resolves_the_same_account_after_the_address_moves) {
  Harness h;
  const UserId first = completed(h.service.completeProvider(googleId("g-1", "sam@example.com")))->signedIn.user.id;

  std::optional<AuthService::ProviderSignIn> later = completed(h.service.completeProvider(googleId("g-1", "sam@newjob.com")));
  REQUIRE(later.has_value());
  CHECK_EQ(later->signedIn.user.id.str(), first.str());
  CHECK_FALSE(later->created);
  CHECK_EQ(h.repo.usersById.size(), 1u);
}

TEST(apple_with_a_real_address_lands_on_the_existing_web_account) {
  Harness h;
  h.requestLink("sam@example.com");
  const UserId viaLink = completed(h.service.completeLink("s1")).signedIn->user.id;

  std::optional<AuthService::ProviderSignIn> viaApple = completed(h.service.completeProvider(appleId("a-1", "sam@example.com", "Sam")));
  REQUIRE(viaApple.has_value());
  CHECK_EQ(viaApple->signedIn.user.id.str(), viaLink.str());
  CHECK_FALSE(viaApple->privateEmail);
  CHECK_EQ(h.repo.usersById.size(), 1u);
}

TEST(apple_with_hide_my_email_opens_a_new_account_and_flags_the_link_door) {
  Harness h;
  h.requestLink("sam@example.com");
  const UserId web = completed(h.service.completeLink("s1")).signedIn->user.id;

  std::optional<AuthService::ProviderSignIn> phone = completed(h.service.completeProvider(appleId("a-1", kRelay, "Sam")));
  REQUIRE(phone.has_value());
  CHECK(phone->created);
  CHECK(phone->privateEmail);
  CHECK(phone->signedIn.user.id.str() != web.str());
  CHECK_EQ(h.repo.usersById.size(), 2u);
}

TEST(a_returning_relay_address_never_opens_a_third_account) {
  Harness h;
  const UserId phone = completed(h.service.completeProvider(appleId("a-1", kRelay)))->signedIn.user.id;
  h.repo.identities.clear();

  std::optional<AuthService::ProviderSignIn> again = completed(h.service.completeProvider(appleId("a-1", kRelay)));
  REQUIRE(again.has_value());
  CHECK_EQ(again->signedIn.user.id.str(), phone.str());
  CHECK_EQ(h.repo.usersById.size(), 1u);
}

TEST(a_subject_only_apple_identity_opens_only_its_existing_binding) {
  Harness h;
  const UserId account = completed(h.service.completeProvider(appleId("a-1", kRelay)))->signedIn.user.id;
  ProviderIdentity returning{Provider::apple, "a-1", Email{""}, "changed", false, false};
  const auto signIn = completed(h.service.completeProvider(returning));
  REQUIRE(signIn.has_value());
  CHECK_EQ(signIn->signedIn.user.id.str(), account.str());
  CHECK_FALSE(signIn->created);
  CHECK(signIn->privateEmail);
  CHECK(h.service.attachIdentity(account, returning).outcome == AuthService::AttachOutcome::alreadyMine);
  ProviderIdentity unverified = appleId("a-1", kRelay);
  unverified.emailVerified = false;
  CHECK_FALSE(completed(h.service.completeProvider(unverified)).has_value());
  CHECK(h.service.attachIdentity(account, unverified).outcome == AuthService::AttachOutcome::refused);
  returning.subject = "unknown";
  CHECK_FALSE(completed(h.service.completeProvider(returning)).has_value());
  CHECK(h.service.attachIdentity(account, returning).outcome == AuthService::AttachOutcome::refused);
  CHECK_EQ(h.repo.usersById.size(), std::size_t{1});
}

TEST(an_unverified_provider_address_is_refused_outright) {
  Harness h;
  ProviderIdentity unverified = googleId("g-1", "sam@example.com");
  unverified.emailVerified = false;
  CHECK_FALSE(completed(h.service.completeProvider(unverified)).has_value());
  CHECK_EQ(h.repo.usersById.size(), 0u);

  ProviderIdentity subjectless = googleId("", "sam@example.com");
  CHECK_FALSE(completed(h.service.completeProvider(subjectless)).has_value());
  CHECK_EQ(h.repo.usersById.size(), 0u);
}

TEST(a_provider_sign_in_while_signed_in_attaches_rather_than_resolving) {
  Harness h;
  h.requestLink("sam@example.com");
  const UserId account = completed(h.service.completeLink("s1")).signedIn->user.id;

  CHECK(h.service.attachIdentity(account, appleId("a-1", kRelay)).outcome == AuthService::AttachOutcome::attached);
  CHECK_EQ(h.repo.usersById.size(), 1u);
  CHECK_EQ(h.repo.findIdentity(Provider::apple, "a-1")->str(), account.str());

  CHECK(h.service.attachIdentity(account, appleId("a-1", kRelay)).outcome == AuthService::AttachOutcome::alreadyMine);
  const UserId other = completed(h.service.completeProvider(googleId("g-9", "other@example.com")))->signedIn.user.id;
  h.footprint.withData.insert(account.str());
  CHECK(h.service.attachIdentity(other, appleId("a-1", kRelay)).outcome == AuthService::AttachOutcome::takenByAnother);
  CHECK_EQ(h.repo.findIdentity(Provider::apple, "a-1")->str(), account.str());
}

TEST(linking_moves_the_doors_and_deletes_the_empty_account) {
  Harness h;
  h.requestLink("sam@example.com");
  const UserId web = completed(h.service.completeLink("s1")).signedIn->user.id;
  const AuthService::SignedIn phoneSignIn = completed(h.service.completeProvider(appleId("a-1", kRelay)))->signedIn;
  const UserId phone = phoneSignIn.user.id;
  CHECK_EQ(h.repo.usersById.size(), 2u);

  h.requestLink("sam@example.com");  // s3/d3
  AuthService::LinkResult result = h.service.linkAccount(phone, h.lastLinkSecret());
  CHECK(result.outcome == AuthService::LinkOutcome::linked);
  REQUIRE(result.signedIn.has_value());
  CHECK_EQ(result.signedIn->user.id.str(), web.str());

  CHECK_EQ(h.repo.usersById.size(), 1u);
  CHECK_FALSE(h.repo.findUserById(phone).has_value());
  CHECK_EQ(h.repo.findIdentity(Provider::apple, "a-1")->str(), web.str());
  CHECK_EQ(h.revocations.digests, (std::vector<std::string>{h.tokens.digestOf(phoneSignIn.sessionSecret)}));
  CHECK_EQ(completed(h.service.completeProvider(appleId("a-1", kRelay)))->signedIn.user.id.str(), web.str());
}

TEST(a_fold_that_finds_data_under_its_locks_is_refused_and_the_caller_keeps_its_session) {
  Harness h;
  h.requestLink("sam@example.com");
  completed(h.service.completeLink("s1"));
  const AuthService::SignedIn phone = completed(h.service.completeProvider(appleId("a-1", kRelay)))->signedIn;

  h.requestLink("sam@example.com");
  h.repo.refuseFold = true;
  const AuthService::LinkResult result = h.service.linkAccount(phone.user.id, h.lastLinkSecret());

  CHECK(result.outcome == AuthService::LinkOutcome::notEmpty);
  CHECK(h.service.revalidate(h.service.digestOf(phone.sessionSecret)).has_value());
  CHECK(h.revocations.digests.empty());
  CHECK_EQ(h.repo.findIdentity(Provider::apple, "a-1")->str(), phone.user.id.str());
}

TEST(a_link_whose_caller_a_concurrent_link_folded_first_answers_the_caller_gone_and_folds_nothing) {
  Harness h;
  h.requestLink("sam@example.com");
  const UserId web = completed(h.service.completeLink("s1")).signedIn->user.id;
  const UserId phone = completed(h.service.completeProvider(appleId("a-1", kRelay)))->signedIn.user.id;
  h.requestLink("sam@example.com");
  REQUIRE(h.service.linkAccount(phone, h.lastLinkSecret()).outcome == AuthService::LinkOutcome::linked);

  h.requestLink("sam@example.com");
  const AuthService::LinkResult late = h.service.linkAccount(phone, h.lastLinkSecret());

  CHECK(late.outcome == AuthService::LinkOutcome::callerGone);
  CHECK_FALSE(late.signedIn.has_value());
  CHECK_EQ(h.repo.findIdentity(Provider::apple, "a-1")->str(), web.str());
}

TEST(linking_is_refused_when_the_callers_account_holds_data) {
  Harness h;
  h.requestLink("sam@example.com");
  const UserId web = completed(h.service.completeLink("s1")).signedIn->user.id;
  const UserId phone = completed(h.service.completeProvider(appleId("a-1", kRelay)))->signedIn.user.id;
  h.footprint.withData.insert(phone.str());

  h.requestLink("sam@example.com");
  const std::string secret = h.lastLinkSecret();
  AuthService::LinkResult result = h.service.linkAccount(phone, secret);
  CHECK(result.outcome == AuthService::LinkOutcome::notEmpty);
  CHECK_FALSE(result.signedIn.has_value());
  CHECK_EQ(h.repo.usersById.size(), 2u);
  CHECK(h.repo.findUserById(phone).has_value());
  CHECK_EQ(h.repo.findIdentity(Provider::apple, "a-1")->str(), phone.str());

  CHECK_FALSE(h.repo.findLink(h.service.digestOf(secret))->consumed);
  h.footprint.withData.clear();
  CHECK(h.service.linkAccount(phone, secret).outcome == AuthService::LinkOutcome::linked);
}

TEST(linking_to_the_account_you_are_already_on_is_a_no_op) {
  Harness h;
  h.requestLink("sam@example.com");
  const UserId account = completed(h.service.completeLink("s1")).signedIn->user.id;

  h.requestLink("sam@example.com");
  AuthService::LinkResult result = h.service.linkAccount(account, h.lastLinkSecret());
  CHECK(result.outcome == AuthService::LinkOutcome::sameAccount);
  CHECK_FALSE(result.signedIn.has_value());
  CHECK_EQ(h.repo.usersById.size(), 1u);
  CHECK(h.repo.findUserById(account).has_value());
}

TEST(linking_refuses_a_spent_or_unknown_link) {
  Harness h;
  h.requestLink("sam@example.com");
  const UserId web = completed(h.service.completeLink("s1")).signedIn->user.id;
  const UserId phone = completed(h.service.completeProvider(appleId("a-1", kRelay)))->signedIn.user.id;

  CHECK(h.service.linkAccount(phone, "s1").outcome == AuthService::LinkOutcome::badLink);
  CHECK(h.service.linkAccount(phone, "s-never").outcome == AuthService::LinkOutcome::badLink);

  h.requestLink("sam@example.com");
  h.clock.now += AuthPolicy::linkLifetimeMs;
  CHECK(h.service.linkAccount(phone, h.lastLinkSecret()).outcome == AuthService::LinkOutcome::badLink);
  CHECK_EQ(h.repo.usersById.size(), 2u);
  CHECK_EQ(h.repo.findIdentity(Provider::apple, "a-1")->str(), phone.str());
}

TEST(a_fork_request_sends_the_fork_mail_naming_the_source) {
  Harness h;
  ForkDescription source{"Learn to sail", "12 steps"};
  CHECK(h.requestLink("sam@example.com", "t_source", source) == AuthService::RequestResult::sent);

  REQUIRE_EQ(h.email.sent.size(), 1u);
  CHECK_EQ(h.email.sent[0].to.value, std::string("sam@example.com"));
  CHECK_EQ(h.email.sent[0].url, std::string("https://windmill.works/#/auth?token=s1"));
  CHECK_EQ(h.email.sent[0].templateId, std::string("magic-link-fork"));
  CHECK_EQ(h.email.sent[0].sourceTitle, std::string("Learn to sail"));
  CHECK_EQ(h.email.sent[0].sourceMeta, std::string("12 steps"));
  CHECK_EQ(h.repo.findLink("d1")->forkSource, std::string("t_source"));
}

TEST(a_fork_description_is_forwarded_word_for_word) {
  Harness h;
  ForkDescription source{"Plant one seed", "1 step"};
  CHECK(h.requestLink("sam@example.com", "t_source", source) == AuthService::RequestResult::sent);

  REQUIRE_EQ(h.email.sent.size(), 1u);
  CHECK_EQ(h.email.sent[0].sourceTitle, std::string("Plant one seed"));
  CHECK_EQ(h.email.sent[0].sourceMeta, std::string("1 step"));
}

TEST(a_fork_request_with_an_unreadable_source_falls_back_to_the_plain_mail) {
  Harness h;
  CHECK(h.requestLink("sam@example.com", "t_ghost", std::nullopt) == AuthService::RequestResult::sent);

  REQUIRE_EQ(h.email.sent.size(), 1u);
  CHECK_EQ(h.email.sent[0].templateId, std::string("magic-link"));
  CHECK_EQ(h.email.sent[0].sourceTitle, std::string(""));
  CHECK_EQ(h.email.sent[0].sourceMeta, std::string(""));
  CHECK_EQ(h.repo.findLink("d1")->forkSource, std::string("t_ghost"));
}

TEST(a_pending_fork_rides_the_link_from_request_to_completion) {
  Harness h;
  CHECK(h.requestLink("sam@example.com", "t_source") == AuthService::RequestResult::sent);
  CHECK_EQ(h.repo.findLink("d1")->forkSource, std::string("t_source"));

  AuthService::Completion done = completed(h.service.completeLink("s1"));
  CHECK(done.verdict == LinkVerdict::valid);
  CHECK(done.signedIn.has_value());
  CHECK_EQ(done.forkSource, std::string("t_source"));
  CHECK_EQ(h.repo.followedForks, (std::vector<std::string>{"u1 t_source"}));
}

TEST(a_plain_link_completes_with_no_pending_fork) {
  Harness h;
  h.requestLink("sam@example.com");
  AuthService::Completion done = completed(h.service.completeLink("s1"));
  CHECK(done.verdict == LinkVerdict::valid);
  CHECK_EQ(done.forkSource, std::string(""));
  CHECK(h.repo.followedForks.empty());
}

TEST(complete_link_is_single_use) {
  Harness h;
  h.requestLink("sam@example.com");
  CHECK(completed(h.service.completeLink("s1")).verdict == LinkVerdict::valid);

  AuthService::Completion second = completed(h.service.completeLink("s1"));
  CHECK(second.verdict == LinkVerdict::alreadyUsed);
  CHECK_FALSE(second.signedIn.has_value());
}

TEST(complete_link_loses_the_race_when_a_concurrent_verify_already_spent_it) {
  struct LostRaceRepo : FakeAuthRepository {
    bool consumeLink(const std::string&, UnixMs) override { return false; }
  } repo;
  FakeEmail email;
  FakeTokens tokens;
  FakeClock clock;
  FakeAccountFootprint footprint;
  FakeSessionRevocations revocations;
  AuthService service{repo, email, tokens, clock, footprint, revocations, "https://windmill.works"};
  repo.insertLink("d1", "", Email{"sam@example.com"}, clock.now, clock.now + AuthPolicy::linkLifetimeMs, "");

  AuthService::Completion done = completed(service.completeLink("s1"));  // digestOf("s1") == "d1"
  CHECK(done.verdict == LinkVerdict::alreadyUsed);
  CHECK_FALSE(done.signedIn.has_value());
  CHECK_EQ(repo.sessions.size(), 0u);
  CHECK_EQ(repo.usersById.size(), 0u);
}

TEST(complete_link_expires_after_fifteen_minutes) {
  Harness h;
  h.requestLink("sam@example.com");
  h.clock.now += AuthPolicy::linkLifetimeMs;  // exactly at the boundary is lapsed

  AuthService::Completion done = completed(h.service.completeLink("s1"));
  CHECK(done.verdict == LinkVerdict::expired);
  CHECK_FALSE(done.signedIn.has_value());
}

TEST(complete_link_rejects_an_unknown_secret) {
  Harness h;
  AuthService::Completion done = completed(h.service.completeLink("s999"));
  CHECK(done.verdict == LinkVerdict::unknown);
  CHECK_FALSE(done.signedIn.has_value());
}

TEST(revalidate_resolves_a_session_and_rolls_the_window_forward) {
  Harness h;
  h.requestLink("sam@example.com");
  const std::string session = completed(h.service.completeLink("s1")).signedIn->sessionSecret;  // s2

  h.clock.now += 24ull * 60 * 60 * 1000;
  std::optional<LiveSession> revalidated = h.service.revalidate(h.service.digestOf(session));
  REQUIRE(revalidated.has_value());
  CHECK_EQ(revalidated->user.email.value, std::string("sam@example.com"));
  CHECK_EQ(revalidated->expiresAt, h.clock.now + AuthPolicy::sessionLifetimeMs);
  CHECK_EQ(h.repo.findSession("d2")->expiresAt, h.clock.now + AuthPolicy::sessionLifetimeMs);
}

// A sign-out that lands between revalidate's read and its touch leaves no session to answer.
TEST(revalidate_declines_a_session_signed_out_between_its_read_and_its_touch) {
  struct SignedOutBeforeTouch : FakeAuthRepository {
    bool refreshSession(const std::string& digest, UnixMs expiresAt, UnixMs seenAt,
                        const std::string& userAgent) override {
      sessions.erase(digest);
      return FakeAuthRepository::refreshSession(digest, expiresAt, seenAt, userAgent);
    }
  };
  SignedOutBeforeTouch repo;
  FakeEmail email;
  FakeTokens tokens;
  FakeClock clock;
  FakeAccountFootprint footprint;
  FakeSessionRevocations revocations;
  AuthService service{repo, email, tokens, clock, footprint, revocations, "https://windmill.works"};

  const User sam = repo.createUser(Email{"sam@example.com"}, "Sam");
  repo.insertSession("d-session", sam.id, clock.now + 1'000'000, "", clock.now);

  CHECK(service.liveSession("d-session").has_value());
  CHECK_FALSE(service.revalidate("d-session").has_value());
}

TEST(revalidate_declines_an_expired_or_empty_or_unknown_session) {
  Harness h;
  h.requestLink("sam@example.com");
  const std::string session = completed(h.service.completeLink("s1")).signedIn->sessionSecret;

  CHECK_FALSE(h.service.revalidate("").has_value());
  CHECK_FALSE(h.service.revalidate(h.service.digestOf("s999")).has_value());

  h.clock.now += AuthPolicy::sessionLifetimeMs;
  CHECK_FALSE(h.service.revalidate(h.service.digestOf(session)).has_value());
}

TEST(sign_out_drops_the_session) {
  Harness h;
  h.requestLink("sam@example.com");
  const std::string session = completed(h.service.completeLink("s1")).signedIn->sessionSecret;

  h.service.signOut(h.service.digestOf(session));
  CHECK_FALSE(h.service.revalidate(h.service.digestOf(session)).has_value());
  CHECK_EQ(h.repo.sessions.size(), 0u);
  CHECK_EQ(h.revocations.digests, (std::vector<std::string>{"d2"}));
}

TEST(update_name_trims_and_persists_and_rejects_blank_or_over_cap) {
  Harness h;
  h.requestLink("sam@example.com");
  const UserId account = completed(h.service.completeLink("s1")).signedIn->user.id;

  std::optional<User> renamed = h.service.updateName(account, "  Samwise Gamgee  ");
  REQUIRE(renamed.has_value());
  CHECK_EQ(renamed->name, std::string("Samwise Gamgee"));
  CHECK_EQ(h.repo.usersById[account.str()].name, std::string("Samwise Gamgee"));

  CHECK_FALSE(h.service.updateName(account, "   ").has_value());
  CHECK_EQ(h.repo.usersById[account.str()].name, std::string("Samwise Gamgee"));

  const std::string tooLong(AuthPolicy::nameMaxBytes + 1, 'x');
  CHECK_FALSE(h.service.updateName(account, tooLong).has_value());
  CHECK_EQ(h.repo.usersById[account.str()].name, std::string("Samwise Gamgee"));
  const std::string atCap(AuthPolicy::nameMaxBytes, 'y');
  std::optional<User> capped = h.service.updateName(account, atCap);
  REQUIRE(capped.has_value());
  CHECK_EQ(capped->name, atCap);
}

TEST(list_sessions_flags_the_callers_current_session) {
  Harness h;
  h.requestLink("sam@example.com");                                          // s1/d1
  AuthService::Completion done = completed(h.service.completeLink("s1"));                        // s2/d2
  const std::string current = done.signedIn->sessionSecret;
  const UserId account = done.signedIn->user.id;

  h.requestLink("sam@example.com");                                          // s3/d3
  const std::string other = completed(h.service.completeLink("s3")).signedIn->sessionSecret;    // s4/d4

  std::vector<SessionView> list = h.service.listSessions(account, h.service.digestOf(current));
  CHECK_EQ(list.size(), 2u);
  int currentCount = 0;
  for (const SessionView& v : list) if (v.current) ++currentCount;
  CHECK_EQ(currentCount, 1);
}

TEST(list_sessions_coalesces_a_zero_last_seen_to_the_created_time) {
  Harness h;
  h.requestLink("sam@example.com");                          // s1/d1
  AuthService::Completion done = completed(h.service.completeLink("s1"));        // s2/d2
  const std::string current = done.signedIn->sessionSecret;
  const UserId account = done.signedIn->user.id;

  const UnixMs createdAt = h.clock.now;
  h.repo.sessions["d2"].lastSeenMs = 0;

  std::vector<SessionView> list = h.service.listSessions(account, h.service.digestOf(current));
  REQUIRE_EQ(list.size(), 1u);
  CHECK_EQ(list[0].createdMs, createdAt);
  CHECK_EQ(list[0].lastSeenMs, createdAt);  // coalesced from 0 to the created time
  CHECK(list[0].current);
}

TEST(revalidate_heals_a_pre_migration_rows_user_agent_and_last_seen) {
  Harness h;
  h.requestLink("sam@example.com");                          // s1/d1
  AuthService::Completion done = completed(h.service.completeLink("s1"));        // s2/d2
  const std::string current = done.signedIn->sessionSecret;
  const UserId account = done.signedIn->user.id;

  h.repo.sessions["d2"].userAgent = "";  // blank UA, zero last_seen
  h.repo.sessions["d2"].lastSeenMs = 0;

  h.clock.now += 60'000;
  const UnixMs seenAt = h.clock.now;
  CHECK(h.service.revalidate(h.service.digestOf(current), SessionContext{"Firefox/128"}).has_value());

  std::vector<SessionView> list = h.service.listSessions(account, h.service.digestOf(current));
  REQUIRE_EQ(list.size(), 1u);
  CHECK_EQ(list[0].userAgent, std::string("Firefox/128"));
  CHECK_EQ(list[0].lastSeenMs, seenAt);
}

TEST(revoke_session_revokes_one_flags_the_current_and_404s_unknown) {
  Harness h;
  h.requestLink("sam@example.com");                                          // s1/d1
  AuthService::Completion done = completed(h.service.completeLink("s1"));                        // s2/d2
  const std::string current = done.signedIn->sessionSecret;
  const UserId account = done.signedIn->user.id;

  h.requestLink("sam@example.com");                                          // s3/d3
  const std::string other = completed(h.service.completeLink("s3")).signedIn->sessionSecret;    // s4/d4

  std::string currentId, otherId;
  for (const SessionView& v : h.service.listSessions(account, h.service.digestOf(current)))
    (v.current ? currentId : otherId) = v.id;
  CHECK_FALSE(currentId.empty());
  CHECK_FALSE(otherId.empty());

  CHECK(h.service.revokeSession(account, "sess-nope", h.service.digestOf(current)) == AuthService::RevokeOutcome::notFound);
  CHECK(h.revocations.digests.empty());

  CHECK(h.service.revokeSession(account, otherId, h.service.digestOf(current)) == AuthService::RevokeOutcome::revoked);
  CHECK_FALSE(h.service.revalidate(h.service.digestOf(other)).has_value());
  CHECK(h.service.revalidate(h.service.digestOf(current)).has_value());
  CHECK_EQ(h.revocations.digests, (std::vector<std::string>{"d4"}));

  CHECK(h.service.revokeSession(account, currentId, h.service.digestOf(current)) == AuthService::RevokeOutcome::revokedCurrent);
  CHECK_FALSE(h.service.revalidate(h.service.digestOf(current)).has_value());
  CHECK_EQ(h.repo.sessions.size(), 0u);
  CHECK_EQ(h.revocations.digests, (std::vector<std::string>{"d4", "d2"}));
}

TEST(revoke_session_of_another_account_is_not_found) {
  Harness h;
  h.requestLink("sam@example.com");                                          // s1/d1
  AuthService::Completion sam = completed(h.service.completeLink("s1"));                         // s2/d2
  const UserId account = sam.signedIn->user.id;

  h.requestLink("eve@example.com");                                          // s3/d3
  const std::string eveSession = completed(h.service.completeLink("s3")).signedIn->sessionSecret;  // s4/d4
  const UserId eve = h.repo.usersByEmail["eve@example.com"].id;
  const std::string eveId = h.service.listSessions(eve, h.service.digestOf(eveSession))[0].id;

  CHECK(h.service.revokeSession(account, eveId, h.service.digestOf(sam.signedIn->sessionSecret)) == AuthService::RevokeOutcome::notFound);
  CHECK(h.service.revalidate(h.service.digestOf(eveSession)).has_value());
  CHECK(h.revocations.digests.empty());
}

TEST(sign_out_everywhere_keeps_the_caller_current_and_drops_the_rest) {
  Harness h;
  h.requestLink("sam@example.com");                                          // s1/d1
  AuthService::Completion done = completed(h.service.completeLink("s1"));                        // s2/d2
  const std::string current = done.signedIn->sessionSecret;
  const UserId account = done.signedIn->user.id;

  h.requestLink("sam@example.com");                                          // s3/d3
  const std::string other = completed(h.service.completeLink("s3")).signedIn->sessionSecret;    // s4/d4
  CHECK_EQ(h.repo.sessions.size(), 2u);

  h.service.signOutEverywhere(account, h.service.digestOf(current));

  CHECK_EQ(h.repo.sessions.size(), 1u);
  CHECK(h.service.revalidate(h.service.digestOf(current)).has_value());
  CHECK_FALSE(h.service.revalidate(h.service.digestOf(other)).has_value());
  CHECK_EQ(h.revocations.digests, (std::vector<std::string>{"d4"}));
}

TEST(revalidate_refuses_a_session_whose_account_is_closed) {
  Harness h;
  h.requestLink("sam@example.com");
  AuthService::Completion done = completed(h.service.completeLink("s1"));
  const std::string session = done.signedIn->sessionSecret;  // s2/d2
  CHECK(h.service.revalidate(h.service.digestOf(session)).has_value());

  h.repo.setDeleted(done.signedIn->user.id, h.clock.now, closesAt(h.clock.now));  // the close stamped, its sessions left
  CHECK_FALSE(h.service.revalidate(h.service.digestOf(session)).has_value());
  CHECK_EQ(h.repo.sessions.size(), 1u);
}

TEST(close_account_revokes_every_session_and_api_key_and_a_sign_in_within_the_grace_brings_no_key_back) {
  Harness h;
  FakeMcpKeyRepository keyRows;
  h.repo.keys = &keyRows;
  McpKeyService keys{keyRows, h.tokens, h.clock};
  h.requestLink("sam@example.com");                                          // s1/d1
  AuthService::Completion first = completed(h.service.completeLink("s1"));                       // s2/d2
  const UserId account = first.signedIn->user.id;
  const std::string staleSession = first.signedIn->sessionSecret;

  h.requestLink("sam@example.com");                                          // s3/d3
  const std::string otherSession = completed(h.service.completeLink("s3")).signedIn->sessionSecret;  // s4/d4
  const MintedKey old = *keys.mint(account, "d4", "Laptop");                           // s5/d5

  const LegacyCloseResult closed = h.service.closeAccount(account);
  CHECK_EQ(closed.closesAt, h.clock.now + AuthPolicy::closeGraceMs);
  CHECK_EQ(closed.revoked.sessions, (std::vector<std::string>{"d2", "d4"}));
  CHECK_EQ(closed.revoked.keys, std::size_t{1});
  CHECK_EQ(h.repo.sessions.size(), 0u);
  CHECK_FALSE(h.service.revalidate(h.service.digestOf(staleSession)).has_value());
  CHECK_FALSE(h.service.revalidate(h.service.digestOf(otherSession)).has_value());
  CHECK_FALSE(keys.resolveKey(old.token).has_value());
  CHECK(h.repo.usersById[account.str()].deletedAt.has_value());
  CHECK_EQ(h.revocations.digests, (std::vector<std::string>{"d2", "d4"}));

  h.clock.now += 1000;
  h.requestLink("sam@example.com");                                          // s6/d6
  const AuthService::Completion restored = completed(h.service.completeLink("s6"));               // s7/d7
  REQUIRE(restored.signedIn.has_value());
  CHECK_EQ(restored.signedIn->user.id, account);
  CHECK_FALSE(h.repo.usersById[account.str()].deletedAt.has_value());
  CHECK_FALSE(keys.resolveKey(old.token).has_value());
  CHECK(keys.list(account).empty());
  const MintedKey fresh = *keys.mint(account, "d7", "Desktop");                        // s8/d8
  const std::optional<ToolCaller> caller = keys.resolveKey(fresh.token);
  REQUIRE(caller.has_value());
  CHECK_EQ(caller->user, account);
}

TEST(a_within_grace_magic_link_sign_in_revives_the_account_and_reissues_a_session) {
  Harness h;
  h.requestLink("sam@example.com");                                          // s1/d1
  const UserId account = completed(h.service.completeLink("s1")).signedIn->user.id;             // s2/d2
  h.service.closeAccount(account);
  CHECK(h.repo.usersById[account.str()].deletedAt.has_value());

  h.clock.now += 24ull * 60 * 60 * 1000;
  h.requestLink("sam@example.com");                                          // s3/d3
  AuthService::Completion revived = completed(h.service.completeLink("s3"));                     // s4/d4
  CHECK(revived.verdict == LinkVerdict::valid);
  REQUIRE(revived.signedIn.has_value());
  CHECK_EQ(revived.signedIn->user.id.str(), account.str());
  REQUIRE_EQ(h.repo.usersById.size(), 1u);
  CHECK_FALSE(h.repo.usersById[account.str()].deletedAt.has_value());
  CHECK_FALSE(revived.signedIn->user.deletedAt.has_value());

  std::optional<LiveSession> back = h.service.revalidate(h.service.digestOf(revived.signedIn->sessionSecret));
  REQUIRE(back.has_value());
  CHECK_EQ(back->user.email.value, std::string("sam@example.com"));
}

TEST(the_last_millisecond_of_the_grace_revives_and_the_next_one_erases_the_account) {
  Harness h;
  h.requestLink("sam@example.com");                                          // s1/d1
  const UserId lastChance = completed(h.service.completeLink("s1")).signedIn->user.id;          // s2/d2
  const UnixMs closedAt = h.clock.now;
  h.service.closeAccount(lastChance);

  h.clock.now = closesAt(closedAt) - 1;
  h.requestLink("sam@example.com");                                          // s3/d3
  CHECK_EQ(completed(h.service.completeLink("s3")).signedIn->user.id.str(), lastChance.str());   // s4/d4
  CHECK(h.repo.erased.empty());

  h.service.closeAccount(lastChance);
  const UnixMs closedAgain = h.clock.now;
  h.clock.now = closesAt(closedAgain);
  h.requestLink("sam@example.com");                                          // s5/d5
  AuthService::Completion fresh = completed(h.service.completeLink("s5"));                       // s6/d6
  REQUIRE(fresh.signedIn.has_value());
  CHECK(fresh.signedIn->user.id.str() != lastChance.str());
  CHECK_FALSE(fresh.signedIn->user.deletedAt.has_value());
  CHECK_EQ(h.repo.erased, (std::vector<std::string>{lastChance.str()}));
  CHECK_EQ(h.repo.usersById.size(), 1u);
}

TEST(a_close_from_before_closes_at_existed_is_never_final_and_any_sign_in_brings_it_back) {
  Harness h;
  h.requestLink("sam@example.com");                                          // s1/d1
  const UserId closed = completed(h.service.completeLink("s1")).signedIn->user.id;              // s2/d2
  h.repo.setDeleted(closed, h.clock.now);  // closed under the old promise: no instant it turns final

  h.clock.now += 10 * AuthPolicy::closeGraceMs;
  CHECK_EQ(h.service.eraseFinalCloses(100), 0);
  h.requestLink("sam@example.com");                                          // s3/d3
  CHECK_EQ(completed(h.service.completeLink("s3")).signedIn->user.id.str(), closed.str());       // s4/d4
  CHECK_FALSE(h.repo.usersById.at(closed.str()).deletedAt.has_value());
  CHECK(h.repo.erased.empty());
}

TEST(a_code_sign_in_past_the_grace_starts_a_new_account_on_the_same_address) {
  Harness h;
  h.requestCode("sam@example.com");
  const UserId closed = completed(h.service.completeCode("sam@example.com", h.lastCode())).signedIn->user.id;
  h.service.closeAccount(closed);

  h.clock.now += AuthPolicy::closeGraceMs + 24ull * 60 * 60 * 1000;
  h.requestCode("sam@example.com");
  AuthService::CodeCompletion fresh = completed(h.service.completeCode("sam@example.com", h.lastCode()));
  CHECK(fresh.verdict == CodeVerdict::valid);
  REQUIRE(fresh.signedIn.has_value());
  CHECK(fresh.signedIn->user.id.str() != closed.str());
  CHECK_EQ(fresh.signedIn->user.email.value, std::string("sam@example.com"));
  CHECK_EQ(h.repo.erased, (std::vector<std::string>{closed.str()}));
  CHECK(h.service.revalidate(h.service.digestOf(fresh.signedIn->sessionSecret)).has_value());
}

TEST(a_bound_door_past_the_grace_opens_a_new_account_and_binds_itself_to_it) {
  Harness h;
  const UserId closed = completed(h.service.completeProvider(googleId("g-1", "sam@example.com")))->signedIn.user.id;
  h.service.closeAccount(closed);

  h.clock.now += AuthPolicy::closeGraceMs;
  std::optional<AuthService::ProviderSignIn> fresh = completed(h.service.completeProvider(googleId("g-1", "sam@example.com")));
  REQUIRE(fresh.has_value());
  CHECK(fresh->created);
  CHECK(fresh->signedIn.user.id.str() != closed.str());
  CHECK_EQ(h.repo.findIdentity(Provider::google, "g-1"), std::optional<UserId>{fresh->signedIn.user.id});
  CHECK_EQ(h.repo.erased, (std::vector<std::string>{closed.str()}));
}

TEST(apple_past_the_grace_finds_no_account_and_hands_back_a_ticket) {
  Harness h;
  const ProviderIdentity apple{Provider::apple, "a-1", Email{"sam@example.com"}, "Sam", true, false};
  const AuthService::AppleCreation created = completed(h.service.createApple(completed(h.service.beginApple(apple)).ticket));
  REQUIRE(created.signIn.has_value());
  const UserId closed = created.signIn->signedIn.user.id;
  h.service.closeAccount(closed);

  h.clock.now += AuthPolicy::closeGraceMs;
  const AuthService::AppleStart start = completed(h.service.beginApple(apple));
  CHECK_FALSE(start.signIn.has_value());
  CHECK_FALSE(start.ticket.empty());
  CHECK_EQ(h.repo.erased, (std::vector<std::string>{closed.str()}));
}

TEST(a_sign_in_that_meets_an_owed_erasure_is_refused_and_spends_nothing_it_came_with) {
  Harness h;
  const UserId closed = completed(h.service.completeProvider(googleId("g-1", "sam@example.com")))->signedIn.user.id;
  const UserId phone = completed(h.service.completeProvider(appleId("a-2", kRelay)))->signedIn.user.id;
  h.service.closeAccount(closed);
  h.clock.now += AuthPolicy::closeGraceMs;
  h.repo.erasureOwed = true;

  h.requestCode("sam@example.com");
  const std::string code = h.lastCode();
  CHECK(std::holds_alternative<AuthService::AccountErasing>(h.service.completeCode("sam@example.com", code)));
  CHECK(h.repo.findLiveCode(Email{"sam@example.com"}, h.clock.now, AuthPolicy::maxCodeAttempts).has_value());

  h.requestLink("sam@example.com");
  const std::string link = h.lastLinkSecret();
  CHECK(std::holds_alternative<AuthService::AccountErasing>(h.service.completeLink(link)));
  CHECK(h.service.linkAccount(phone, link).outcome == AuthService::LinkOutcome::erasing);
  CHECK_FALSE(h.repo.findLink(h.service.digestOf(link))->consumed);

  CHECK(std::holds_alternative<AuthService::AccountErasing>(h.service.completeProvider(googleId("g-1", "sam@example.com"))));
  CHECK(std::holds_alternative<AuthService::AccountErasing>(h.service.beginApple(appleId("a-1", "sam@example.com"))));
  CHECK(h.repo.findUserById(closed).has_value());
  CHECK(h.repo.erased.empty());

  h.repo.erasureOwed = false;
  const AuthService::Completion signedIn = completed(h.service.completeLink(link));
  REQUIRE(signedIn.signedIn.has_value());
  CHECK(signedIn.signedIn->user.id.str() != closed.str());
  CHECK_EQ(h.repo.erased, (std::vector<std::string>{closed.str()}));
}

// The sweep's clock read the close final and this sign-in's did not: the erasure is owed by the time it would revive.
TEST(a_sign_in_late_to_a_final_close_is_refused_as_one_that_meets_it_and_spends_nothing_it_came_with) {
  Harness h;
  const UserId closed = completed(h.service.completeProvider(googleId("g-1", "sam@example.com")))->signedIn.user.id;
  const UserId phone = completed(h.service.completeProvider(appleId("a-2", kRelay)))->signedIn.user.id;
  h.service.closeAccount(closed);
  h.clock.now += AuthPolicy::closeGraceMs;
  h.repo.erasureOwed = true;
  CHECK_EQ(h.service.eraseFinalCloses(100), 0);
  h.clock.now -= 1;

  h.requestCode("sam@example.com");
  const std::string code = h.lastCode();
  const std::string ticket = completed(h.service.beginApple(appleId("a-3", "new@example.com"))).ticket;
  CHECK(std::holds_alternative<AuthService::AccountErasing>(h.service.completeCode("sam@example.com", code)));
  CHECK(std::holds_alternative<AuthService::AccountErasing>(h.service.completeCode("sam@example.com", code, {}, ticket)));
  CHECK(h.repo.findLiveCode(Email{"sam@example.com"}, h.clock.now, AuthPolicy::maxCodeAttempts).has_value());
  CHECK(h.repo.findAppleTicket(h.service.digestOf(ticket), h.clock.now).has_value());

  h.requestLink("sam@example.com");
  const std::string link = h.lastLinkSecret();
  CHECK(std::holds_alternative<AuthService::AccountErasing>(h.service.completeLink(link)));
  CHECK(h.service.linkAccount(phone, link).outcome == AuthService::LinkOutcome::erasing);
  CHECK_FALSE(h.repo.findLink(h.service.digestOf(link))->consumed);

  CHECK(std::holds_alternative<AuthService::AccountErasing>(h.service.completeProvider(googleId("g-1", "sam@example.com"))));
  CHECK(std::holds_alternative<AuthService::AccountErasing>(h.service.completeProvider(googleId("g-2", "sam@example.com"))));
  CHECK(std::holds_alternative<AuthService::AccountErasing>(h.service.beginApple(appleId("a-1", "sam@example.com"))));
  CHECK(h.repo.findUserById(closed)->deletedAt.has_value());
  CHECK_FALSE(h.repo.findIdentity(Provider::google, "g-2").has_value());

  h.clock.now += 1;
  h.repo.erasureOwed = false;
  const AuthService::Completion signedIn = completed(h.service.completeLink(link));
  REQUIRE(signedIn.signedIn.has_value());
  CHECK(signedIn.signedIn->user.id.str() != closed.str());
  CHECK_EQ(h.repo.erased, (std::vector<std::string>{closed.str()}));
}

TEST(erasing_final_closes_takes_only_closes_past_their_grace_oldest_first_and_within_the_limit) {
  Harness h;
  const UserId oldest = h.repo.createUser(Email{"oldest@example.com"}, "").id;
  const UserId older = h.repo.createUser(Email{"older@example.com"}, "").id;
  const UserId recent = h.repo.createUser(Email{"recent@example.com"}, "").id;
  const UserId open = h.repo.createUser(Email{"open@example.com"}, "").id;
  h.service.closeAccount(oldest);
  h.clock.now += 60'000;
  h.service.closeAccount(older);
  h.clock.now += AuthPolicy::closeGraceMs - 60'000;
  h.service.closeAccount(recent);

  CHECK_EQ(h.service.eraseFinalCloses(1), 1);
  CHECK_EQ(h.repo.erased, (std::vector<std::string>{oldest.str()}));
  CHECK_EQ(h.service.eraseFinalCloses(100), 0);   // older's grace has a minute to run

  h.clock.now += 60'000;
  CHECK_EQ(h.service.eraseFinalCloses(100), 1);
  CHECK_EQ(h.repo.erased, (std::vector<std::string>{oldest.str(), older.str()}));
  CHECK(h.repo.usersById.count(recent.str()) == 1);
  CHECK(h.repo.usersById.count(open.str()) == 1);
}

TEST(an_account_that_will_not_erase_is_reported_once_and_holds_back_no_other) {
  struct StuckRepo : FakeAuthRepository {
    std::string stuck;
    bool eraseAccount(const UserId& userId, UnixMs now) override {
      if (userId.str() == stuck) throw std::runtime_error("PRIVATE stuck@example.com");
      return FakeAuthRepository::eraseAccount(userId, now);
    }
  } repo;
  struct Reporter : FailureReporter {
    std::vector<std::string> writes;
    void report(const std::string&, const std::string&, const std::string&) override {}
    void reportWrite(const std::string& operation, const std::string& product, const std::string& door,
                     const std::string& outcome, const std::string&, const std::string&) override {
      writes.push_back(operation + " " + product + " " + door + " " + outcome);
    }
  };
  FakeEmail email;
  FakeTokens tokens;
  FakeClock clock;
  FakeAccountFootprint footprint;
  FakeSessionRevocations revocations;
  AuthService service{repo, email, tokens, clock, footprint, revocations, "https://windmill.works"};
  const UserId stuck = repo.createUser(Email{"stuck@example.com"}, "").id;
  const UserId gone = repo.createUser(Email{"gone@example.com"}, "").id;
  repo.stuck = stuck.str();
  service.closeAccount(stuck);
  clock.now += 1;
  service.closeAccount(gone);
  clock.now += AuthPolicy::closeGraceMs;

  auto reporter = std::make_shared<Reporter>();
  std::vector<WriteCompletion> completions;
  installWriteReporter(reporter);
  installWriteSink([&](const WriteCompletion& completion) { completions.push_back(completion); });
  const int erased = service.eraseFinalCloses(100);
  installWriteSink({});
  installWriteReporter({});

  CHECK_EQ(erased, 1);
  CHECK_EQ(repo.erased, (std::vector<std::string>{gone.str()}));
  CHECK_EQ(reporter->writes, (std::vector<std::string>{"auth.account.erase platform background failed"}));
  REQUIRE_EQ(completions.size(), 2u);
  CHECK_EQ(completions[0].operation + " " + completions[0].door + " " + completions[0].outcome,
           std::string("auth.account.erase background failed"));
  CHECK_EQ(completions[1].operation + " " + completions[1].door + " " + completions[1].outcome,
           std::string("auth.account.erase background ok"));
  CHECK(completions[1].severity == WriteSeverity::info);
}

// ── The code door: the same mint, typed instead of tapped ─────────────────────────────────────

TEST(every_mint_stores_both_credentials_on_one_row) {
  Harness h;
  CHECK(h.requestLink("sam@example.com") == AuthService::RequestResult::sent);

  REQUIRE_EQ(h.repo.links.size(), 1u);
  CHECK_EQ(h.repo.links["d1"].codeDigest, std::string("d00001"));  // digestOf("100001")
  CHECK_EQ(h.repo.links["d1"].attempts, 0);
  CHECK_EQ(h.email.sent.back().templateId, std::string("magic-link"));
  CHECK_EQ(h.email.sent.back().code, std::string(""));
  AuthService::CodeCompletion done = completed(h.service.completeCode("sam@example.com", "100001"));
  CHECK(done.verdict == CodeVerdict::valid);
  REQUIRE(done.signedIn.has_value());
  CHECK_EQ(done.signedIn->user.email.value, std::string("sam@example.com"));
}

TEST(the_app_door_mails_the_code_and_any_other_door_mails_the_link) {
  Harness h;
  CHECK(h.requestCode("sam@example.com") == AuthService::RequestResult::sent);
  CHECK_EQ(h.email.sent.back().templateId, std::string("magic-code"));
  CHECK_EQ(h.email.sent.back().to.value, std::string("sam@example.com"));
  CHECK_EQ(h.email.sent.back().code, std::string("100001"));
  CHECK_EQ(h.email.sent.back().url, std::string(""));

  CHECK(h.requestLink("sam@example.com") == AuthService::RequestResult::sent);
  CHECK_EQ(h.email.sent.back().templateId, std::string("magic-link"));
  CHECK(h.requestLink("sam@example.com", "", std::nullopt, "toaster") ==
        AuthService::RequestResult::sent);
  CHECK_EQ(h.email.sent.back().templateId, std::string("magic-link"));
}

TEST(complete_code_signs_in_through_the_same_tail_and_burns_the_links_row) {
  Harness h;
  h.requestCode("sam@example.com");  // token s1/d1 + code 100001

  AuthService::CodeCompletion done = completed(h.service.completeCode("sam@example.com", h.lastCode()));
  CHECK(done.verdict == CodeVerdict::valid);
  REQUIRE(done.signedIn.has_value());
  CHECK_EQ(done.signedIn->user.email.value, std::string("sam@example.com"));
  CHECK_EQ(done.signedIn->user.name, std::string("sam"));
  CHECK_EQ(done.signedIn->sessionSecret, std::string("s2"));
  std::optional<StoredSession> session = h.repo.findSession("d2");
  REQUIRE(session.has_value());
  CHECK_EQ(session->user.str(), done.signedIn->user.id.str());
  CHECK_EQ(session->expiresAt, h.clock.now + AuthPolicy::sessionLifetimeMs);

  CHECK(completed(h.service.completeCode("sam@example.com", h.lastCode())).verdict == CodeVerdict::noLiveCode);
  CHECK(completed(h.service.completeLink("s1")).verdict == LinkVerdict::alreadyUsed);
}

TEST(spending_the_link_kills_its_code_twin) {
  Harness h;
  h.requestCode("sam@example.com");
  CHECK(completed(h.service.completeLink("s1")).verdict == LinkVerdict::valid);
  CHECK(completed(h.service.completeCode("sam@example.com", "100001")).verdict == CodeVerdict::noLiveCode);
}

TEST(complete_code_spends_an_attempt_only_on_a_wrong_guess_against_a_live_row) {
  Harness h;
  h.requestCode("sam@example.com");

  CHECK(completed(h.service.completeCode("sam@example.com", "999999")).verdict == CodeVerdict::wrongCode);
  CHECK_EQ(h.repo.links["d1"].attempts, 1);
  CHECK(completed(h.service.completeCode("nobody@example.com", "100001")).verdict == CodeVerdict::noLiveCode);
  CHECK(completed(h.service.completeCode("sam@example", "100001")).verdict == CodeVerdict::noLiveCode);
  CHECK_EQ(h.repo.links["d1"].attempts, 1);

  h.clock.now += AuthPolicy::linkLifetimeMs;
  CHECK(completed(h.service.completeCode("sam@example.com", "100001")).verdict == CodeVerdict::noLiveCode);
  CHECK_EQ(h.repo.links["d1"].attempts, 1);
  CHECK_EQ(h.repo.sessions.size(), 0u);
}

TEST(the_guess_before_the_cap_can_still_be_the_right_one) {
  Harness h;
  h.requestCode("sam@example.com");
  for (int guess = 0; guess < AuthPolicy::maxCodeAttempts - 1; ++guess)
    CHECK(completed(h.service.completeCode("sam@example.com", "999999")).verdict == CodeVerdict::wrongCode);

  CHECK(completed(h.service.completeCode("sam@example.com", h.lastCode())).verdict == CodeVerdict::valid);
}

TEST(five_wrong_guesses_kill_the_code_even_for_the_right_one) {
  Harness h;
  h.requestCode("sam@example.com");
  const std::string code = h.lastCode();
  for (int guess = 0; guess < AuthPolicy::maxCodeAttempts; ++guess)
    CHECK(completed(h.service.completeCode("sam@example.com", "999999")).verdict == CodeVerdict::wrongCode);
  CHECK_EQ(h.repo.links["d1"].attempts, AuthPolicy::maxCodeAttempts);

  CHECK(completed(h.service.completeCode("sam@example.com", code)).verdict == CodeVerdict::noLiveCode);
  CHECK_EQ(h.repo.links["d1"].attempts, AuthPolicy::maxCodeAttempts);
  CHECK_EQ(h.repo.sessions.size(), 0u);

  h.clock.now += 1;
  h.requestCode("sam@example.com");
  CHECK(completed(h.service.completeCode("sam@example.com", h.lastCode())).verdict == CodeVerdict::valid);
}

TEST(racing_wrong_guesses_can_never_push_attempts_past_the_cap) {
  Harness h;
  h.requestCode("sam@example.com");
  for (int guess = 0; guess < AuthPolicy::maxCodeAttempts - 1; ++guess)
    CHECK(completed(h.service.completeCode("sam@example.com", "999999")).verdict == CodeVerdict::wrongCode);

  CHECK(h.repo.findLiveCode(Email{"sam@example.com"}, h.clock.now, AuthPolicy::maxCodeAttempts)
            .has_value());
  CHECK(h.repo.findLiveCode(Email{"sam@example.com"}, h.clock.now, AuthPolicy::maxCodeAttempts)
            .has_value());
  CHECK_EQ(h.repo.spendCodeAttempt("d1", AuthPolicy::maxCodeAttempts), AuthPolicy::maxCodeAttempts);
  CHECK_EQ(h.repo.spendCodeAttempt("d1", AuthPolicy::maxCodeAttempts), 0);
  CHECK_EQ(h.repo.links["d1"].attempts, AuthPolicy::maxCodeAttempts);
}

TEST(a_resend_supersedes_the_code_before_it) {
  Harness h;
  h.requestCode("sam@example.com");  // code 100001 on row d1
  const std::string oldCode = h.lastCode();
  h.clock.now += 1'000;
  h.requestCode("sam@example.com");  // code 100002 on row d2

  CHECK(completed(h.service.completeCode("sam@example.com", oldCode)).verdict == CodeVerdict::wrongCode);
  CHECK_EQ(h.repo.links["d2"].attempts, 1);
  CHECK_EQ(h.repo.links["d1"].attempts, 0);

  CHECK(completed(h.service.completeCode("sam@example.com", h.lastCode())).verdict == CodeVerdict::valid);
}

TEST(complete_code_loses_the_race_when_a_concurrent_verify_already_spent_the_row) {
  struct LostRaceRepo : FakeAuthRepository {
    bool consumeLink(const std::string&, UnixMs) override { return false; }
  } repo;
  FakeEmail email;
  FakeTokens tokens;
  FakeClock clock;
  FakeAccountFootprint footprint;
  FakeSessionRevocations revocations;
  AuthService service{repo, email, tokens, clock, footprint, revocations, "https://windmill.works"};
  repo.insertLink("d1", "d83201", Email{"sam@example.com"}, clock.now,
                  clock.now + AuthPolicy::linkLifetimeMs, "");

  AuthService::CodeCompletion done = completed(service.completeCode("sam@example.com", "483201"));
  CHECK(done.verdict == CodeVerdict::noLiveCode);
  CHECK_FALSE(done.signedIn.has_value());
  CHECK_EQ(repo.sessions.size(), 0u);
  CHECK_EQ(repo.usersById.size(), 0u);
}

TEST(a_within_grace_code_sign_in_revives_the_account) {
  Harness h;
  h.requestLink("sam@example.com");                                        // s1/d1
  const UserId account = completed(h.service.completeLink("s1")).signedIn->user.id;   // s2/d2
  h.service.closeAccount(account);
  CHECK(h.repo.usersById[account.str()].deletedAt.has_value());

  h.clock.now += 24ull * 60 * 60 * 1000;  // a day into the 30-day grace
  h.requestCode("sam@example.com");
  AuthService::CodeCompletion revived = completed(h.service.completeCode("sam@example.com", h.lastCode()));
  CHECK(revived.verdict == CodeVerdict::valid);
  REQUIRE(revived.signedIn.has_value());
  CHECK_EQ(revived.signedIn->user.id.str(), account.str());
  CHECK_FALSE(revived.signedIn->user.deletedAt.has_value());
  CHECK_FALSE(h.repo.usersById[account.str()].deletedAt.has_value());
  CHECK(h.service.revalidate(h.service.digestOf(revived.signedIn->sessionSecret)).has_value());
}

TEST(the_code_door_spends_the_same_per_email_budget_as_the_link_door) {
  Harness h;
  for (int i = 0; i < AuthPolicy::maxLinksPerWindow; ++i)
    CHECK(h.requestCode("sam@example.com") == AuthService::RequestResult::sent);
  CHECK(h.requestCode("sam@example.com") == AuthService::RequestResult::rateLimited);
  CHECK(h.requestLink("sam@example.com") == AuthService::RequestResult::rateLimited);
}

TEST(a_pending_fork_rides_the_row_whichever_credential_spends_it) {
  Harness h;
  CHECK(h.requestLink("sam@example.com", "t_source", std::nullopt, "app") ==
        AuthService::RequestResult::sent);
  CHECK_EQ(h.email.sent.back().templateId, std::string("magic-code"));

  AuthService::CodeCompletion done = completed(h.service.completeCode("sam@example.com", h.lastCode()));
  CHECK(done.verdict == CodeVerdict::valid);
  CHECK_EQ(done.forkSource, std::string("t_source"));
  CHECK_EQ(h.repo.followedForks, (std::vector<std::string>{"u1 t_source"}));
}

namespace {
// AuthService telling a real LiveSessions: every live connection opened on a session, and each digest whose connection
// closed, in order. `Repo` lets a case stand in for the store.
template <typename Repo = FakeAuthRepository>
struct LiveHarness {
  Repo repo;
  FakeEmail email;
  FakeTokens tokens;
  FakeClock clock;
  FakeAccountFootprint footprint;
  LiveSessions live;
  AuthService service{repo, email, tokens, clock, footprint, live, "https://windmill.works"};
  std::vector<std::string> closed;

  // The session `secret` of `account`, with a live connection opened on it.
  void connect(const UserId& account, const std::string& secret) {
    const std::string digest = tokens.digestOf(secret);
    repo.insertSession(digest, account, clock.now + 1'000'000, "", clock.now);
    live.enter({digest}, clock.now, [this, digest] { closed.push_back(digest); });
  }
};
}

TEST(signing_out_closes_the_session_s_live_connections_before_it_returns) {
  LiveHarness<> h;
  const UserId sam = h.repo.createUser(Email{"sam@example.com"}, "sam").id;
  h.connect(sam, "s-web");
  h.connect(sam, "s-phone");
  h.service.signOut(h.service.digestOf("s-web"));
  CHECK_EQ(h.closed, (std::vector<std::string>{"d-web"}));
}

TEST(revoking_a_session_closes_its_live_connections_before_it_returns) {
  LiveHarness<> h;
  const UserId sam = h.repo.createUser(Email{"sam@example.com"}, "sam").id;
  h.connect(sam, "s-web");
  h.connect(sam, "s-phone");
  CHECK(h.service.revokeSession(sam, h.repo.sessions["d-phone"].id, h.service.digestOf("s-web")) == AuthService::RevokeOutcome::revoked);
  CHECK_EQ(h.closed, (std::vector<std::string>{"d-phone"}));
}

TEST(signing_out_everywhere_closes_every_other_session_s_live_connections_before_it_returns) {
  LiveHarness<> h;
  const UserId sam = h.repo.createUser(Email{"sam@example.com"}, "sam").id;
  const UserId eve = h.repo.createUser(Email{"eve@example.com"}, "eve").id;
  h.connect(sam, "s-web");
  h.connect(sam, "s-phone");
  h.connect(sam, "s-tablet");
  h.connect(eve, "s-eve");
  h.service.signOutEverywhere(sam, h.service.digestOf("s-web"));
  CHECK_EQ(h.closed, (std::vector<std::string>{"d-phone", "d-tablet"}));
}

TEST(closing_an_account_closes_every_live_connection_its_sessions_opened_before_it_returns) {
  LiveHarness<> h;
  const UserId sam = h.repo.createUser(Email{"sam@example.com"}, "sam").id;
  const UserId eve = h.repo.createUser(Email{"eve@example.com"}, "eve").id;
  h.connect(sam, "s-web");
  h.connect(sam, "s-phone");
  h.connect(eve, "s-eve");
  h.service.closeAccount(sam);
  CHECK_EQ(h.closed, (std::vector<std::string>{"d-web", "d-phone"}));
}

TEST(folding_an_account_closes_every_live_connection_its_sessions_opened) {
  LiveHarness<FakeAuthRepository> h;
  const UserId phone = h.repo.createUser(Email{"relay@privaterelay.appleid.com"}, "phone").id;
  h.connect(phone, "s-phone");
  h.service.requestLink("sam@example.com", "", std::nullopt, "", [](AuthService::RequestResult) {});  // s1/d1

  CHECK(h.service.linkAccount(phone, "s1").outcome == AuthService::LinkOutcome::linked);

  CHECK_EQ(h.closed, (std::vector<std::string>{"d-phone"}));
}
