#include "platform/application/OAuthService.h"

#include "test/platform/Fakes.h"
#include "test/testing.h"

using namespace wm;
using wm::fake::FakeOAuthRepository;

namespace {
const std::string kRedirect = "https://app.example/cb";
}

TEST(oauth_full_authorization_code_flow_with_pkce) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  const std::string verifier = "the-code-verifier";
  const std::string challenge = tokens.s256Challenge(verifier);

  std::optional<OAuthClient> client = svc.registerClient({kRedirect}, "Claude").client;
  REQUIRE(client.has_value());
  CHECK(svc.checkAuthorize(client->clientId, kRedirect, challenge, "S256").error == OAuthService::AuthorizeError::ok);

  std::string code = svc.issueCode(client->clientId, kRedirect, challenge, *fake::mcpResource().grantedScope("gym:read"), UserId{"u1"}, "session");
  OAuthService::TokenResult granted = svc.exchangeCode(code, client->clientId, kRedirect, verifier);
  CHECK(granted.error == OAuthService::GrantError::ok);
  REQUIRE(granted.tokens.has_value());

  const std::optional<ActingToken> used = svc.useAccessToken(granted.tokens->accessToken);
  REQUIRE(used.has_value());
  CHECK_EQ(used->token.user, UserId{"u1"});
  CHECK_EQ(used->token.clientId, client->clientId);
  CHECK_EQ(used->clientName, std::string("Claude"));

  CHECK(svc.exchangeCode(code, client->clientId, kRedirect, verifier).error ==
        OAuthService::GrantError::invalidGrant);

  OAuthService::TokenResult rotated = svc.refresh(granted.tokens->refreshToken, client->clientId);
  CHECK(rotated.error == OAuthService::GrantError::ok);
  CHECK(svc.useAccessToken(rotated.tokens->accessToken).has_value());
  CHECK(svc.refresh(granted.tokens->refreshToken, client->clientId).error == OAuthService::GrantError::invalidGrant);
}

TEST(oauth_a_token_whose_client_row_is_gone_still_serves_under_an_empty_name) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());
  const std::string verifier = "the-code-verifier";
  std::optional<OAuthClient> client = svc.registerClient({kRedirect}, "Claude").client;
  REQUIRE(client.has_value());
  std::string code = svc.issueCode(client->clientId, kRedirect, tokens.s256Challenge(verifier),
                                   *fake::mcpResource().grantedScope("gym:read"), UserId{"u1"}, "session");
  OAuthService::TokenResult granted = svc.exchangeCode(code, client->clientId, kRedirect, verifier);
  REQUIRE(granted.tokens.has_value());

  repo.clients.erase(client->clientId);
  const std::optional<ActingToken> used = svc.useAccessToken(granted.tokens->accessToken);

  REQUIRE(used.has_value());
  CHECK_EQ(used->token.user, UserId{"u1"});
  CHECK_EQ(used->token.clientId, client->clientId);
  CHECK_EQ(used->clientName, std::string(""));
}

TEST(oauth_token_exchange_rejects_wrong_pkce_verifier) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  std::optional<OAuthClient> client = svc.registerClient({kRedirect}, "Claude").client;
  std::string code = svc.issueCode(client->clientId, kRedirect, tokens.s256Challenge("right"), *fake::mcpResource().grantedScope("gym:read"), UserId{"u1"}, "session");
  CHECK(svc.exchangeCode(code, client->clientId, kRedirect, "wrong").error ==
        OAuthService::GrantError::pkceMismatch);
}

TEST(oauth_rejects_a_redirect_the_code_was_not_issued_for) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  std::optional<OAuthClient> client = svc.registerClient({kRedirect}, "Claude").client;
  const std::string verifier = "v";
  const std::string challenge = tokens.s256Challenge(verifier);

  std::string code = svc.issueCode(client->clientId, kRedirect, challenge, *fake::mcpResource().grantedScope("gym:read"), UserId{"u1"}, "session");
  CHECK(svc.exchangeCode(code, client->clientId, "https://app.example/other", verifier).error ==
        OAuthService::GrantError::badRedirect);
}

