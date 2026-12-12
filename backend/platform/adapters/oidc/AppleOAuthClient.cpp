#include "platform/adapters/oidc/AppleOAuthClient.h"

#include "platform/adapters/http/VendorCall.h"
#include "platform/adapters/json/JsonText.h"
#include "platform/adapters/oidc/IdToken.h"

#include <drogon/HttpClient.h>
#include <drogon/HttpRequest.h>
#include <drogon/HttpResponse.h>
#include <drogon/utils/Utilities.h>

#include <json/json.h>
#include <openssl/bn.h>
#include <openssl/ecdsa.h>
#include <openssl/evp.h>
#include <openssl/objects.h>
#include <openssl/pem.h>
#include <openssl/rsa.h>
#include <openssl/sha.h>
#include <trantor/utils/Logger.h>

#include <array>
#include <cctype>
#include <chrono>
#include <memory>
#include <set>
#include <stdexcept>
#include <utility>
#include <vector>

namespace wm {

namespace {
constexpr const char* kIssuer = "https://appleid.apple.com";
constexpr long kSecretLifetimeSeconds = 3600;  // Apple allows six months; an hour is all we need
// Both Apple doors answer an app's sign-in, which gives up after 8 s without a reply: each call to Apple has 3 s, so the
// native door's two, its keys and then its code, stay inside 6 s. A revoke runs on the sweep's thread, where no one
// waits.
constexpr double kSignInCallSeconds = 3.0;
constexpr double kRevokeCallSeconds = 10.0;

std::string urlEncode(const std::string& in) {
  static const char* hex = "0123456789ABCDEF";
  std::string out;
  out.reserve(in.size() * 3);
  for (unsigned char c : in) {
    if ((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-' ||
        c == '_' || c == '.' || c == '~') {
      out.push_back(static_cast<char>(c));
    } else {
      out.push_back('%');
      out.push_back(hex[c >> 4]);
      out.push_back(hex[c & 0x0F]);
    }
  }
  return out;
}

std::string base64Url(const std::string& bytes) {
  return drogon::utils::base64Encode(reinterpret_cast<const unsigned char*>(bytes.data()), bytes.size(),
                                     true, false);
}

// ECDSA P-256 over SHA-256, in the raw r||s form JWS requires — OpenSSL signs to DER, and the two
// halves have to be left-padded to 32 bytes each. Empty on any failure, and the call that
// follows refuses rather than sending Apple a secret it will reject.
std::string es256(EVP_PKEY* key, const std::string& message) {
  if (!key) return {};
  const std::unique_ptr<EVP_MD_CTX, decltype(&EVP_MD_CTX_free)> ctx(EVP_MD_CTX_new(), &EVP_MD_CTX_free);
  if (!ctx || EVP_DigestSignInit(ctx.get(), nullptr, EVP_sha256(), nullptr, key) != 1) return {};
  if (EVP_DigestSignUpdate(ctx.get(), message.data(), message.size()) != 1) return {};

  std::size_t derLength = 0;
  if (EVP_DigestSignFinal(ctx.get(), nullptr, &derLength) != 1) return {};
  std::vector<unsigned char> der(derLength);
  if (EVP_DigestSignFinal(ctx.get(), der.data(), &derLength) != 1) return {};

  const unsigned char* cursor = der.data();
  const std::unique_ptr<ECDSA_SIG, decltype(&ECDSA_SIG_free)> signature(
      d2i_ECDSA_SIG(nullptr, &cursor, static_cast<long>(derLength)), &ECDSA_SIG_free);
  if (!signature) return {};
  const BIGNUM* r = nullptr;
  const BIGNUM* s = nullptr;
  ECDSA_SIG_get0(signature.get(), &r, &s);

  std::string raw(64, '\0');
  unsigned char* bytes = reinterpret_cast<unsigned char*>(raw.data());
  if (BN_bn2binpad(r, bytes, 32) != 32 || BN_bn2binpad(s, bytes + 32, 32) != 32) return {};
  return raw;
}

// The P-256 key a .p8 PEM holds, the PEM as the file holds it or with its line breaks removed, the way one .env line
// carries it: the base64 between the PKCS#8 armour is wrapped again at 64 characters, as OpenSSL reads it. Null for
// anything else, an encrypted key included: no passphrase is ever asked for.
std::shared_ptr<EVP_PKEY> signingKeyFrom(const std::string& pem) {
  const std::string header = "-----BEGIN PRIVATE KEY-----";
  const std::string footer = "-----END PRIVATE KEY-----";
  const std::size_t first = pem.find_first_not_of(" \t\r\n");
  const std::size_t last = pem.find_last_not_of(" \t\r\n");
  if (first == std::string::npos) return nullptr;
  const std::string armoured = pem.substr(first, last - first + 1);
  if (armoured.size() < header.size() + footer.size() || !armoured.starts_with(header) || !armoured.ends_with(footer))
    return nullptr;

  std::string base64;
  for (const char character : armoured.substr(header.size(), armoured.size() - header.size() - footer.size()))
    if (!std::isspace(static_cast<unsigned char>(character))) base64.push_back(character);
  std::string wrapped = header + "\n";
  for (std::size_t at = 0; at < base64.size(); at += 64) wrapped += base64.substr(at, 64) + "\n";
  wrapped += footer + "\n";

  const std::unique_ptr<BIO, decltype(&BIO_free)> bio(
      BIO_new_mem_buf(wrapped.data(), static_cast<int>(wrapped.size())), &BIO_free);
  if (!bio) return nullptr;
  pem_password_cb* noPassphrase = [](char*, int, int, void*) { return 0; };
  std::shared_ptr<EVP_PKEY> key(PEM_read_bio_PrivateKey(bio.get(), nullptr, noPassphrase, nullptr), &EVP_PKEY_free);
  if (!key || EVP_PKEY_base_id(key.get()) != EVP_PKEY_EC) return nullptr;
  char curve[64] = {};
  std::size_t curveLength = 0;
  if (EVP_PKEY_get_group_name(key.get(), curve, sizeof curve, &curveLength) != 1) return nullptr;
  if (OBJ_sn2nid(curve) != NID_X9_62_prime256v1) return nullptr;
  return key;
}

// Apple's identifiers for a team and a key: ten upper-case letters and digits.
bool appleIdentifier(const std::string& text) {
  return text.size() == 10 && text.find_first_not_of("ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789") == std::string::npos;
}

// A form POST to one of Apple's /auth endpoints.
drogon::HttpRequestPtr formPost(const char* path, const std::string& form) {
  auto req = drogon::HttpRequest::newHttpRequest();
  req->setMethod(drogon::Post);
  req->setPath(path);
  req->setContentTypeString("application/x-www-form-urlencoded");
  req->setBody(form);
  return req;
}

// The `error` of Apple's 400 (ErrorResponse, and RFC 7009's own), or `400` for any other body: a bounded word, never
// the body.
std::string appleError(const std::string& body) {
  static const std::set<std::string> words{"invalid_request", "invalid_client", "invalid_grant", "unauthorized_client",
                                           "unsupported_grant_type", "invalid_scope", "unsupported_token_type"};
  const std::optional<Json::Value> error = parseWhole(body);
  const std::string word = error && error->isObject() ? stringClaim(*error, "error") : "";
  return words.count(word) ? word : "400";
}

// Why Apple's reply to a call is no 200, in one bounded word: why no answer came, Apple's error word for a 400, or the
// status.
std::string refusalWord(drogon::ReqResult result, const drogon::HttpResponsePtr& response) {
  if (result != drogon::ReqResult::Ok) return unansweredWord(result);
  if (!response) return "bad-reply";
  const int status = static_cast<int>(response->getStatusCode());
  if (status != 400) return std::to_string(status);
  return appleError(std::string(response->getBody()));
}

// What an Apple id_token grants, or nullopt when it is malformed or minted for another client. `sub` is Apple's stable
// per-app key for this human and the only field allowed to resolve an account on its own; the identity comes with it
// only when the token carries a verified address.
std::optional<AppleCodeGrant> grantFrom(const std::string& idToken, const std::string& clientId) {
  const std::optional<Json::Value> claims = idTokenClaims(idToken);
  if (!claims) return std::nullopt;
  if (stringClaim(*claims, "aud") != clientId) return std::nullopt;
  if (stringClaim(*claims, "iss") != kIssuer) return std::nullopt;
  const std::string subject = stringClaim(*claims, "sub");
  if (subject.empty()) return std::nullopt;

  AppleCodeGrant grant{subject, std::nullopt, std::nullopt};
  const std::optional<Email> email = parseEmail(stringClaim(*claims, "email"));
  if (!email || !verifiedClaim(*claims, "email_verified")) return grant;
  ProviderIdentity identity{Provider::apple, subject, *email, "", true, false};
  identity.relayEmail = verifiedClaim(*claims, "is_private_email");
  grant.identity = identity;
  return grant;
}

std::string decodeSegment(const std::string& encoded) {
  if (encoded.empty() || encoded.size() % 4 == 1) return {};
  if (encoded.find_first_not_of("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_") !=
      std::string::npos) return {};
  std::string standard = encoded;
  for (char& character : standard) {
    if (character == '-') character = '+';
    else if (character == '_') character = '/';
  }
  standard.append((4 - standard.size() % 4) % 4, '=');
  std::string bytes = drogon::utils::base64Decode(standard);
  return base64Url(bytes) == encoded ? bytes : std::string();
}

std::optional<Json::Value> segmentObject(const std::string& encoded) {
  const std::string bytes = decodeSegment(encoded);
  if (bytes.empty()) return std::nullopt;
  Json::CharReaderBuilder builder;
  builder["rejectDupKeys"] = true;
  builder["failIfExtra"] = true;
  const std::unique_ptr<Json::CharReader> reader(builder.newCharReader());
  Json::Value object;
  std::string errors;
  try {
    if (!reader->parse(bytes.data(), bytes.data() + bytes.size(), &object, &errors) || !object.isObject())
      return std::nullopt;
  } catch (const std::exception&) {
    return std::nullopt;
  }
  return object;
}

bool verifiesRs256(const Json::Value& key, const std::string& signingInput, const std::string& signature) {
  const std::string modulus = decodeSegment(stringClaim(key, "n"));
  const std::string exponent = decodeSegment(stringClaim(key, "e"));
  if (modulus.size() < 256 || modulus.size() > 512 || exponent.empty() || exponent.size() > 8) return false;
  std::unique_ptr<BIGNUM, decltype(&BN_free)> n(
      BN_bin2bn(reinterpret_cast<const unsigned char*>(modulus.data()), modulus.size(), nullptr), &BN_free);
  std::unique_ptr<BIGNUM, decltype(&BN_free)> e(
      BN_bin2bn(reinterpret_cast<const unsigned char*>(exponent.data()), exponent.size(), nullptr), &BN_free);
  const std::unique_ptr<RSA, decltype(&RSA_free)> rsa(RSA_new(), &RSA_free);
  if (!n || !e || !rsa || BN_num_bits(n.get()) < 2048 || RSA_set0_key(rsa.get(), n.get(), e.get(), nullptr) != 1)
    return false;
  n.release();
  e.release();
  const std::unique_ptr<EVP_PKEY, decltype(&EVP_PKEY_free)> publicKey(EVP_PKEY_new(), &EVP_PKEY_free);
  if (!publicKey || EVP_PKEY_set1_RSA(publicKey.get(), rsa.get()) != 1) return false;
  const std::unique_ptr<EVP_MD_CTX, decltype(&EVP_MD_CTX_free)> context(EVP_MD_CTX_new(), &EVP_MD_CTX_free);
  if (!context || EVP_DigestVerifyInit(context.get(), nullptr, EVP_sha256(), nullptr, publicKey.get()) != 1)
    return false;
  return EVP_DigestVerify(context.get(), reinterpret_cast<const unsigned char*>(signature.data()),
      signature.size(), reinterpret_cast<const unsigned char*>(signingInput.data()), signingInput.size()) == 1;
}
}

AppleOAuthClient::AppleOAuthClient(std::string clientId, std::string teamId, std::string keyId,
                                   std::string privateKeyPem, std::optional<SecretSeal> seal, std::string origin)
    : clientId_(std::move(clientId)), teamId_(std::move(teamId)), keyId_(std::move(keyId)),
      signingKey_(signingKeyFrom(privateKeyPem)), seal_(std::move(seal)), origin_(std::move(origin)) {
  loop_.run();
}

std::shared_ptr<AppleOAuthClient> AppleOAuthClient::configure(const AppleSettings& settings) {
  const int keyParts = !settings.teamId.empty() + !settings.keyId.empty() + !settings.privateKey.empty();
  if (keyParts != 0 && keyParts != 3)
    throw std::invalid_argument("APPLE_TEAM_ID, APPLE_KEY_ID and APPLE_PRIVATE_KEY are set together or not at all");
  if (keyParts == 3 && !appleIdentifier(settings.teamId))
    throw std::invalid_argument("APPLE_TEAM_ID must be the ten-character Apple team identifier");
  if (keyParts == 3 && !appleIdentifier(settings.keyId))
    throw std::invalid_argument("APPLE_KEY_ID must be the ten-character identifier of the Sign in with Apple key");
  if (keyParts == 3 && !signingKeyFrom(settings.privateKey))
    throw std::invalid_argument("APPLE_PRIVATE_KEY must be the Sign in with Apple key's .p8, a PKCS#8 P-256 key");
  std::optional<SecretSeal> seal;
  if (!settings.tokenSealKey.empty()) {
    try {
      seal.emplace(settings.tokenSealKey);
    } catch (const std::invalid_argument&) {
      throw std::invalid_argument("APPLE_TOKEN_SEAL_KEY must be 32 random bytes as unpadded base64url");
    }
  }
  return std::make_shared<AppleOAuthClient>(settings.clientId, settings.teamId, settings.keyId, settings.privateKey,
                                            std::move(seal), settings.origin);
}

std::string AppleOAuthClient::clientSecret() const {
  const long issuedAt = static_cast<long>(
      std::chrono::duration_cast<std::chrono::seconds>(std::chrono::system_clock::now().time_since_epoch())
          .count());

  Json::Value header(Json::objectValue);
  header["alg"] = "ES256";
  header["kid"] = keyId_;
  Json::Value payload(Json::objectValue);
  payload["iss"] = teamId_;
  payload["iat"] = static_cast<Json::Int64>(issuedAt);
  payload["exp"] = static_cast<Json::Int64>(issuedAt + kSecretLifetimeSeconds);
  payload["aud"] = kIssuer;
  payload["sub"] = clientId_;

  const std::string signingInput = base64Url(dump(header)) + "." + base64Url(dump(payload));

  const std::string signature = es256(signingKey_.get(), signingInput);
  if (signature.empty()) return {};
  return signingInput + "." + base64Url(signature);
}

void AppleOAuthClient::exchangeCode(const std::string& code, std::function<void(AppleCodeAnswer)> done) {
  if (!configured()) {
    done(AppleCodeAnswer{std::nullopt, "unconfigured"});
    return;
  }
  const std::string secret = clientSecret();
  if (secret.empty()) {
    LOG_ERROR << "Apple client secret could not be signed — check APPLE_PRIVATE_KEY";
    done(AppleCodeAnswer{std::nullopt, "unsigned"});
    return;
  }

  // No redirect_uri: the native flow has none, the app having run the authorization itself.
  const std::string form = "grant_type=authorization_code&code=" + urlEncode(code) +
                           "&client_id=" + urlEncode(clientId_) + "&client_secret=" + urlEncode(secret);

  auto client = drogon::HttpClient::newHttpClient(origin_, loop_.getLoop());
  const std::string clientId = clientId_;
  const std::optional<SecretSeal> seal = seal_;
  VendorCall call("apple", "exchange");
  client->sendRequest(
      formPost("/auth/token", form),
      [client, clientId, seal, call, done = std::move(done)](drogon::ReqResult result,
                                                             const drogon::HttpResponsePtr& resp) mutable {
        if (!call.succeeded(result, resp)) {
          done(AppleCodeAnswer{std::nullopt, refusalWord(result, resp)});
          return;
        }

        const std::optional<Json::Value> body = parseWhole(std::string(resp->getBody()));
        const bool object = body && body->isObject();
        std::optional<AppleCodeGrant> grant = object ? grantFrom(stringClaim(*body, "id_token"), clientId) : std::nullopt;
        if (!grant) {
          done(AppleCodeAnswer{std::nullopt, "bad-reply"});
          return;
        }

        const std::string refreshToken = stringClaim(*body, "refresh_token");
        if (seal && !refreshToken.empty()) grant->refreshToken = seal->seal(refreshToken);
        if (grant->identity) grant->identity->appleRefreshToken = grant->refreshToken;
        done(AppleCodeAnswer{std::move(grant), "granted"});
      },
      kSignInCallSeconds);
}

AppleRevokeAnswer AppleOAuthClient::revoke(const SealedSecret& refreshToken) {
  if (!keepsTokens()) return {AppleRevokeOutcome::owed, "unconfigured"};
  const std::optional<std::string> token = seal_->open(refreshToken);
  if (!token) return {AppleRevokeOutcome::unsealable, "unsealable"};
  const std::string secret = clientSecret();
  if (secret.empty()) return {AppleRevokeOutcome::owed, "unsigned"};
  const std::string form = "client_id=" + urlEncode(clientId_) + "&client_secret=" + urlEncode(secret) +
                           "&token=" + urlEncode(*token) + "&token_type_hint=refresh_token";

  auto client = drogon::HttpClient::newHttpClient(origin_, loop_.getLoop());
  VendorCall call("apple", "revoke");
  const auto [result, response] = client->sendRequest(formPost("/auth/revoke", form), kRevokeCallSeconds);
  call.succeeded(result, response);
  if (result == drogon::ReqResult::Ok && response && response->getStatusCode() == drogon::k200OK)
    return {AppleRevokeOutcome::settled, "revoked"};
  const std::string refusal = refusalWord(result, response);
  if (refusal == "invalid_grant") return {AppleRevokeOutcome::settled, refusal};
  return {AppleRevokeOutcome::owed, refusal};
}

AppleIdentityTokenVerifier::AppleIdentityTokenVerifier(bool enabled, std::string clientId, std::string origin)
    : enabled_(enabled), clientId_(std::move(clientId)), origin_(std::move(origin)) {
  if (configured()) loop_.run();
}

std::optional<ProviderIdentity> AppleIdentityTokenVerifier::verifiedIdentity(const std::string& identityToken,
    const std::string& nonce, const std::string& clientId, const Json::Value& keys, UnixMs now) {
  if (clientId.empty() || identityToken.size() > 16384 || nonce.empty() || nonce.size() > 256)
    return std::nullopt;
  const auto firstDot = identityToken.find('.');
  if (firstDot == std::string::npos) return std::nullopt;
  const auto secondDot = identityToken.find('.', firstDot + 1);
  if (secondDot == std::string::npos || identityToken.find('.', secondDot + 1) != std::string::npos)
    return std::nullopt;
  const auto header = segmentObject(identityToken.substr(0, firstDot));
  const auto claims = segmentObject(identityToken.substr(firstDot + 1, secondDot - firstDot - 1));
  const std::string signature = decodeSegment(identityToken.substr(secondDot + 1));
  if (!header || !claims || signature.empty() || stringClaim(*header, "alg") != "RS256" ||
      header->isMember("crit")) return std::nullopt;
  const std::string kid = stringClaim(*header, "kid");
  if (kid.empty() || !keys.isObject() || !keys["keys"].isArray() || keys["keys"].size() > 16)
    return std::nullopt;
  const Json::Value* matched = nullptr;
  for (const auto& key : keys["keys"]) {
    if (!key.isObject() || stringClaim(key, "kid") != kid) continue;
    if (matched || stringClaim(key, "kty") != "RSA" || stringClaim(key, "alg") != "RS256" ||
        stringClaim(key, "use") != "sig") return std::nullopt;
    matched = &key;
  }
  if (!matched || !verifiesRs256(*matched, identityToken.substr(0, secondDot), signature)) return std::nullopt;
  if (stringClaim(*claims, "iss") != kIssuer || stringClaim(*claims, "aud") != clientId ||
      !(*claims)["exp"].isUInt64() || !(*claims)["iat"].isUInt64()) return std::nullopt;
  const auto nowSeconds = now / 1000;
  const auto expires = (*claims)["exp"].asUInt64();
  const auto issued = (*claims)["iat"].asUInt64();
  if (expires <= nowSeconds || issued > nowSeconds + 60 || issued >= expires ||
      (claims->isMember("nbf") && (!(*claims)["nbf"].isUInt64() || (*claims)["nbf"].asUInt64() > nowSeconds)))
    return std::nullopt;
  std::array<unsigned char, SHA256_DIGEST_LENGTH> digest{};
  SHA256(reinterpret_cast<const unsigned char*>(nonce.data()), nonce.size(), digest.data());
  const char* hex = "0123456789abcdef";
  std::string nonceHash;
  for (const auto byte : digest) {
    nonceHash.push_back(hex[byte >> 4]);
    nonceHash.push_back(hex[byte & 15]);
  }
  if (stringClaim(*claims, "nonce") != nonceHash) return std::nullopt;
  const std::string subject = stringClaim(*claims, "sub");
  if (subject.empty() || subject.size() > 255) return std::nullopt;
  ProviderIdentity identity{Provider::apple, subject, Email{""}, "", false, false};
  if (claims->isMember("email")) {
    const auto email = parseEmail(stringClaim(*claims, "email"));
    if (!email || !verifiedClaim(*claims, "email_verified")) return std::nullopt;
    identity.email = *email;
    identity.emailVerified = true;
  }
  identity.relayEmail = verifiedClaim(*claims, "is_private_email");
  return identity;
}

void AppleIdentityTokenVerifier::verify(const std::string& identityToken, const std::string& nonce, Completion done) {
  if (!configured()) {
    done(std::nullopt);
    return;
  }
  auto client = drogon::HttpClient::newHttpClient(origin_, loop_.getLoop());
  auto req = drogon::HttpRequest::newHttpRequest();
  req->setMethod(drogon::Get);
  req->setPath("/auth/keys");
  VendorCall call("apple", "keys");
  client->sendRequest(req,
      [client, clientId = clientId_, identityToken, nonce, call, done = std::move(done)](
          drogon::ReqResult result, const drogon::HttpResponsePtr& response) mutable {
        if (!call.succeeded(result, response)) {
          done(std::nullopt);
          return;
        }
        const auto keys = response->getJsonObject();
        const UnixMs now = std::chrono::duration_cast<std::chrono::milliseconds>(
            std::chrono::system_clock::now().time_since_epoch()).count();
        done(keys ? verifiedIdentity(identityToken, nonce, clientId, *keys, now) : std::nullopt);
      }, kSignInCallSeconds);
}

}
