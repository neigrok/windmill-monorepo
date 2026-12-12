#include "platform/adapters/oidc/AppleOAuthClient.h"

#include "platform/adapters/oidc/IdToken.h"
#include "test/platform/adapters/oidc/PlayedApple.h"
#include "test/testing.h"

#include <chrono>
#include <future>
#include <map>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <vector>

// The Sign in with Apple client against Apple's /auth endpoints played on loopback: the settings it starts from, the
// code it redeems for a sealed refresh token, and the revoke that refresh token is owed.
using namespace wm;
using namespace wm::test;

namespace {
AppleSettings keptSettings(const std::string& origin) {
  return AppleSettings{"com.example.windmill", "TEAM123456", "KEY1234567", playedAppleKeyPem(),
                       "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8", origin};
}

std::string refusal(const AppleSettings& settings) {
  try {
    AppleOAuthClient::configure(settings);
  } catch (const std::invalid_argument& refused) {
    return refused.what();
  }
  return "started";
}

AppleCodeAnswer exchanged(AppleOAuthClient& client, const std::string& code) {
  auto promise = std::make_shared<std::promise<AppleCodeAnswer>>();
  auto future = promise->get_future();
  client.exchangeCode(code, [promise](AppleCodeAnswer answer) { promise->set_value(std::move(answer)); });
  if (future.wait_for(std::chrono::seconds(15)) != std::future_status::ready) throw std::runtime_error("no answer");
  return future.get();
}

// The same key sealed under a passphrase, as an encrypted PKCS#8 PEM.
std::string encryptedPem(const std::string& pem) {
  const std::unique_ptr<BIO, decltype(&BIO_free)> plain(BIO_new_mem_buf(pem.data(), static_cast<int>(pem.size())),
                                                        &BIO_free);
  const std::unique_ptr<EVP_PKEY, decltype(&EVP_PKEY_free)> key(
      PEM_read_bio_PrivateKey(plain.get(), nullptr, nullptr, nullptr), &EVP_PKEY_free);
  const std::unique_ptr<BIO, decltype(&BIO_free)> sealed(BIO_new(BIO_s_mem()), &BIO_free);
  char passphrase[] = "played-passphrase";
  if (!key || PEM_write_bio_PKCS8PrivateKey(sealed.get(), key.get(), EVP_aes_256_cbc(), passphrase,
                                            sizeof passphrase - 1, nullptr, nullptr) != 1)
    throw std::runtime_error("no encrypted key");
  char* bytes = nullptr;
  const long length = BIO_get_mem_data(sealed.get(), &bytes);
  return std::string(bytes, static_cast<std::size_t>(length));
}

Json::Value claims(const std::string& audience) {
  Json::Value claims(Json::objectValue);
  claims["iss"] = "https://appleid.apple.com";
  claims["aud"] = audience;
  claims["sub"] = "001234.played-subject.0001";
  claims["email"] = "played@privaterelay.appleid.com";
  claims["email_verified"] = "true";
  claims["is_private_email"] = true;
  return claims;
}

std::string tokenReply(const Json::Value& idClaims, const std::string& refreshToken) {
  Json::Value body(Json::objectValue);
  body["access_token"] = "played-access";
  body["token_type"] = "Bearer";
  body["expires_in"] = 3600;
  body["id_token"] = PlayedApple::idToken(idClaims);
  if (!refreshToken.empty()) body["refresh_token"] = refreshToken;
  Json::StreamWriterBuilder writer;
  writer["indentation"] = "";
  return PlayedApple::reply(200, Json::writeString(writer, body));
}
}

