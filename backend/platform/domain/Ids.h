#pragma once

#include <algorithm>
#include <cstdint>
#include <string>
#include <string_view>
#include <utility>

namespace wm {

template <typename Tag>
class Id {
public:
  Id() = default;
  explicit Id(std::string value) : value_(std::move(value)) {}

  const std::string& str() const { return value_; }
  bool empty() const { return value_.empty(); }

  bool operator==(const Id&) const = default;
  auto operator<=>(const Id&) const = default;

private:
  std::string value_;
};

struct UserTag;

using UserId = Id<UserTag>;

// A place in the subscription service's feed.
using Seq = std::uint64_t;

// The 8-4-4-4-12 hex form, either case: the shape every account id has, checked before it reaches a ::uuid bind.
inline bool isUuid(std::string_view value) {
  if (value.size() != 36) return false;
  for (std::size_t i = 0; i < value.size(); ++i) {
    const char c = value[i];
    if (i == 8 || i == 13 || i == 18 || i == 23) {
      if (c != '-') return false;
      continue;
    }
    const bool hex = (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
    if (!hex) return false;
  }
  return true;
}

// A sync replica's id, `rp_` and 32 lowercase hexadecimal characters.
inline bool isReplicaId(std::string_view value) {
  if (value.size() != 35 || !value.starts_with("rp_")) return false;
  return std::all_of(value.begin() + 3, value.end(), [](char c) { return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f'); });
}

}
