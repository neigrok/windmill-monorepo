#include "platform/adapters/crypto/SecretSeal.h"

#include <drogon/utils/Utilities.h>
#include <openssl/evp.h>
#include <openssl/rand.h>
#include <openssl/sha.h>

#include <algorithm>
#include <array>
#include <memory>
#include <stdexcept>

namespace wm {

namespace {
constexpr std::size_t kKeyBytes = 32;
constexpr std::size_t kNonceBytes = 12;
constexpr std::size_t kTagBytes = 16;
// Bound into every box, so a box of another format or purpose never opens as this one.
constexpr std::string_view kAssociated = "windmill sealed secret v1";

std::string base64Url(std::string_view bytes) {
  return drogon::utils::base64Encode(reinterpret_cast<const unsigned char*>(bytes.data()), bytes.size(), true, false);
}

// The bytes `text` spells in unpadded base64url, and only when it is their one spelling.
std::optional<std::string> strictBase64Url(std::string_view text) {
  if (text.empty() || text.size() % 4 == 1 ||
      text.find_first_not_of("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_") != std::string_view::npos)
    return std::nullopt;
  std::string standard(text);
  for (char& character : standard) {
    if (character == '-') character = '+';
    else if (character == '_') character = '/';
  }
  standard.append((4 - standard.size() % 4) % 4, '=');
  std::string bytes = drogon::utils::base64Decode(standard);
  if (base64Url(bytes) != text) return std::nullopt;
  return bytes;
}

using Cipher = std::unique_ptr<EVP_CIPHER_CTX, decltype(&EVP_CIPHER_CTX_free)>;

const unsigned char* bytesOf(std::string_view text) { return reinterpret_cast<const unsigned char*>(text.data()); }
}

SecretSeal::SecretSeal(std::string_view key) {
  const std::optional<std::string> bytes = strictBase64Url(key);
  if (!bytes || bytes->size() != kKeyBytes) throw std::invalid_argument("a seal key is 32 bytes as unpadded base64url");
  key_ = *bytes;
  std::array<unsigned char, SHA256_DIGEST_LENGTH> digest{};
  SHA256(bytesOf(key_), key_.size(), digest.data());
  static constexpr char hex[] = "0123456789abcdef";
  for (std::size_t at = 0; at < 8; ++at) {
    keyId_.push_back(hex[digest[at] >> 4]);
    keyId_.push_back(hex[digest[at] & 15]);
  }
}

SealedSecret SecretSeal::seal(std::string_view secret) const {
  std::string box(kNonceBytes + secret.size() + kTagBytes, '\0');
  unsigned char* nonce = reinterpret_cast<unsigned char*>(box.data());
  unsigned char* sealed = nonce + kNonceBytes;
  if (RAND_bytes(nonce, static_cast<int>(kNonceBytes)) != 1) throw std::runtime_error("seal entropy unavailable");

  const Cipher cipher(EVP_CIPHER_CTX_new(), &EVP_CIPHER_CTX_free);
  int length = 0;
  if (!cipher || EVP_EncryptInit_ex(cipher.get(), EVP_aes_256_gcm(), nullptr, bytesOf(key_), nonce) != 1 ||
      EVP_EncryptUpdate(cipher.get(), nullptr, &length, bytesOf(kAssociated), static_cast<int>(kAssociated.size())) != 1 ||
      EVP_EncryptUpdate(cipher.get(), sealed, &length, bytesOf(secret), static_cast<int>(secret.size())) != 1 ||
      EVP_EncryptFinal_ex(cipher.get(), sealed + length, &length) != 1 ||
      EVP_CIPHER_CTX_ctrl(cipher.get(), EVP_CTRL_GCM_GET_TAG, static_cast<int>(kTagBytes), sealed + secret.size()) != 1)
    throw std::runtime_error("a secret could not be sealed");
  return SealedSecret{keyId_, base64Url(box)};
}

std::optional<std::string> SecretSeal::open(const SealedSecret& sealed) const {
  if (sealed.key != keyId_) return std::nullopt;
  const std::optional<std::string> box = strictBase64Url(sealed.box);
  if (!box || box->size() < kNonceBytes + kTagBytes) return std::nullopt;
  const std::size_t length = box->size() - kNonceBytes - kTagBytes;
  const unsigned char* nonce = bytesOf(*box);
  const unsigned char* ciphertext = nonce + kNonceBytes;
  std::string secret(length, '\0');
  unsigned char* opened = reinterpret_cast<unsigned char*>(secret.data());

  const Cipher cipher(EVP_CIPHER_CTX_new(), &EVP_CIPHER_CTX_free);
  std::array<unsigned char, kTagBytes> tag{};
  std::copy(ciphertext + length, ciphertext + length + kTagBytes, tag.begin());
  int written = 0;
  if (!cipher || EVP_DecryptInit_ex(cipher.get(), EVP_aes_256_gcm(), nullptr, bytesOf(key_), nonce) != 1 ||
      EVP_DecryptUpdate(cipher.get(), nullptr, &written, bytesOf(kAssociated), static_cast<int>(kAssociated.size())) != 1 ||
      EVP_DecryptUpdate(cipher.get(), opened, &written, ciphertext, static_cast<int>(length)) != 1 ||
      EVP_CIPHER_CTX_ctrl(cipher.get(), EVP_CTRL_GCM_SET_TAG, static_cast<int>(kTagBytes), tag.data()) != 1 ||
      EVP_DecryptFinal_ex(cipher.get(), opened + written, &written) != 1)
    return std::nullopt;
  return secret;
}

}