TEST(apple_settings_unset_start_a_client_that_keeps_no_token_and_set_whole_one_that_does) {
  const std::shared_ptr<AppleOAuthClient> unset = AppleOAuthClient::configure(AppleSettings{});
  AppleSettings noSeal = keptSettings(kAppleOrigin);
  noSeal.tokenSealKey.clear();
  AppleSettings sealAlone;
  sealAlone.tokenSealKey = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

  const auto signsWithoutSeal = AppleOAuthClient::configure(noSeal);
  const auto sealWithoutKey = AppleOAuthClient::configure(sealAlone);
  const auto kept = AppleOAuthClient::configure(keptSettings(kAppleOrigin));

  CHECK(!unset->configured());
  CHECK(!unset->keepsTokens());
  CHECK(signsWithoutSeal->configured());
  CHECK(!signsWithoutSeal->keepsTokens());
  CHECK(!sealWithoutKey->configured());
  CHECK(!sealWithoutKey->keepsTokens());
  CHECK(kept->configured());
  CHECK(kept->keepsTokens());
  CHECK_EQ(unset->revoke(SealedSecret{"630dcd2966c43366", "box"}).answer, std::string("unconfigured"));
}

TEST(apple_settings_a_key_set_but_malformed_refuses_to_start_naming_its_variable_and_none_of_its_value) {
  const AppleSettings whole = keptSettings(kAppleOrigin);
  AppleSettings teamAlone;
  teamAlone.clientId = whole.clientId;
  teamAlone.teamId = whole.teamId;
  AppleSettings lowerTeam = whole;
  lowerTeam.teamId = "team123456";
  AppleSettings shortKeyId = whole;
  shortKeyId.keyId = "KEY123456";
  AppleSettings notPem = whole;
  notPem.privateKey = "-----BEGIN PRIVATE KEY-----\nPRIVATE-NOT-A-KEY\n-----END PRIVATE KEY-----\n";
  AppleSettings shortSeal = whole;
  shortSeal.tokenSealKey = "PRIVATE-SHORT";

  CHECK_EQ(refusal(teamAlone),
           std::string("APPLE_TEAM_ID, APPLE_KEY_ID and APPLE_PRIVATE_KEY are set together or not at all"));
  CHECK_EQ(refusal(lowerTeam), std::string("APPLE_TEAM_ID must be the ten-character Apple team identifier"));
  CHECK_EQ(refusal(shortKeyId),
           std::string("APPLE_KEY_ID must be the ten-character identifier of the Sign in with Apple key"));
  CHECK_EQ(refusal(notPem),
           std::string("APPLE_PRIVATE_KEY must be the Sign in with Apple key's .p8, a PKCS#8 P-256 key"));
  CHECK_EQ(refusal(shortSeal), std::string("APPLE_TOKEN_SEAL_KEY must be 32 random bytes as unpadded base64url"));
  CHECK_EQ(refusal(whole), std::string("started"));
}

TEST(apple_settings_read_the_p8_as_its_file_holds_it_or_on_one_line_and_refuse_another_curve_or_an_encrypted_one) {
  const AppleSettings whole = keptSettings(kAppleOrigin);
  AppleSettings oneLine = whole;
  std::erase_if(oneLine.privateKey, [](char character) { return character == '\n' || character == '\r'; });
  AppleSettings windowsLines = whole;
  windowsLines.privateKey.clear();
  for (const char character : whole.privateKey)
    windowsLines.privateKey += character == '\n' ? std::string("\r\n") : std::string(1, character);
  AppleSettings otherCurve = whole;
  otherCurve.privateKey = playedAppleKeyPem(NID_secp256k1);
  AppleSettings encrypted = whole;
  encrypted.privateKey = encryptedPem(whole.privateKey);
  AppleSettings encryptedOneLine = encrypted;
  std::erase_if(encryptedOneLine.privateKey, [](char character) { return character == '\n'; });

  const std::vector<std::string> refusals{refusal(whole), refusal(oneLine), refusal(windowsLines),
                                          refusal(otherCurve), refusal(encrypted), refusal(encryptedOneLine)};

  REQUIRE_EQ(oneLine.privateKey.find('\n'), std::string::npos);
  CHECK(oneLine.privateKey.starts_with("-----BEGIN PRIVATE KEY-----MI"));
  const std::string refused = "APPLE_PRIVATE_KEY must be the Sign in with Apple key's .p8, a PKCS#8 P-256 key";
  CHECK_EQ(refusals, (std::vector<std::string>{"started", "started", "started", refused, refused, refused}));
}

