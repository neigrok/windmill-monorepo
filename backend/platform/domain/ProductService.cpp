#include "platform/domain/ProductService.h"

#include <algorithm>
#include <cctype>

namespace wm {

std::string productServiceName(ProductService service) {
  switch (service) {
    case ProductService::roadmap: return "roadmap";
    case ProductService::gym: return "gym";
    case ProductService::journal: return "journal";
  }
  return "";
}

std::optional<ProductService> parseProductService(std::string_view name) {
  for (const ProductService service : kProductServices)
    if (productServiceName(service) == name) return service;
  return std::nullopt;
}

std::string productServiceSetting(ProductService service, std::string_view setting) {
  std::string name = productServiceName(service);
  std::transform(name.begin(), name.end(), name.begin(), [](unsigned char c) { return std::toupper(c); });
  return name + "_" + std::string(setting);
}

}