TEST(oauth_registration_and_authorize_guards) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  CHECK_FALSE(svc.registerClient({"http://evil.example/cb"}, "x").client.has_value());  // non-loopback http
  CHECK_FALSE(svc.registerClient({}, "x").client.has_value());                          // no redirect uris

  std::optional<OAuthClient> client = svc.registerClient({kRedirect}, "ok").client;
  REQUIRE(client.has_value());
  CHECK(svc.checkAuthorize("nope", kRedirect, "c", "S256").error == OAuthService::AuthorizeError::unknownClient);
  CHECK(svc.checkAuthorize(client->clientId, "https://other/cb", "c", "S256").error == OAuthService::AuthorizeError::badRedirect);
  CHECK(svc.checkAuthorize(client->clientId, kRedirect, "c", "plain").error == OAuthService::AuthorizeError::unsupportedChallenge);
}

TEST(oauth_grant_is_recorded_on_exchange_and_listed_with_the_client_name) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  const std::string verifier = "v";
  const std::string challenge = tokens.s256Challenge(verifier);
  std::optional<OAuthClient> client = svc.registerClient({kRedirect}, "Claude").client;

  const UnixMs grantedAt = clock.now;
  std::string code = svc.issueCode(client->clientId, kRedirect, challenge, *fake::mcpResource().grantedScope("gym:read"), UserId{"u1"}, "session");
  CHECK(svc.exchangeCode(code, client->clientId, kRedirect, verifier).error == OAuthService::GrantError::ok);

  std::vector<GrantView> grants = svc.listGrants(UserId{"u1"});
  REQUIRE_EQ(grants.size(), 1u);
  CHECK_EQ(grants[0].clientId, client->clientId);
  CHECK_EQ(grants[0].clientName, std::string("Claude"));
  CHECK_EQ(grants[0].grantedMs, grantedAt);
  CHECK_EQ(grants[0].lastUsedMs, grantedAt);

  CHECK_EQ(svc.listGrants(UserId{"u2"}).size(), 0u);
}

TEST(oauth_grant_date_is_stable_across_refresh_rotation_and_last_used_advances) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  const std::string verifier = "v";
  const std::string challenge = tokens.s256Challenge(verifier);
  std::optional<OAuthClient> client = svc.registerClient({kRedirect}, "Claude").client;

  const UnixMs grantedAt = clock.now;
  std::string code = svc.issueCode(client->clientId, kRedirect, challenge, *fake::mcpResource().grantedScope("gym:read"), UserId{"u1"}, "session");
  OAuthService::TokenResult granted = svc.exchangeCode(code, client->clientId, kRedirect, verifier);

  CHECK(svc.useAccessToken(granted.tokens->accessToken).has_value());
  CHECK_EQ(svc.listGrants(UserId{"u1"})[0].lastUsedMs, grantedAt);

  clock.now += OAuthPolicy::grantTouchThrottleMs + 1;
  const UnixMs usedAt = clock.now;
  OAuthService::TokenResult rotated = svc.refresh(granted.tokens->refreshToken, client->clientId);
  CHECK(rotated.error == OAuthService::GrantError::ok);

  CHECK(svc.useAccessToken(rotated.tokens->accessToken).has_value());
  std::vector<GrantView> grants = svc.listGrants(UserId{"u1"});
  REQUIRE_EQ(grants.size(), 1u);
  CHECK_EQ(grants[0].grantedMs, grantedAt);
  CHECK_EQ(grants[0].lastUsedMs, usedAt);
}

