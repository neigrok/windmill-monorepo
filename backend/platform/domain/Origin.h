#pragma once

#include <algorithm>
#include <cctype>
#include <optional>
#include <string>
#include <string_view>

namespace wm {

// An origin every link is built on by appending a path: the configured value with any '/' it ends with dropped, so
// the path never doubles one.
inline std::string normalizedOrigin(std::string configured) {
  while (!configured.empty() && configured.back() == '/') configured.pop_back();
  return configured;
}

// The origin a service's internal URL names, scheme://host[:port] with at most one closing slash, lowered in its scheme;
// none for anything else: no other scheme, no path, query, credentials or space.
inline std::optional<std::string> serviceOrigin(std::string_view url) {
  if (std::any_of(url.begin(), url.end(), [](unsigned char c) { return c <= ' ' || c == 0x7f; })) return std::nullopt;
  const std::size_t marker = url.find("://");
  if (marker == std::string_view::npos) return std::nullopt;
  std::string scheme(url.substr(0, marker));
  std::transform(scheme.begin(), scheme.end(), scheme.begin(), [](unsigned char c) { return std::tolower(c); });
  if (scheme != "http" && scheme != "https") return std::nullopt;

  std::string_view authority = url.substr(marker + 3);
  if (!authority.empty() && authority.back() == '/') authority.remove_suffix(1);
  if (authority.empty() || authority.find_first_of("/?#@\\") != std::string_view::npos) return std::nullopt;

  std::string_view host = authority;
  const std::size_t bracket = authority.rfind(']');
  const std::size_t colon = authority.rfind(':');
  if (colon != std::string_view::npos && (bracket == std::string_view::npos || colon > bracket)) {
    host = authority.substr(0, colon);
    const std::string_view port = authority.substr(colon + 1);
    if (port.empty() || port.size() > 5 || !std::all_of(port.begin(), port.end(), [](char c) { return c >= '0' && c <= '9'; }) ||
        std::stoi(std::string(port)) < 1 || std::stoi(std::string(port)) > 65535)
      return std::nullopt;
  }

  const bool bracketed = host.size() > 2 && host.front() == '[' && host.back() == ']';
  const bool named = !host.empty() && std::all_of(host.begin(), host.end(), [](unsigned char c) {
    return std::isalnum(c) || c == '.' || c == '-';
  });
  if (!bracketed && !named) return std::nullopt;
  return scheme + "://" + std::string(authority);
}

}
