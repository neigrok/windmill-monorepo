#pragma once

#include "platform/domain/Auth.h"

#include <optional>
#include <string>
#include <string_view>

namespace wm {

// AES-256-GCM under one 32-byte key, for a secret the server has to send back somewhere and so cannot keep as a digest.
// Each seal draws a fresh 96-bit nonce. The key is named by the first 16 hex digits of its SHA-256, so a box sealed
// under another key is told apart before it is tried, and a rotated key strands only what it did not seal.
class SecretSeal {
public:
  // `key` is 32 bytes as unpadded base64url; anything else throws std::invalid_argument, which names no part of it.
  explicit SecretSeal(std::string_view key);

  SealedSecret seal(std::string_view secret) const;
  // nullopt for a box sealed under another key, or one altered since it was sealed.
  std::optional<std::string> open(const SealedSecret& sealed) const;
  const std::string& keyId() const { return keyId_; }

private:
  std::string key_;
  std::string keyId_;
};

}
