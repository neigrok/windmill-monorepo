#include "platform/ai_passes/AiPasses.h"

#include <drogon/utils/Utilities.h>
#include <openssl/crypto.h>
#include <openssl/evp.h>
#include <algorithm>
#include <array>
#include <limits>
#include <stdexcept>

namespace wm {
namespace {

std::optional<Json::Value> strictObject(std::string_view text) {
  if (text.empty() || text.size() > 4096) return std::nullopt;
  // JsonCpp 1.9.5 consumes comments after object values even when allowComments is false.
  bool quoted = false;
  bool escaped = false;
  for (const char c : text) {
    if (escaped) { escaped = false; continue; }
    if (quoted && c == '\\') { escaped = true; continue; }
    if (c == '"') quoted = !quoted;
    if (!quoted && c == '/') return std::nullopt;
  }
  Json::CharReaderBuilder builder;
  Json::CharReaderBuilder::strictMode(&builder.settings_);
  builder["rejectDupKeys"] = true;
  builder["failIfExtra"] = true;
  builder["stackLimit"] = 8;
  Json::Value value;
  std::string errors;
  const std::unique_ptr<Json::CharReader> reader(builder.newCharReader());
  if (!reader->parse(text.data(), text.data() + text.size(), &value, &errors) || !value.isObject()) return std::nullopt;
  return value;
}

bool validSubject(std::string_view id) {
  return !id.empty() && id.size() <= 128 && std::all_of(id.begin(), id.end(), [](unsigned char c) {
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '-' || c == '_' ||
           c == ':' || c == '.';
  });
}

bool validUse(const std::string& use) {
  return !use.empty() && use.size() <= 64 && use.front() >= 'a' && use.front() <= 'z' &&
      std::all_of(use.begin(), use.end(), [](unsigned char c) { return (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-' || c == '.'; });
}


}

std::optional<AiPassRequest> AiPassRequest::parse(std::string_view text) {
  const auto value = strictObject(text);
  if (!value || value->size() != 3 || !(*value)["client"].isString() || !(*value)["use"].isString() ||
      ((*value)["version"].type() != Json::intValue && (*value)["version"].type() != Json::uintValue) || !(*value)["version"].isInt() || (*value)["version"].asInt() < 1) return std::nullopt;
  const std::string client = (*value)["client"].asString();
  const std::string use = (*value)["use"].asString();
  if ((client != "ios" && client != "android" && client != "web") || !validUse(use)) return std::nullopt;
  return AiPassRequest{client, use, (*value)["version"].asInt()};
}

AiPasses::AiPasses(const std::string& seed, std::string kid, std::string environment, const std::string& minimumVersions)
    : kid_(std::move(kid)), environment_(std::move(environment)) {
  const auto invalid = [] { throw std::invalid_argument("Invalid AI pass configuration"); };
  if (kid_.empty() || kid_.size() > 32 || !std::all_of(kid_.begin(), kid_.end(), [](unsigned char c) {
        return (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-';
      }) || (environment_ != "production" && environment_ != "development")) invalid();
  const auto versions = strictObject(minimumVersions);
  if (!versions || versions->empty() || versions->size() > 32) invalid();
  for (const auto& use : versions->getMemberNames()) {
    const auto& version = (*versions)[use];
    if (!validUse(use) || (version.type() != Json::intValue && version.type() != Json::uintValue) || !version.isInt() || version.asInt() < 1) invalid();
    minimumVersions_.emplace(use, version.asInt());
  }
  if (seed.size() != 43 || !std::all_of(seed.begin(), seed.end(), [](unsigned char c) {
        return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '-' || c == '_';
      })) invalid();
  std::string encoded = seed + "=";
  std::replace(encoded.begin(), encoded.end(), '-', '+');
  std::replace(encoded.begin(), encoded.end(), '_', '/');
  std::array<unsigned char, 33> decoded{};
  const int length = EVP_DecodeBlock(decoded.data(), reinterpret_cast<const unsigned char*>(encoded.data()), encoded.size());
  if (length != 33 || drogon::utils::base64Encode(decoded.data(), 32, true, false) != seed) { OPENSSL_cleanse(decoded.data(), decoded.size()); invalid(); }
  std::unique_ptr<EVP_PKEY, decltype(&EVP_PKEY_free)> key(EVP_PKEY_new_raw_private_key(EVP_PKEY_ED25519, nullptr, decoded.data(), 32), EVP_PKEY_free);
  OPENSSL_cleanse(decoded.data(), decoded.size());
  if (!key) invalid();
  std::array<unsigned char, 32> publicKey{};
  std::size_t size = publicKey.size();
  if (EVP_PKEY_get_raw_public_key(key.get(), publicKey.data(), &size) != 1 || size != publicKey.size()) invalid();
  const bool published = drogon::utils::base64Encode(publicKey.data(), publicKey.size(), true, false) == "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo";
  if ((environment_ == "production" && (published || kid_.starts_with("test-"))) || (published && !kid_.starts_with("test-"))) invalid();
  key_ = key.release();
}

AiPasses::~AiPasses() { EVP_PKEY_free(key_); }

std::string AiPasses::refusal(const AiPassRequest& request) const {
  const auto use = minimumVersions_.find(request.use);
  if (use == minimumVersions_.end()) return "invalid_request";
  if (request.version < use->second) return "client-update-required";
  return {};
}

Json::Value AiPasses::claims(const AiPassPrincipal& principal, const std::optional<std::string>& installation,
                            const std::string& client, long long now) const {
  const bool account = principal.kind == AiPassPrincipal::Kind::Account;
  if (!validSubject(principal.id) || (principal.ownerGrant && !principal.windmillOne) || (!account && principal.windmillOne) ||
      (client != "ios" && client != "android" && client != "web") || now < 0 ||
      now > std::numeric_limits<long long>::max() - kAiPassLifetimeMs)
    throw std::invalid_argument("Invalid AI pass claims");
  Json::Value value(Json::objectValue);
  value["aud"] = "ai";
  value["env"] = environment_;
  value["iat"] = Json::Int64(now);
  value["exp"] = Json::Int64(now + kAiPassLifetimeMs);
  value["sub"][account ? "account" : "installation"] = principal.id;
  if (account) {
    value["plan"] = principal.windmillOne ? "one" : "none";
    if (principal.ownerGrant) value["ownerGrant"] = true;
    if (installation) value["installation"] = *installation;
  }
  value["client"] = client;
  return value;
}

std::string AiPasses::serverPass(const UserId& account, long long now) const {
  if (!validSubject(account.str()) || now < 0 || now > std::numeric_limits<long long>::max() - kAiPassLifetimeMs)
    throw std::invalid_argument("Invalid AI pass claims");
  Json::Value value(Json::objectValue);
  value["aud"] = "ai";
  value["env"] = environment_;
  value["iat"] = Json::Int64(now);
  value["exp"] = Json::Int64(now + kAiPassLifetimeMs);
  value["sub"]["account"] = account.str();
  value["plan"] = "none";
  value["client"] = "server";
  return sign(value);
}

std::string AiPasses::signPayload(const std::string& payload) const {
  const std::string signedText = "wm-pass.v1." + kid_ + "." + drogon::utils::base64Encode(reinterpret_cast<const unsigned char*>(payload.data()), payload.size(), true, false);
  if (signedText.size() + 87 > 2048) throw std::invalid_argument("AI pass exceeds length limit");
  std::unique_ptr<EVP_MD_CTX, decltype(&EVP_MD_CTX_free)> context(EVP_MD_CTX_new(), EVP_MD_CTX_free);
  std::array<unsigned char, 64> signature{};
  std::size_t size = signature.size();
  if (!context || EVP_DigestSignInit(context.get(), nullptr, nullptr, nullptr, key_) != 1 ||
      EVP_DigestSign(context.get(), signature.data(), &size, reinterpret_cast<const unsigned char*>(signedText.data()), signedText.size()) != 1 || size != signature.size())
    throw std::runtime_error("ai_pass_sign_failed");
  return signedText + "." + drogon::utils::base64Encode(signature.data(), signature.size(), true, false);
}

std::string AiPasses::sign(const Json::Value& claims) const {
  Json::StreamWriterBuilder writer;
  writer["indentation"] = "";
  return signPayload(Json::writeString(writer, claims));
}

}