TEST(oauth_disconnect_drops_the_grant_and_kills_the_token) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  const std::string verifier = "v";
  const std::string challenge = tokens.s256Challenge(verifier);
  std::optional<OAuthClient> client = svc.registerClient({kRedirect}, "Claude").client;
  std::string code = svc.issueCode(client->clientId, kRedirect, challenge, *fake::mcpResource().grantedScope("gym:read"), UserId{"u1"}, "session");
  OAuthService::TokenResult granted = svc.exchangeCode(code, client->clientId, kRedirect, verifier);
  CHECK(svc.useAccessToken(granted.tokens->accessToken).has_value());
  CHECK_EQ(svc.listGrants(UserId{"u1"}).size(), 1u);

  svc.disconnect(UserId{"u1"}, client->clientId);

  CHECK_EQ(svc.listGrants(UserId{"u1"}).size(), 0u);
  CHECK_FALSE(svc.useAccessToken(granted.tokens->accessToken).has_value());
  CHECK(svc.refresh(granted.tokens->refreshToken, client->clientId).error == OAuthService::GrantError::invalidGrant);
}

// A refresh token presented after rotation means two parties hold it and there is no telling which is the thief, so the grant and the family rotated into both go.
TEST(oauth_replaying_a_rotated_refresh_token_revokes_the_whole_grant) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  const std::string verifier = "the-code-verifier";
  std::optional<OAuthClient> client = svc.registerClient({kRedirect}, "Claude").client;
  REQUIRE(client.has_value());
  std::string code = svc.issueCode(client->clientId, kRedirect, tokens.s256Challenge(verifier),
                                   *fake::mcpResource().grantedScope("roadmap:write"), UserId{"u1"}, "session");
  OAuthService::TokenResult first = svc.exchangeCode(code, client->clientId, kRedirect, verifier);
  REQUIRE(first.tokens.has_value());
  OAuthService::TokenResult second = svc.refresh(first.tokens->refreshToken, client->clientId);
  REQUIRE(second.tokens.has_value());
  CHECK(svc.useAccessToken(second.tokens->accessToken).has_value());

  clock.now += OAuthPolicy::refreshReplayGraceMs + 1;
  OAuthService::TokenResult replayed = svc.refresh(first.tokens->refreshToken, client->clientId);
  CHECK(replayed.error == OAuthService::GrantError::invalidGrant);
  CHECK_FALSE(replayed.tokens.has_value());

  CHECK_FALSE(svc.useAccessToken(second.tokens->accessToken).has_value());
  CHECK(svc.refresh(second.tokens->refreshToken, client->clientId).error ==
        OAuthService::GrantError::invalidGrant);
  CHECK_EQ(svc.listGrants(UserId{"u1"}).size(), static_cast<std::size_t>(0));
}

TEST(oauth_a_refresh_token_nobody_ever_issued_leaves_the_live_grant_alone) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  const std::string verifier = "the-code-verifier";
  std::optional<OAuthClient> client = svc.registerClient({kRedirect}, "Claude").client;
  REQUIRE(client.has_value());
  std::string code = svc.issueCode(client->clientId, kRedirect, tokens.s256Challenge(verifier),
                                   *fake::mcpResource().grantedScope("gym:read"), UserId{"u1"}, "session");
  OAuthService::TokenResult granted = svc.exchangeCode(code, client->clientId, kRedirect, verifier);
  REQUIRE(granted.tokens.has_value());

  CHECK(svc.refresh("s999999", client->clientId).error == OAuthService::GrantError::invalidGrant);

  CHECK(svc.useAccessToken(granted.tokens->accessToken).has_value());
  CHECK_EQ(svc.listGrants(UserId{"u1"}).size(), static_cast<std::size_t>(1));
  CHECK(svc.refresh(granted.tokens->refreshToken, client->clientId).error == OAuthService::GrantError::ok);
}