TEST(apple_exchange_redeems_a_code_for_the_subject_its_identity_and_the_refresh_token_sealed) {
  PlayedApple apple;
  apple.answer({tokenReply(claims("com.example.windmill"), "played-refresh-token")});
  const AppleSettings settings = keptSettings(apple.origin());
  const auto client = AppleOAuthClient::configure(settings);
  const SecretSeal seal{settings.tokenSealKey};

  const AppleCodeAnswer answer = exchanged(*client, "played-code");
  const std::optional<AppleCodeGrant>& grant = answer.grant;

  CHECK_EQ(answer.answer, std::string("granted"));
  REQUIRE(grant);
  CHECK_EQ(grant->subject, std::string("001234.played-subject.0001"));
  REQUIRE(grant->refreshToken);
  CHECK_EQ(grant->refreshToken->key, seal.keyId());
  CHECK_EQ(seal.open(*grant->refreshToken), std::optional<std::string>("played-refresh-token"));
  REQUIRE(grant->identity);
  CHECK(grant->identity->provider == Provider::apple);
  CHECK_EQ(grant->identity->subject, grant->subject);
  CHECK_EQ(grant->identity->email.value, std::string("played@privaterelay.appleid.com"));
  CHECK(grant->identity->relayEmail);
  CHECK_EQ(grant->identity->appleRefreshToken, grant->refreshToken);

  const std::vector<std::string> requests = apple.requests();
  REQUIRE_EQ(requests.size(), std::size_t{1});
  CHECK_EQ(PlayedApple::path(requests[0]), std::string("/auth/token"));
  std::map<std::string, std::string> form = PlayedApple::form(requests[0]);
  const std::string secret = form["client_secret"];
  form.erase("client_secret");
  CHECK_EQ(form, (std::map<std::string, std::string>{{"client_id", "com.example.windmill"}, {"code", "played-code"},
                                                     {"grant_type", "authorization_code"}}));
  const std::optional<Json::Value> secretClaims = idTokenClaims(secret);
  REQUIRE(secretClaims);
  CHECK_EQ(stringClaim(*secretClaims, "iss"), std::string("TEAM123456"));
  CHECK_EQ(stringClaim(*secretClaims, "sub"), std::string("com.example.windmill"));
  CHECK_EQ(stringClaim(*secretClaims, "aud"), std::string("https://appleid.apple.com"));
}

TEST(apple_exchange_keeps_no_token_without_the_seal_and_grants_nothing_for_another_client_or_a_refusal_saying_why) {
  PlayedApple apple;
  Json::Value noAddress = claims("com.example.windmill");
  noAddress.removeMember("email");
  apple.answer({tokenReply(claims("com.example.windmill"), "played-refresh-token"),
                tokenReply(noAddress, "played-refresh-token"),
                tokenReply(claims("com.example.another"), "played-refresh-token"),
                PlayedApple::reply(400, R"({"error":"invalid_grant"})"), PlayedApple::reply(503, ""),
                PlayedApple::reply(200, "PRIVATE_NOT_JSON")});
  AppleSettings unsealed = keptSettings(apple.origin());
  unsealed.tokenSealKey.clear();
  const auto withoutSeal = AppleOAuthClient::configure(unsealed);
  const auto kept = AppleOAuthClient::configure(keptSettings(apple.origin()));

  const AppleCodeAnswer notKept = exchanged(*withoutSeal, "played-code");
  const AppleCodeAnswer addressless = exchanged(*kept, "played-code");
  std::vector<std::string> refusals;
  for (int asked = 0; asked < 4; ++asked) {
    const AppleCodeAnswer refused = exchanged(*kept, "played-code");
    refusals.push_back(refused.answer + (refused.grant ? " granted" : " none"));
  }

  REQUIRE(notKept.grant);
  CHECK_EQ(notKept.grant->refreshToken, std::nullopt);
  REQUIRE(notKept.grant->identity);
  CHECK_EQ(notKept.grant->identity->appleRefreshToken, std::nullopt);
  REQUIRE(addressless.grant);
  CHECK_EQ(addressless.grant->subject, std::string("001234.played-subject.0001"));
  CHECK(addressless.grant->refreshToken.has_value());
  CHECK_EQ(addressless.grant->identity, std::nullopt);
  CHECK_EQ(refusals, (std::vector<std::string>{"bad-reply none", "invalid_grant none", "503 none", "bad-reply none"}));
  CHECK_EQ(apple.requests().size(), std::size_t{6});
}

