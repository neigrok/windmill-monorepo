#pragma once

#include <mutex>

#include "platform/adapters/crypto/SecretSeal.h"
#include "platform/domain/Auth.h"
#include "platform/ports/AppleIdentityVerifier.h"
#include "platform/ports/AppleRevocations.h"

#include <trantor/net/EventLoopThread.h>
#include <json/json.h>
#include <openssl/evp.h>

#include <functional>
#include <memory>
#include <optional>
#include <string>

namespace wm {

// Where Apple's /auth endpoints are, but where a test plays them.
inline constexpr const char* kAppleOrigin = "https://appleid.apple.com";

// Sign in with Apple as the environment sets it (AUTH.md), each value empty when unset, and where Apple is.
struct AppleSettings {
  std::string clientId;      // APPLE_CLIENT_ID: the app's bundle identifier
  std::string teamId;        // APPLE_TEAM_ID
  std::string keyId;         // APPLE_KEY_ID: the Sign in with Apple key's identifier
  std::string privateKey;    // APPLE_PRIVATE_KEY: that key's .p8 PEM, as is or with its line breaks removed
  std::string tokenSealKey;  // APPLE_TOKEN_SEAL_KEY: 32 random bytes as unpadded base64url
  std::string origin = kAppleOrigin;
};

// What Apple's token endpoint granted for an authorization code: the subject its id_token names; the identity read from
// that token, when it can sign a person in on its own (a verified address), carrying the refresh token; and the refresh
// token, sealed, when the client keeps Apple's tokens and Apple sent one.
struct AppleCodeGrant {
  std::string subject;
  std::optional<SealedSecret> refreshToken;
  std::optional<ProviderIdentity> identity;
};

// Apple's answer to an authorization code: its grant, `granted`; or none, and why in one bounded word that names no
// part of the reply: `unconfigured`, `unsigned`, why no answer came (`timeout`, `unreachable`, ...), Apple's error
// word for a 400, another status, or `bad-reply` for a body that grants no subject to this client.
struct AppleCodeAnswer {
  std::optional<AppleCodeGrant> grant;
  std::string answer;
};

// Windmill as an OAuth client to Apple: an authorization code redeemed at Apple's token endpoint, and a person's refresh
// token revoked at its revoke endpoint once their Apple door goes. Apple's client_secret is a short-lived ES256 JWT
// signed with the team's .p8 key, minted per call. Without the client id, team, key id and key, configured() is false;
// without the seal besides, keepsTokens() is false, and no refresh token leaves this class but sealed. The email may be
// a Hide My Email relay — verified and stable for this app only (domain/Auth.h's AddressTrust). The name never appears
// in the id_token; it reaches us through the request body or not at all.
class AppleOAuthClient : public AppleRevoker {
public:
  virtual ~AppleOAuthClient() { stop(); }
  void stop() {
    std::call_once(stopped_, [this] {
      loop_.run();
      auto* loop = loop_.getLoop();
      loop->queueInLoop([loop] { loop->quit(); });
      loop_.wait();
    });
  }

  AppleOAuthClient(std::string clientId, std::string teamId, std::string keyId, std::string privateKeyPem,
                   std::optional<SecretSeal> seal = std::nullopt, std::string origin = kAppleOrigin);

  // The client the settings describe. Each key is set whole or not at all: a team id, key id or .p8 key without the
  // other two, any of them malformed, or a seal key that is not 32 bytes throws std::invalid_argument naming the
  // variable and no part of its value.
  static std::shared_ptr<AppleOAuthClient> configure(const AppleSettings& settings);

  virtual bool configured() const {
    return !clientId_.empty() && !teamId_.empty() && !keyId_.empty() && signingKey_ != nullptr;
  }
  bool keepsTokens() const { return configured() && seal_.has_value(); }

  // A person waits on it, so Apple has 3 s to answer.
  virtual void exchangeCode(const std::string& code, std::function<void(AppleCodeAnswer)> done);
  // Blocks for Apple's answer, so never on this client's own loop: the revoke sweep's thread calls it.
  AppleRevokeAnswer revoke(const SealedSecret& refreshToken) override;

private:
  // The per-call ES256 client secret, or empty if the .p8 key won't sign.
  std::string clientSecret() const;

  std::string clientId_;  // the app's bundle identifier for the native flow
  std::string teamId_;
  std::string keyId_;
  std::shared_ptr<EVP_PKEY> signingKey_;
  std::optional<SecretSeal> seal_;
  std::string origin_;
  std::once_flag stopped_;
  trantor::EventLoopThread loop_;
};

class AppleIdentityTokenVerifier final : public AppleIdentityVerifier {
public:
  ~AppleIdentityTokenVerifier() { stop(); }
  void stop() {
    std::call_once(stopped_, [this] {
      loop_.run();
      auto* loop = loop_.getLoop();
      loop->queueInLoop([loop] { loop->quit(); });
      loop_.wait();
    });
  }

  // `origin` is where Apple's signing keys are read.
  AppleIdentityTokenVerifier(bool enabled, std::string clientId, std::string origin = kAppleOrigin);
  bool configured() const override { return enabled_ && !clientId_.empty(); }
  void verify(const std::string& identityToken, const std::string& nonce, Completion done) override;

  static std::optional<ProviderIdentity> verifiedIdentity(const std::string& identityToken,
      const std::string& nonce, const std::string& clientId, const Json::Value& keys, UnixMs now);

private:
  bool enabled_;
  std::string clientId_;
  std::string origin_;
  std::once_flag stopped_;
  trantor::EventLoopThread loop_;
};

}