// Registration is open by design (RFC 7591), so what is bounded is the SIZE and the COUNT.
TEST(oauth_registration_is_bounded_in_size_and_in_count) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  std::vector<std::string> tooMany;
  for (std::size_t i = 0; i <= OAuthPolicy::maxRedirectUris; ++i)
    tooMany.push_back("https://app.example/cb" + std::to_string(i));
  CHECK_FALSE(svc.registerClient(tooMany, "x").client.has_value());
  tooMany.pop_back();
  CHECK(svc.registerClient(tooMany, "x").client.has_value());

  const std::string tooLong = "https://app.example/" + std::string(OAuthPolicy::maxRedirectUriChars, 'a');
  CHECK_FALSE(svc.registerClient({tooLong}, "x").client.has_value());

  // The ceiling counts clients that never completed an authorization; a client that HAS a grant never counts.
  repo.registeredAt = clock.now;
  for (int i = 0; i < OAuthPolicy::maxUnattachedClients; ++i)
    repo.clients["filler" + std::to_string(i)] = OAuthClient{"filler" + std::to_string(i), {kRedirect}, ""};
  const OAuthService::Registration refused = svc.registerClient({kRedirect}, "one too many");
  CHECK_FALSE(refused.client.has_value());
  CHECK(refused.error == OAuthService::RegisterError::atCapacity);
  CHECK_EQ(refused.unattachedInWindow, OAuthPolicy::maxUnattachedClients);
  CHECK(svc.registerClient({"http://evil.example/cb"}, "x").error ==
        OAuthService::RegisterError::invalidMetadata);

  repo.grants[{"u1", "filler0"}] = FakeOAuthRepository::GrantRow{1, 1, ""};
  CHECK(svc.registerClient({kRedirect}, "room again").client.has_value());
}

// The ceiling is a rolling WINDOW, not a table count: an hour later the same burst is not in the count at all.
TEST(oauth_the_registration_ceiling_ages_out_so_a_burst_is_not_a_thirty_day_outage) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  repo.registeredAt = clock.now;
  for (int i = 0; i < OAuthPolicy::maxUnattachedClients; ++i) {
    const std::string id = "burst" + std::to_string(i);
    repo.clients[id] = OAuthClient{id, {kRedirect}, ""};
    repo.registeredMs[id] = clock.now;
  }
  CHECK(svc.registerClient({kRedirect}, "shut out").error == OAuthService::RegisterError::atCapacity);

  clock.now += OAuthPolicy::unattachedClientWindowMs + 1;
  repo.registeredAt = clock.now;
  const OAuthService::Registration after = svc.registerClient({kRedirect}, "an hour later");
  CHECK(after.error == OAuthService::RegisterError::ok);
  CHECK(after.client.has_value());
  CHECK_EQ(after.unattachedInWindow, 0);
}

// Rotation is not atomic across a network: a lost reply retried, or two parallel refreshes, present an already-spent token. Inside the grace that is a plain invalid_grant and the live family stands.
TEST(oauth_an_honest_clients_immediate_retry_of_a_spent_refresh_token_keeps_the_grant) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  const std::string verifier = "the-code-verifier";
  std::optional<OAuthClient> client = svc.registerClient({kRedirect}, "Claude").client;
  REQUIRE(client.has_value());
  std::string code = svc.issueCode(client->clientId, kRedirect, tokens.s256Challenge(verifier),
                                   *fake::mcpResource().grantedScope("roadmap:write"), UserId{"u1"}, "session");
  OAuthService::TokenResult first = svc.exchangeCode(code, client->clientId, kRedirect, verifier);
  REQUIRE(first.tokens.has_value());
  OAuthService::TokenResult won = svc.refresh(first.tokens->refreshToken, client->clientId);
  REQUIRE(won.tokens.has_value());

  clock.now += 1000;
  OAuthService::TokenResult retried = svc.refresh(first.tokens->refreshToken, client->clientId);
  CHECK(retried.error == OAuthService::GrantError::invalidGrant);
  CHECK_FALSE(retried.tokens.has_value());

  CHECK(svc.useAccessToken(won.tokens->accessToken).has_value());
  CHECK_EQ(svc.listGrants(UserId{"u1"}).size(), static_cast<std::size_t>(1));
  OAuthService::TokenResult next = svc.refresh(won.tokens->refreshToken, client->clientId);
  CHECK(next.error == OAuthService::GrantError::ok);
  CHECK(next.tokens.has_value());
}