TEST(apple_exchange_an_apple_that_never_answers_is_given_up_within_three_seconds_as_a_timeout) {
  PlayedApple apple;
  apple.answer({});
  const auto client = AppleOAuthClient::configure(keptSettings(apple.origin()));

  const auto asked = std::chrono::steady_clock::now();
  const AppleCodeAnswer silent = exchanged(*client, "played-code");
  const auto waited = std::chrono::steady_clock::now() - asked;

  CHECK_EQ(silent.answer, std::string("timeout"));
  CHECK(!silent.grant);
  CHECK(waited >= std::chrono::milliseconds(2'900));
  CHECK(waited < std::chrono::milliseconds(6'000));
}

TEST(apple_revoke_sends_the_opened_refresh_token_and_reads_each_answer_as_a_bounded_word) {
  PlayedApple apple;
  apple.answer({PlayedApple::reply(200, ""), PlayedApple::reply(400, R"({"error":"invalid_grant"})"),
                PlayedApple::reply(400, R"({"error":"invalid_client"})"),
                PlayedApple::reply(400, R"({"error":"PRIVATE_UNKNOWN_WORD"})"),
                PlayedApple::reply(400, "PRIVATE_NOT_JSON"), PlayedApple::reply(503, ""),
                PlayedApple::reply(429, "")});
  const AppleSettings settings = keptSettings(apple.origin());
  const auto client = AppleOAuthClient::configure(settings);
  const SealedSecret sealed = SecretSeal{settings.tokenSealKey}.seal("played-refresh-token");

  std::vector<std::string> answers;
  for (int asked = 0; asked < 7; ++asked) {
    const AppleRevokeAnswer answer = client->revoke(sealed);
    answers.push_back(answer.answer + (answer.outcome == AppleRevokeOutcome::settled ? " settled" : " owed"));
  }

  CHECK_EQ(answers, (std::vector<std::string>{"revoked settled", "invalid_grant settled", "invalid_client owed",
                                              "400 owed", "400 owed", "503 owed", "429 owed"}));
  const std::vector<std::string> requests = apple.requests();
  REQUIRE_EQ(requests.size(), std::size_t{7});
  CHECK_EQ(PlayedApple::path(requests[0]), std::string("/auth/revoke"));
  std::map<std::string, std::string> form = PlayedApple::form(requests[0]);
  CHECK(idTokenClaims(form["client_secret"]).has_value());
  form.erase("client_secret");
  CHECK_EQ(form, (std::map<std::string, std::string>{{"client_id", "com.example.windmill"},
                                                     {"token", "played-refresh-token"},
                                                     {"token_type_hint", "refresh_token"}}));
}

TEST(apple_revoke_an_apple_nobody_answers_is_unreachable_and_a_token_another_key_sealed_never_leaves) {
  PlayedApple apple;
  const AppleSettings settings = keptSettings(apple.origin());
  const auto client = AppleOAuthClient::configure(settings);
  const SealedSecret sealed = SecretSeal{settings.tokenSealKey}.seal("played-refresh-token");
  const SealedSecret foreign = SecretSeal{"Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA"}.seal("played-refresh-token");

  const AppleRevokeAnswer down = client->revoke(sealed);
  const AppleRevokeAnswer unsealable = client->revoke(foreign);

  CHECK(down.outcome == AppleRevokeOutcome::owed);
  CHECK_EQ(down.answer, std::string("unreachable"));
  CHECK(unsealable.outcome == AppleRevokeOutcome::unsealable);
  CHECK_EQ(unsealable.answer, std::string("unsealable"));
}
