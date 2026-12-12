#include "platform/adapters/crypto/SecretSeal.h"

#include "test/testing.h"

#include <stdexcept>
#include <string>

using namespace wm;

TEST(seal_opens_what_it_sealed_under_its_own_key_and_never_seals_one_secret_twice_alike) {
  const SecretSeal seal{"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"};

  const SealedSecret first = seal.seal("a refresh token");
  const SealedSecret second = seal.seal("a refresh token");

  CHECK_EQ(seal.keyId(), std::string("630dcd2966c43366"));
  CHECK_EQ(first.key, seal.keyId());
  CHECK(first.box != second.box);
  CHECK(first.box.find("refresh") == std::string::npos);
  CHECK_EQ(seal.open(first), std::optional<std::string>("a refresh token"));
  CHECK_EQ(seal.open(second), std::optional<std::string>("a refresh token"));
}

TEST(seal_opens_nothing_sealed_under_another_key_or_altered_since_it_was_sealed) {
  const SecretSeal seal{"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"};
  const SecretSeal other{"Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA"};
  const SealedSecret sealed = seal.seal("a refresh token");
  SealedSecret flipped = sealed;
  flipped.box[flipped.box.size() / 2] = flipped.box[flipped.box.size() / 2] == 'A' ? 'B' : 'A';

  CHECK(other.keyId() != seal.keyId());
  CHECK_EQ(other.open(sealed), std::nullopt);
  CHECK_EQ(other.open(SealedSecret{seal.keyId(), sealed.box}), std::nullopt);
  CHECK_EQ(seal.open(flipped), std::nullopt);
  CHECK_EQ(seal.open(SealedSecret{seal.keyId(), sealed.box.substr(0, 20)}), std::nullopt);
  CHECK_EQ(seal.open(SealedSecret{seal.keyId(), "not base64url!"}), std::nullopt);
  CHECK_EQ(seal.open(SealedSecret{seal.keyId(), ""}), std::nullopt);
}

TEST(seal_refuses_a_key_that_is_not_32_bytes_spelled_once_in_unpadded_base64url) {
  const auto refused = [](const std::string& key) {
    try {
      SecretSeal{key};
    } catch (const std::invalid_argument& error) {
      return std::string(error.what()) == "a seal key is 32 bytes as unpadded base64url";
    }
    return false;
  };

  CHECK(refused(""));
  CHECK(refused("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="));
  CHECK(refused("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh"));
  CHECK(refused("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8g"));
  CHECK(refused("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh+"));
  CHECK(refused("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh9"));
  CHECK(refused("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8\n"));
}
