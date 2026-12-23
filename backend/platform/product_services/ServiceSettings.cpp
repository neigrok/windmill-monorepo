#include "platform/product_services/ServiceSettings.h"

#include "platform/domain/Origin.h"

#include <algorithm>
#include <optional>
#include <stdexcept>
#include <string_view>
#include <utility>

namespace wm::product_services {

namespace {
// The secret `variable` holds, empty where it is unset.
std::string readSecret(const std::string& variable, const char* value) {
  const std::string_view secret(value ? value : "");
  if (std::any_of(secret.begin(), secret.end(), [](unsigned char c) { return c <= ' ' || c == 0x7f; }))
    throw std::invalid_argument(variable + " must hold no whitespace or control characters");
  return std::string(secret);
}
}

ServiceSettings ServiceSettings::from(const std::vector<ServiceVariables>& variables) {
  ServiceSettings settings;
  std::vector<std::pair<std::string, std::string>> secrets;

  for (const ServiceVariables& read : variables) {
    const std::string urlVariable = productServiceSetting(read.service, "INTERNAL_URL");
    const std::string secretVariable = productServiceSetting(read.service, "INTERNAL_SECRET");
    const std::string platformVariable = productServiceSetting(read.service, "PLATFORM_SECRET");
    const std::string url = read.internalUrl ? read.internalUrl : "";
    const std::string secret = readSecret(secretVariable, read.internalSecret);
    const std::string platformSecret = readSecret(platformVariable, read.platformSecret);

    if (!url.empty() && secret.empty()) throw std::invalid_argument(secretVariable + " is required with " + urlVariable);
    if (url.empty() && !secret.empty()) throw std::invalid_argument(urlVariable + " is required with " + secretVariable);
    if (!url.empty()) {
      const std::optional<std::string> origin = serviceOrigin(url);
      if (!origin)
        throw std::invalid_argument(urlVariable + " must be an http or https origin, such as http://" +
                                    productServiceName(read.service) + ":8098");
      settings.addresses.emplace(read.service, ServiceAddress{*origin, secret});
      secrets.emplace_back(secretVariable, secret);
    }

    if (!platformSecret.empty()) {
      settings.platformSecrets.emplace(read.service, platformSecret);
      secrets.emplace_back(platformVariable, platformSecret);
    }
  }

  for (auto first = secrets.begin(); first != secrets.end(); ++first)
    for (auto second = std::next(first); second != secrets.end(); ++second)
      if (first->second == second->second)
        throw std::invalid_argument(first->first + " and " + second->first +
                                    " hold one secret: each door must open to a secret of its own");
  return settings;
}

std::vector<ProductService> ServiceSettings::called() const {
  std::vector<ProductService> services;
  for (const auto& [service, address] : addresses) services.push_back(service);
  return services;
}

}
