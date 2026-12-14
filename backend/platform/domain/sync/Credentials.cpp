#include "platform/domain/sync/Credentials.h"

#include "platform/domain/sync/Wire.h"

#include <algorithm>
#include <string_view>

namespace wm::sync {

namespace {

// RFC 9110 OWS and RFC 6265 WSP: space and tab, and no other byte.
bool isWhitespace(char c) {
  return c == ' ' || c == '\t';
}

std::string_view trimmed(std::string_view text) {
  while (!text.empty() && isWhitespace(text.front())) text.remove_prefix(1);
  while (!text.empty() && isWhitespace(text.back())) text.remove_suffix(1);
  return text;
}

char asciiLower(char c) {
  return c >= 'A' && c <= 'Z' ? static_cast<char>(c - 'A' + 'a') : c;
}

// Header names and the Bearer scheme fold ASCII letters alone: `CooKie`, with a Kelvin sign, names another header.
bool equalsIgnoringAsciiCase(std::string_view text, std::string_view lowerCase) {
  return text.size() == lowerCase.size() &&
         std::equal(text.begin(), text.end(), lowerCase.begin(), [](char a, char b) { return asciiLower(a) == b; });
}

// RFC 6750 b64token's characters before its `=` padding.
bool isB64TokenCharacter(char c) {
  return (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-' || c == '.' || c == '_' || c == '~' ||
         c == '+' || c == '/';
}

// `Bearer <token>`: the scheme in any ASCII case, one space, and an RFC 6750 b64token, `[A-Za-z0-9-._~+/]+=*`.
std::optional<std::string_view> bearerToken(std::string_view value) {
  constexpr std::string_view scheme = "bearer ";
  if (value.size() <= scheme.size() || !equalsIgnoringAsciiCase(value.substr(0, scheme.size()), scheme)) return std::nullopt;

  const std::string_view token = value.substr(scheme.size());
  const std::string_view unpadded = token.substr(0, token.find_last_not_of('=') + 1);
  if (unpadded.empty() || !std::all_of(unpadded.begin(), unpadded.end(), isB64TokenCharacter)) return std::nullopt;
  return token;
}

}

SentCredentials SentCredentials::fromOccurrences(const HeaderOccurrences& occurrences, const DigestOf& digestOf) {
  std::vector<SentCredential> each;
  const auto keep = [&each, &digestOf](SentCredential::Kind kind, std::optional<std::string_view> token) {
    each.push_back({kind, token ? std::optional(digestOf(std::string(*token))) : std::nullopt});
  };
  for (const auto& [name, rawValue] : occurrences) {
    const std::string_view value = trimmed(rawValue);
    if (equalsIgnoringAsciiCase(name, "authorization")) keep(SentCredential::Kind::authorization, bearerToken(value));
    if (!equalsIgnoringAsciiCase(name, "cookie")) continue;
    std::string_view pieces = value;
    while (true) {
      const std::size_t end = pieces.find(';');
      const std::string_view piece = pieces.substr(0, end);
      const std::size_t equals = piece.find('=');
      if (trimmed(piece.substr(0, equals)) == kSessionCookie) {
        const std::string_view token = equals == std::string_view::npos ? std::string_view() : trimmed(piece.substr(equals + 1));
        keep(SentCredential::Kind::cookie, token.empty() ? std::nullopt : std::optional(token));
      }
      if (end == std::string_view::npos) break;
      pieces.remove_prefix(end + 1);
    }
  }
  return SentCredentials(std::move(each));
}

Credential SentCredentials::resolve(const ResolveDigest& resolve) const {
  if (each_.empty()) return Credential::none();
  const auto ofKind = [this](SentCredential::Kind kind) {
    return std::count_if(each_.begin(), each_.end(), [kind](const SentCredential& credential) { return credential.kind == kind; });
  };
  if (ofKind(SentCredential::Kind::authorization) > 1 || ofKind(SentCredential::Kind::cookie) > 1) return Credential::sent(std::nullopt);
  std::optional<UserId> account;
  std::optional<std::string> session;
  for (const SentCredential& credential : each_) {
    const std::optional<UserId> resolved = credential.digest ? resolve(*credential.digest) : std::nullopt;
    if (!resolved || (account && *account != *resolved)) return Credential::sent(std::nullopt);
    account = resolved;
    if (!session || credential.kind == SentCredential::Kind::cookie) session = credential.digest;
  }
  return Credential::sent(account, session);
}

Credential::Credential(bool sent, std::optional<UserId> account, std::optional<std::string> session)
    : sent_(sent), account_(std::move(account)), session_(std::move(session)) {}

Credential Credential::none() {
  return Credential(false, std::nullopt, std::nullopt);
}

Credential Credential::sent(std::optional<UserId> account, std::optional<std::string> session) {
  return Credential(true, std::move(account), std::move(session));
}

bool Credential::fails() const {
  return sent_ && (!account_ || !isAccountId(account_->str()));
}

}