// A client that forgets its id, or names another's, harms no sign-in, however often it asks and long past the grace of a
// spent token.
TEST(oauth_a_refresh_token_sent_under_any_client_but_its_own_is_refused_and_leaves_the_sign_in_as_it_was) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService svc(repo, tokens, clock, fake::mcpResource());

  const std::string verifier = "the-code-verifier";
  std::optional<OAuthClient> client = svc.registerClient({kRedirect}, "Claude").client;
  std::optional<OAuthClient> another = svc.registerClient({kRedirect}, "Someone else").client;
  REQUIRE(client.has_value());
  REQUIRE(another.has_value());
  std::string code = svc.issueCode(client->clientId, kRedirect, tokens.s256Challenge(verifier),
                                   *fake::mcpResource().grantedScope("roadmap:write"), UserId{"u1"}, "session");
  OAuthService::TokenResult first = svc.exchangeCode(code, client->clientId, kRedirect, verifier);
  REQUIRE(first.tokens.has_value());
  OAuthService::TokenResult live = svc.refresh(first.tokens->refreshToken, client->clientId);
  REQUIRE(live.tokens.has_value());

  clock.now += OAuthPolicy::refreshReplayGraceMs + 1;
  for (const std::string& foreign : {another->clientId, std::string("nobody"), std::string()})
    for (const std::string& presented : {live.tokens->refreshToken, first.tokens->refreshToken}) {
      const OAuthService::TokenResult refused = svc.refresh(presented, foreign);
      CHECK(refused.error == OAuthService::GrantError::invalidClient);
      CHECK_FALSE(refused.tokens.has_value());
    }

  CHECK(svc.useAccessToken(live.tokens->accessToken).has_value());
  CHECK_EQ(svc.listGrants(UserId{"u1"}).size(), static_cast<std::size_t>(1));
  CHECK(svc.refresh(live.tokens->refreshToken, client->clientId).error == OAuthService::GrantError::ok);
}

TEST(oauth_refuses_token_and_grant_when_account_generation_is_no_longer_live) {
  FakeOAuthRepository repo;
  fake::FakeTokens tokens;
  fake::FakeClock clock;
  OAuthService service{repo, tokens, clock, fake::mcpResource()};
  const auto client = service.registerClient({"https://client.example/callback"}, "test").client;
  REQUIRE(client.has_value());
  const auto code = service.issueCode(client->clientId, "https://client.example/callback",
      tokens.s256Challenge("verifier"), *fake::mcpResource().grantedScope("gym:read"), UserId{"account"}, "session");
  repo.rejectCode = true;
  CHECK(service.issueCode(client->clientId, "https://client.example/callback",
      tokens.s256Challenge("verifier"), *fake::mcpResource().grantedScope("gym:read"), UserId{"account"}, "session").empty());
  CHECK_EQ(repo.codes.size(), std::size_t{1});
  repo.rejectToken = true;
  const auto denied = service.exchangeCode(code, client->clientId, "https://client.example/callback", "verifier");
  CHECK_EQ(denied.error, OAuthService::GrantError::invalidGrant);
  CHECK_FALSE(denied.tokens.has_value());
  CHECK(repo.access.empty());
  CHECK(repo.refreshes.empty());
  CHECK(repo.grants.empty());
  repo.rejectToken = false;
  repo.rejectCode = false;
  const auto newCode = service.issueCode(client->clientId, "https://client.example/callback",
      tokens.s256Challenge("verifier"), *fake::mcpResource().grantedScope("gym:read"), UserId{"account"}, "session");
  const auto fresh = service.exchangeCode(newCode, client->clientId, "https://client.example/callback", "verifier");
  REQUIRE(fresh.tokens.has_value());
  repo.rejectToken = true;
  const auto refusedRefresh = service.refresh(fresh.tokens->refreshToken, client->clientId);
  CHECK_EQ(refusedRefresh.error, OAuthService::GrantError::invalidGrant);
  CHECK_FALSE(refusedRefresh.tokens.has_value());
  CHECK_EQ(repo.access.size(), std::size_t{1});
}
