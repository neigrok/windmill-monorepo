#pragma once

#include "platform/domain/ProductService.h"

#include <map>
#include <string>
#include <vector>

namespace wm::product_services {

// Where the backend reaches a product service's internal doors, and the secret they ask for (roadmap-service.md §8.5).
struct ServiceAddress {
  std::string url;
  std::string secret;
};

// One service's variables as the environment holds them; null or empty is unset.
struct ServiceVariables {
  ProductService service = ProductService::roadmap;
  const char* internalUrl = nullptr;
  const char* internalSecret = nullptr;
  const char* platformSecret = nullptr;
};

// The product services this backend works with, each direction a switch of its own: a service with an address is called
// and owed its calls, and one with a platform secret may call the backend's internal doors. With none set the backend
// calls none, owes nothing and deletes every credential and account at once.
struct ServiceSettings {
  std::map<ProductService, ServiceAddress> addresses;
  std::map<ProductService, std::string> platformSecrets;

  // `<SERVICE>_INTERNAL_URL`, an http(s) origin, with `<SERVICE>_INTERNAL_SECRET`, both or neither, and
  // `<SERVICE>_PLATFORM_SECRET` by itself. A refusal names the variables, never a value: a URL or its secret without the
  // other, a URL that is no origin, a secret holding whitespace or a control character, or two variables holding one
  // secret, which would open one service's doors to another.
  static ServiceSettings from(const std::vector<ServiceVariables>& variables);

  // The services with an address, in kProductServices' order.
  std::vector<ProductService> called() const;
};

}
